//! Windows exceptions over POSIX signals: vectored handlers, the title's
//! own `__try`/`__except` (SEH), `RaiseException` and unwinding.
//!
//! On Windows the kernel turns a fault into an exception and
//! `RtlDispatchException` hands it around: vectored handlers first
//! (Mac-Loader registers several: GPU write watching, safe copies, `xmem`'s touch
//! tracking, the console-instruction emulation, crash reports), then each
//! frame of the faulting thread that has a language handler, found through
//! the image's unwind tables. Here:
//!
//! 1. a signal handler ([`signal`]) takes the fault. Write-watch faults are
//!    settled right there ([`crate::vm::fault`]); anything else is copied
//!    as a `CONTEXT` and an `EXCEPTION_RECORD` onto the faulting thread's
//!    own stack (below its red zone), and the handler returns into a
//!    trampoline, so the dispatch runs as ordinary code, not in a signal
//!    handler (as Wine does it);
//! 2. [`dispatch`] calls the vectored handlers, then walks the title's
//!    frames ([`unwind::virtual_unwind`]) calling their language handlers
//!    (`__C_specific_handler`, here [`c_specific_handler`]);
//! 3. a handler that fixes the fault resumes the thread
//!    ([`restore_context`]); an `__except` block is reached through
//!    [`unwind`] (`RtlUnwindEx`), which runs the `__finally` blocks of the
//!    frames in between first;
//! 4. what nobody handles goes to the unhandled-exception filter, then
//!    ends the process with a report.
//!
//! The walk follows the title's frames only: Mac-Loader's own code has no
//! Windows unwind tables, so a walk that reaches it ends there. Title code
//! raising an exception calls [`raise_exception`] directly (it is what
//! `RaiseException` binds to), which records the title's frame as its
//! start.

pub mod context;
mod cspecific;
mod jump;
pub mod signal;
pub mod unwind;

use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{RwLock, RwLockReadGuard};

pub use context::{Context, M128, XmmSaveArea, capture_context, restore_context};
pub use cspecific::c_specific_handler;
pub use jump::{JumpBuffer, longjmp, setjmp};
pub use unwind::{UNW_FLAG_CHAININFO, UNW_FLAG_EHANDLER, UNW_FLAG_NHANDLER, UNW_FLAG_UHANDLER, Unwound, virtual_unwind};

use crate::image::RuntimeFunction;
use context::save_caller_context;

pub const STATUS_GUARD_PAGE_VIOLATION: u32 = 0x8000_0001;
pub const STATUS_DATATYPE_MISALIGNMENT: u32 = 0x8000_0002;
pub const STATUS_BREAKPOINT: u32 = 0x8000_0003;
pub const STATUS_SINGLE_STEP: u32 = 0x8000_0004;
pub const STATUS_ACCESS_VIOLATION: u32 = 0xC000_0005;
pub const STATUS_ILLEGAL_INSTRUCTION: u32 = 0xC000_001D;
pub const STATUS_NONCONTINUABLE_EXCEPTION: u32 = 0xC000_0025;
pub const STATUS_INVALID_DISPOSITION: u32 = 0xC000_0026;
pub const STATUS_UNWIND: u32 = 0xC000_0027;
/// The unwind `longjmp` starts (its record's first parameter is the jump buffer).
pub const STATUS_LONGJUMP: u32 = 0x8000_0026;
pub const STATUS_FLOAT_DENORMAL_OPERAND: u32 = 0xC000_008D;
pub const STATUS_FLOAT_DIVIDE_BY_ZERO: u32 = 0xC000_008E;
pub const STATUS_FLOAT_INEXACT_RESULT: u32 = 0xC000_008F;
pub const STATUS_FLOAT_INVALID_OPERATION: u32 = 0xC000_0090;
pub const STATUS_FLOAT_OVERFLOW: u32 = 0xC000_0091;
pub const STATUS_FLOAT_UNDERFLOW: u32 = 0xC000_0093;
pub const STATUS_INTEGER_DIVIDE_BY_ZERO: u32 = 0xC000_0094;
pub const STATUS_INTEGER_OVERFLOW: u32 = 0xC000_0095;
pub const STATUS_PRIVILEGED_INSTRUCTION: u32 = 0xC000_0096;
pub const STATUS_STACK_OVERFLOW: u32 = 0xC000_00FD;

/// `EXCEPTION_RECORD::ExceptionFlags`.
pub const EXCEPTION_NONCONTINUABLE: u32 = 0x01;
pub const EXCEPTION_UNWINDING: u32 = 0x02;
pub const EXCEPTION_EXIT_UNWIND: u32 = 0x04;
pub const EXCEPTION_NESTED_CALL: u32 = 0x10;
pub const EXCEPTION_TARGET_UNWIND: u32 = 0x20;
pub const EXCEPTION_COLLIDED_UNWIND: u32 = 0x40;

/// What a vectored handler or a filter returns.
pub const EXCEPTION_CONTINUE_EXECUTION: i32 = -1;
pub const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
pub const EXCEPTION_EXECUTE_HANDLER: i32 = 1;

/// What a language handler returns (`EXCEPTION_DISPOSITION`).
pub const EXCEPTION_DISPOSITION_CONTINUE_EXECUTION: u32 = 0;
pub const EXCEPTION_DISPOSITION_CONTINUE_SEARCH: u32 = 1;
pub const EXCEPTION_DISPOSITION_NESTED: u32 = 2;
pub const EXCEPTION_DISPOSITION_COLLIDED_UNWIND: u32 = 3;

pub const EXCEPTION_MAXIMUM_PARAMETERS: usize = 15;

/// `EXCEPTION_RECORD` (x64).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ExceptionRecord {
    pub code: u32,
    pub flags: u32,
    pub record: *mut ExceptionRecord,
    pub address: u64,
    pub number_parameters: u32,
    pub information: [u64; EXCEPTION_MAXIMUM_PARAMETERS],
}

impl ExceptionRecord {
    /// A record of `code` at `address` with `parameters`.
    pub fn new(code: u32, address: u64, parameters: &[u64]) -> ExceptionRecord {
        let mut information = [0; EXCEPTION_MAXIMUM_PARAMETERS];
        let n = parameters.len().min(EXCEPTION_MAXIMUM_PARAMETERS);
        information[..n].copy_from_slice(&parameters[..n]);
        ExceptionRecord { code, flags: 0, record: std::ptr::null_mut(), address, number_parameters: n as u32, information }
    }
}

/// `EXCEPTION_POINTERS`.
#[repr(C)]
#[derive(Debug)]
pub struct ExceptionPointers {
    pub record: *mut ExceptionRecord,
    pub context: *mut Context,
}

/// `DISPATCHER_CONTEXT` (x64).
#[repr(C)]
#[derive(Debug)]
pub struct DispatcherContext {
    pub control_pc: u64,
    pub image_base: u64,
    pub function_entry: *const RuntimeFunction,
    pub establisher_frame: u64,
    pub target_ip: u64,
    pub context_record: *mut Context,
    pub language_handler: u64,
    pub handler_data: u64,
    pub history_table: u64,
    pub scope_index: u32,
    pub fill0: u32,
}

/// A language handler (`PEXCEPTION_ROUTINE`).
pub type LanguageHandler = unsafe extern "win64" fn(*mut ExceptionRecord, u64, *mut Context, *mut DispatcherContext) -> u32;

/// A vectored handler: the title's (`AddVectoredExceptionHandler` from its
/// code) or Mac-Loader's own.
#[derive(Debug, Clone, Copy)]
pub enum VectoredHandler {
    Title(unsafe extern "win64" fn(*mut ExceptionPointers) -> i32),
    Host(fn(&mut ExceptionPointers) -> i32),
}

impl VectoredHandler {
    /// # Safety
    /// A title handler is the title's code.
    unsafe fn call(self, pointers: &mut ExceptionPointers) -> i32 {
        match self {
            // SAFETY: the caller's.
            VectoredHandler::Title(f) => unsafe { f(pointers) },
            VectoredHandler::Host(f) => f(pointers),
        }
    }
}

struct Vectored {
    id: usize,
    handler: VectoredHandler,
}

static VECTORED: RwLock<Vec<Vectored>> = RwLock::new(Vec::new());
static NEXT_ID: AtomicUsize = AtomicUsize::new(1);
/// How many vectored handlers there are (read by the signal handler).
pub(crate) static VECTORED_COUNT: AtomicUsize = AtomicUsize::new(0);

fn vectored() -> RwLockReadGuard<'static, Vec<Vectored>> {
    VECTORED.read().unwrap_or_else(|e| e.into_inner())
}

/// `AddVectoredExceptionHandler`: called before the frames' handlers, the
/// `first` ones before the others. Returns its handle (never 0).
pub fn add_vectored_handler(first: bool, handler: VectoredHandler) -> usize {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let mut list = VECTORED.write().unwrap_or_else(|e| e.into_inner());
    let entry = Vectored { id, handler };
    if first { list.insert(0, entry) } else { list.push(entry) }
    VECTORED_COUNT.store(list.len(), Ordering::Release);
    id
}

/// `RemoveVectoredExceptionHandler`.
pub fn remove_vectored_handler(id: usize) -> bool {
    let mut list = VECTORED.write().unwrap_or_else(|e| e.into_inner());
    let before = list.len();
    list.retain(|v| v.id != id);
    VECTORED_COUNT.store(list.len(), Ordering::Release);
    list.len() != before
}

/// What decides about an exception nobody handled
/// (`SetUnhandledExceptionFilter`): `EXCEPTION_CONTINUE_EXECUTION` resumes,
/// `EXCEPTION_EXECUTE_HANDLER` ends the process quietly, and
/// `EXCEPTION_CONTINUE_SEARCH` reports it and aborts.
pub type UnhandledFilter = fn(&mut ExceptionPointers) -> i32;

static UNHANDLED: RwLock<Option<UnhandledFilter>> = RwLock::new(None);

/// Sets the unhandled-exception filter; returns the previous one.
pub fn set_unhandled_filter(filter: Option<UnhandledFilter>) -> Option<UnhandledFilter> {
    std::mem::replace(&mut *UNHANDLED.write().unwrap_or_else(|e| e.into_inner()), filter)
}

thread_local! {
    /// The contexts of the dispatches running on this thread, innermost
    /// last: `RtlUnwindEx` starts from the innermost when it is given it.
    static DISPATCHES: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// The stack the walk may use: the TEB's bounds, or the thread's.
fn stack_range() -> (u64, u64) {
    let teb = crate::teb::current();
    if teb != 0 {
        // SAFETY: the calling thread's TEB.
        let (base, limit) = unsafe {
            (
                ((teb + crate::teb::offsets::STACK_BASE) as *const u64).read(),
                ((teb + crate::teb::offsets::STACK_LIMIT) as *const u64).read(),
            )
        };
        if base > limit {
            return (base, limit);
        }
    }
    let (base, limit) = crate::teb::stack_bounds();
    (base as u64, limit as u64)
}

/// `RtlDispatchException`: hands the exception to the vectored handlers,
/// then to the language handlers of the title's frames from `context` up.
/// `true` when one of them says to continue (with `context`, which it may
/// have changed); `false` when nobody handled it. An `__except` block
/// taking it does not return here: [`unwind`] goes there.
///
/// # Safety
/// `context` is the thread's context at the exception (its stack valid);
/// the handlers are the title's code and Mac-Loader's.
pub unsafe fn dispatch(record: &mut ExceptionRecord, context: &mut Context) -> bool {
    DISPATCHES.with(|d| d.borrow_mut().push(context as *mut Context as usize));
    // SAFETY: the caller's.
    let handled = unsafe { dispatch_inner(record, context) };
    DISPATCHES.with(|d| d.borrow_mut().pop());
    handled
}

unsafe fn dispatch_inner(record: &mut ExceptionRecord, context: &mut Context) -> bool {
    let handlers: Vec<VectoredHandler> = vectored().iter().map(|v| v.handler).collect();
    for handler in handlers {
        let mut pointers = ExceptionPointers { record, context };
        // SAFETY: a registered handler (the caller's).
        if unsafe { handler.call(&mut pointers) } == EXCEPTION_CONTINUE_EXECUTION {
            return true;
        }
    }

    let (stack_base, stack_limit) = stack_range();
    let mut walk = *context;
    for _ in 0..4096 {
        let pc = walk.rip;
        let Some((found, base, entry)) = unwind::step(UNW_FLAG_EHANDLER, &mut walk) else {
            break;
        };
        if found.frame < stack_limit || found.frame >= stack_base || found.frame % 8 != 0 {
            break; // off the stack: the chain is broken
        }
        if let Some(handler) = found.handler {
            let mut dc = DispatcherContext {
                control_pc: pc,
                image_base: base,
                function_entry: entry.unwrap_or(std::ptr::null()),
                establisher_frame: found.frame,
                target_ip: 0,
                context_record: context,
                language_handler: handler,
                handler_data: found.handler_data,
                history_table: 0,
                scope_index: 0,
                fill0: 0,
            };
            // SAFETY: the frame's language handler, from its unwind data.
            let handler: LanguageHandler = unsafe { std::mem::transmute(handler) };
            // SAFETY: the title's handler, with the records it expects.
            match unsafe { handler(record, found.frame, context, &mut dc) } {
                EXCEPTION_DISPOSITION_CONTINUE_EXECUTION if record.flags & EXCEPTION_NONCONTINUABLE == 0 => return true,
                EXCEPTION_DISPOSITION_CONTINUE_EXECUTION => fatal(record, context, "a handler continued a noncontinuable exception"),
                EXCEPTION_DISPOSITION_CONTINUE_SEARCH => {}
                EXCEPTION_DISPOSITION_NESTED => record.flags |= EXCEPTION_NESTED_CALL,
                _ => fatal(record, context, "a handler returned an invalid disposition"),
            }
        }
        if walk.rip == 0 {
            break;
        }
    }
    false
}

/// `RtlUnwindEx`: unwinds from `start` (the context of the exception, or
/// the caller's) to the frame `target_frame`, calling the termination
/// handlers (`__finally`) of the frames in between, then continues in that
/// frame at `target_ip` with `return_value` in `rax`.
///
/// # Safety
/// `start` is a context of this thread whose frames lead up to
/// `target_frame`; the handlers are the title's code.
pub unsafe fn unwind(
    target_frame: u64,
    target_ip: u64,
    record: Option<&mut ExceptionRecord>,
    return_value: u64,
    start: &Context,
) -> ! {
    let mut own = ExceptionRecord::new(STATUS_UNWIND, start.rip, &[]);
    let record = record.unwrap_or(&mut own);
    record.flags |= EXCEPTION_UNWINDING;
    if target_frame == 0 {
        record.flags |= EXCEPTION_EXIT_UNWIND;
    }
    let mut context = *start;
    for _ in 0..4096 {
        let mut next = context;
        let Some((found, base, entry)) = unwind::step(UNW_FLAG_UHANDLER, &mut next) else {
            fatal(record, &context, "the unwind left the title's code before reaching its target frame");
        };
        if found.frame == target_frame {
            record.flags |= EXCEPTION_TARGET_UNWIND;
        }
        if let Some(handler) = found.handler {
            let mut dc = DispatcherContext {
                control_pc: context.rip,
                image_base: base,
                function_entry: entry.unwrap_or(std::ptr::null()),
                establisher_frame: found.frame,
                target_ip,
                context_record: &mut context,
                language_handler: handler,
                handler_data: found.handler_data,
                history_table: 0,
                scope_index: 0,
                fill0: 0,
            };
            // SAFETY: the frame's language handler.
            let handler: LanguageHandler = unsafe { std::mem::transmute(handler) };
            let frame_context: *mut Context = &mut context;
            // SAFETY: the title's handler, with the records it expects.
            match unsafe { handler(record, found.frame, frame_context, &mut dc) } {
                EXCEPTION_DISPOSITION_CONTINUE_SEARCH | EXCEPTION_DISPOSITION_COLLIDED_UNWIND => {}
                _ => fatal(record, &context, "a termination handler returned an invalid disposition"),
            }
        }
        if found.frame == target_frame {
            break;
        }
        if target_frame != 0 && found.frame > target_frame {
            fatal(record, &context, "the unwind passed its target frame");
        }
        context = next;
    }
    if record.code == STATUS_LONGJUMP && record.number_parameters >= 1 {
        // SAFETY: `longjmp` passes its jump buffer, live in a frame above.
        jump::resume_at(&mut context, unsafe { &*(record.information[0] as *const JumpBuffer) });
    }
    context.rax = return_value;
    context.rip = target_ip;
    // The dispatches whose contexts lie below the target are over.
    let resume_sp = context.rsp as usize;
    DISPATCHES.with(|d| d.borrow_mut().retain(|&at| at >= resume_sp));
    // SAFETY: the target frame's context, its stack above ours.
    unsafe { restore_context(&context) }
}

/// The exception nobody handled: the filter, then a report and the end.
///
/// # Safety
/// `context` is the thread's context at the exception.
pub unsafe fn unhandled(record: &mut ExceptionRecord, context: &mut Context) -> ! {
    let filter = *UNHANDLED.read().unwrap_or_else(|e| e.into_inner());
    if let Some(filter) = filter {
        let mut pointers = ExceptionPointers { record, context };
        match filter(&mut pointers) {
            // SAFETY: the context of the exception, as the filter left it.
            EXCEPTION_CONTINUE_EXECUTION => unsafe { restore_context(context) },
            EXCEPTION_EXECUTE_HANDLER => std::process::exit(record.code as i32),
            _ => {}
        }
    }
    fatal(record, context, "unhandled exception")
}

/// Reports an exception and aborts.
fn fatal(record: &ExceptionRecord, context: &Context, why: &str) -> ! {
    let image = crate::image::image_base_of(context.rip as usize)
        .map(|base| format!(" (image {base:#x} + {:#x})", context.rip as usize - base))
        .unwrap_or_default();
    eprintln!(
        "mac-loader-native: {why}: code {:#010x} flags {:#x} at {:#x}{image}\n  params {:x?}\n  \
         rax {:016x} rbx {:016x} rcx {:016x} rdx {:016x}\n  rsi {:016x} rdi {:016x} rbp {:016x} rsp {:016x}\n  \
         r8  {:016x} r9  {:016x} r10 {:016x} r11 {:016x}\n  r12 {:016x} r13 {:016x} r14 {:016x} r15 {:016x}",
        record.code,
        record.flags,
        record.address,
        &record.information[..record.number_parameters.min(15) as usize],
        context.rax,
        context.rbx,
        context.rcx,
        context.rdx,
        context.rsi,
        context.rdi,
        context.rbp,
        context.rsp,
        context.r8,
        context.r9,
        context.r10,
        context.r11,
        context.r12,
        context.r13,
        context.r14,
        context.r15,
    );
    tracing::error!(code = record.code, address = record.address, "{why}");
    std::process::abort()
}

/// `RaiseException` (and `RtlRaiseException`'s work): raises `code` from
/// the caller's frame, which is where the dispatch starts. Returns if a
/// handler continues it.
///
/// # Safety
/// The caller is title code (or Mac-Loader's, then only vectored handlers see
/// it); `args` holds `count` words.
#[unsafe(naked)]
pub unsafe extern "win64" fn raise_exception(code: u32, flags: u32, count: u32, args: *const u64) {
    core::arch::naked_asm!(
        save_caller_context!(),
        "mov rdi, rcx",
        "mov rsi, rdx",
        "mov rdx, r8",
        "mov rcx, r9",
        "mov r8, rsp",
        "call {raise}",
        "ud2",
        raise = sym raise_from,
    )
}

unsafe extern "C" fn raise_from(code: u32, flags: u32, count: u32, args: *const u64, context: *mut Context) -> ! {
    let parameters: &[u64] = if args.is_null() || count == 0 {
        &[]
    } else {
        // SAFETY: the caller's array of `count` words.
        unsafe { std::slice::from_raw_parts(args, (count as usize).min(EXCEPTION_MAXIMUM_PARAMETERS)) }
    };
    // SAFETY: the context the thunk saved, on its frame above ours.
    let context = unsafe { &mut *context };
    let mut record = ExceptionRecord::new(code, context.rip, parameters);
    record.flags = flags & EXCEPTION_NONCONTINUABLE;
    // SAFETY: the caller's context; resumed after the call when handled.
    unsafe {
        if dispatch(&mut record, context) {
            restore_context(context);
        }
        unhandled(&mut record, context)
    }
}

/// `RtlUnwindEx` for the title's code: as [`unwind`], from the context of
/// the dispatch running when `context` is its record (what
/// `__C_specific_handler` passes), else from the caller's.
///
/// # Safety
/// As [`unwind`].
#[unsafe(naked)]
pub unsafe extern "win64" fn rtl_unwind_ex(
    target_frame: u64,
    target_ip: u64,
    record: *mut ExceptionRecord,
    return_value: u64,
    context: *mut Context,
    history: u64,
) {
    core::arch::naked_asm!(
        save_caller_context!(),
        "mov rdi, rcx",
        "mov rsi, rdx",
        "mov rdx, r8",
        "mov rcx, r9",
        "mov r8, [rsp+0x5a0]",
        "mov r9, rsp",
        "call {unwind}",
        "ud2",
        unwind = sym unwind_from,
    )
}

/// `RtlUnwind`: [`rtl_unwind_ex`] from the caller's context.
///
/// # Safety
/// As [`unwind`].
#[unsafe(naked)]
pub unsafe extern "win64" fn rtl_unwind(target_frame: u64, target_ip: u64, record: *mut ExceptionRecord, return_value: u64) {
    core::arch::naked_asm!(
        save_caller_context!(),
        "mov rdi, rcx",
        "mov rsi, rdx",
        "mov rdx, r8",
        "mov rcx, r9",
        "xor r8d, r8d",
        "mov r9, rsp",
        "call {unwind}",
        "ud2",
        unwind = sym unwind_from,
    )
}

/// `_local_unwind(frame, target)`: what the compiler calls to leave a
/// `__try` block by `goto`, `return` or `break`, running the `__finally`
/// blocks on the way: `RtlUnwind(frame, target, NULL, 0)`.
///
/// # Safety
/// As [`unwind`].
#[unsafe(naked)]
pub unsafe extern "win64" fn local_unwind(frame: u64, target: u64) {
    core::arch::naked_asm!(
        save_caller_context!(),
        "mov rdi, rcx",
        "mov rsi, rdx",
        "xor edx, edx",
        "xor ecx, ecx",
        "xor r8d, r8d",
        "mov r9, rsp",
        "call {unwind}",
        "ud2",
        unwind = sym unwind_from,
    )
}

unsafe extern "C" fn unwind_from(
    target_frame: u64,
    target_ip: u64,
    record: *mut ExceptionRecord,
    return_value: u64,
    given: *mut Context,
    caller: *const Context,
) -> ! {
    let ours = !given.is_null() && DISPATCHES.with(|d| d.borrow().contains(&(given as usize)));
    // SAFETY: a dispatch's context, or the one the thunk saved.
    let start = unsafe { if ours { *given } else { *caller } };
    // SAFETY: the caller's record, if any; the rest as `unwind`.
    unsafe { unwind(target_frame, target_ip, record.as_mut(), return_value, &start) }
}

#[cfg(test)]
mod tests;
