//! Faults to Windows exceptions: the signal handlers.
//!
//! [`install`] takes `SIGSEGV`, `SIGBUS`, `SIGILL`, `SIGFPE` and `SIGTRAP`.
//! The handler settles write-watch faults on the spot. Anything else it
//! turns into a `CONTEXT` and an `EXCEPTION_RECORD`, written to the
//! faulting thread's stack below its red zone, and returns into
//! [`trampoline`] with the thread's stack pointer at them: the dispatch then
//! runs on that thread as ordinary code. Faults that are none of the
//! title's business (no vectored handler, no TEB, not in a title image) and
//! stack overflows go to the handler that was there before (Rust's, which
//! reports stack overflows).

use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, Ordering};

use super::context::Context;
use super::{
    ExceptionRecord, STATUS_ACCESS_VIOLATION, STATUS_BREAKPOINT, STATUS_FLOAT_DENORMAL_OPERAND,
    STATUS_FLOAT_DIVIDE_BY_ZERO, STATUS_FLOAT_INEXACT_RESULT, STATUS_FLOAT_INVALID_OPERATION, STATUS_FLOAT_OVERFLOW,
    STATUS_FLOAT_UNDERFLOW, STATUS_GUARD_PAGE_VIOLATION, STATUS_ILLEGAL_INSTRUCTION, STATUS_INTEGER_DIVIDE_BY_ZERO,
    STATUS_INTEGER_OVERFLOW, STATUS_PRIVILEGED_INSTRUCTION, STATUS_SINGLE_STEP,
};
use crate::vm::{self, Fault};

const SIGNALS: [libc::c_int; 5] = [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE, libc::SIGTRAP];

static INSTALLED: AtomicBool = AtomicBool::new(false);
/// The handlers there before ours, by `SIGNALS` index: written once in
/// [`install`] before ours go in, read by the handler.
static mut PREVIOUS: [MaybeUninit<libc::sigaction>; 5] = [MaybeUninit::uninit(); 5];

/// Bytes of signal stack the handler gets. Rust gives each thread one of
/// `max(SIGSTKSZ, AT_MINSIGSTKSZ)`, 8 KiB on most x86-64 Linux machines;
/// the kernel's frame takes 1 to 3 KiB of that and the handler (a debug
/// build's frames above all) more than the rest. Only the pages it touches
/// are ever committed.
const ALT_STACK: usize = 128 * 1024;

/// A signal stack of ours: `size` bytes above a guard page at `base`.
struct AltStack {
    base: usize,
    size: usize,
}

impl Drop for AltStack {
    fn drop(&mut self) {
        let stack = self.base + vm::PAGE;
        // SAFETY: the stack is this thread's; it is switched off before it
        // goes, if it is still the one in use (Rust's own thread teardown
        // may already have switched it off). Not on it: this is no handler.
        unsafe {
            let mut current: libc::stack_t = std::mem::zeroed();
            if libc::sigaltstack(std::ptr::null(), &mut current) == 0
                && current.ss_flags & libc::SS_DISABLE == 0
                && current.ss_sp as usize == stack
            {
                // macOS wants a size of at least MINSIGSTKSZ even here.
                let off = libc::stack_t { ss_sp: std::ptr::null_mut(), ss_flags: libc::SS_DISABLE, ss_size: self.size };
                libc::sigaltstack(&off, std::ptr::null_mut());
            }
            libc::munmap(self.base as *mut libc::c_void, self.size + vm::PAGE);
        }
    }
}

thread_local! {
    static ALT: std::cell::RefCell<Option<AltStack>> = const { std::cell::RefCell::new(None) };
}

/// Gives the calling thread a signal stack the handler fits on, unless it
/// already has one as big. Every thread that can fault into the handler
/// needs it: [`install`] does it for its caller, a TEB's install for title
/// threads.
pub fn ensure_alt_stack() -> std::io::Result<()> {
    // SAFETY: reads this thread's signal stack.
    let mut current: libc::stack_t = unsafe { std::mem::zeroed() };
    if unsafe { libc::sigaltstack(std::ptr::null(), &mut current) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    if current.ss_flags & libc::SS_ONSTACK != 0
        || (current.ss_flags & libc::SS_DISABLE == 0 && current.ss_size >= ALT_STACK)
    {
        return Ok(());
    }
    // SAFETY: fresh anonymous memory, ours alone.
    let base = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            ALT_STACK + vm::PAGE,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        )
    };
    if base == libc::MAP_FAILED {
        return Err(std::io::Error::last_os_error());
    }
    let alt = AltStack { base: base as usize, size: ALT_STACK };
    // SAFETY: the guard page at the bottom of the mapping just made.
    if unsafe { libc::mprotect(base, vm::PAGE, libc::PROT_NONE) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let stack = libc::stack_t { ss_sp: (alt.base + vm::PAGE) as *mut libc::c_void, ss_flags: 0, ss_size: ALT_STACK };
    // SAFETY: the stack lives until this thread's ALT goes, which switches
    // it off first.
    if unsafe { libc::sigaltstack(&stack, std::ptr::null_mut()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    ALT.with(|slot| *slot.borrow_mut() = Some(alt));
    Ok(())
}

/// Installs the handlers (once; later calls do nothing but give the caller
/// a signal stack they fit on, as [`ensure_alt_stack`]).
pub fn install() -> std::io::Result<()> {
    ensure_alt_stack()?;
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    for (i, &sig) in SIGNALS.iter().enumerate() {
        // SAFETY: a zeroed sigaction is valid to fill; ours is complete
        // before it goes in; PREVIOUS is written before any handler of ours
        // runs for this signal.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_signal as *const () as usize;
            action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
            libc::sigemptyset(&mut action.sa_mask);
            let previous = (&raw mut PREVIOUS[i]).cast::<libc::sigaction>();
            if libc::sigaction(sig, &action, previous) != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

/// Hands the signal to the handler that was there before ours.
///
/// # Safety
/// Called from our handler with its arguments.
unsafe fn chain(sig: libc::c_int, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    let Some(i) = SIGNALS.iter().position(|&s| s == sig) else { return };
    // SAFETY: written in `install` before our handler went in.
    let previous = unsafe { (&raw const PREVIOUS[i]).cast::<libc::sigaction>().read() };
    let handler = previous.sa_sigaction;
    if handler == libc::SIG_DFL || handler == libc::SIG_IGN {
        // The default action: put it back, and let it happen.
        // SAFETY: plain calls; the signal is blocked until we return.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = libc::SIG_DFL;
            libc::sigaction(sig, &action, std::ptr::null_mut());
            libc::raise(sig);
        }
    } else if previous.sa_flags & libc::SA_SIGINFO != 0 {
        // SAFETY: the previous handler, with the arguments it was made for.
        unsafe {
            let f: extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut libc::c_void) = std::mem::transmute(handler);
            f(sig, info, uc);
        }
    } else {
        // SAFETY: as above.
        unsafe {
            let f: extern "C" fn(libc::c_int) = std::mem::transmute(handler);
            f(sig);
        }
    }
}

/// What the handler writes on the faulting thread's stack.
#[repr(C, align(64))]
struct Frame {
    context: Context,
    record: ExceptionRecord,
}

/// The System V red zone: below the stack pointer, still the interrupted
/// code's.
const RED_ZONE: u64 = 128;

extern "C" fn on_signal(sig: libc::c_int, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    // SAFETY: the kernel's arguments to an SA_SIGINFO handler.
    unsafe {
        let mut context = Context::new();
        os::read(uc, &mut context);
        let (err, trapno) = os::fault_state(uc);
        let address = os::fault_address(info) as u64;
        let code = (*info).si_code;

        let record = match sig {
            libc::SIGSEGV | libc::SIGBUS => {
                // A general-protection fault (a privileged or malformed
                // instruction) has no address.
                if trapno == 13 && address == 0 {
                    if privileged(context.rip) {
                        ExceptionRecord::new(STATUS_PRIVILEGED_INSTRUCTION, context.rip, &[])
                    } else {
                        ExceptionRecord::new(STATUS_ACCESS_VIOLATION, context.rip, &[0, u64::MAX])
                    }
                } else {
                    let write = err & 2 != 0;
                    let kind = if err & 0x10 != 0 || address == context.rip {
                        8 // execution (DEP)
                    } else {
                        u64::from(write)
                    };
                    match vm::fault(address as usize, write) {
                        Fault::Watched => return, // recorded; the write runs again
                        Fault::Guard => ExceptionRecord::new(STATUS_GUARD_PAGE_VIOLATION, context.rip, &[kind, address]),
                        Fault::Violation => ExceptionRecord::new(STATUS_ACCESS_VIOLATION, context.rip, &[kind, address]),
                    }
                }
            }
            libc::SIGILL => ExceptionRecord::new(STATUS_ILLEGAL_INSTRUCTION, context.rip, &[]),
            libc::SIGFPE => ExceptionRecord::new(fpe_status(code), context.rip, &[0, 0]),
            libc::SIGTRAP => {
                // After `int3`, rip is past it; Windows reports the int3.
                if read_code(context.rip.wrapping_sub(1)) == Some(0xcc) && code != TRAP_TRACE {
                    context.rip -= 1;
                    ExceptionRecord::new(STATUS_BREAKPOINT, context.rip, &[0])
                } else {
                    ExceptionRecord::new(STATUS_SINGLE_STEP, context.rip, &[])
                }
            }
            _ => return chain(sig, info, uc),
        };

        if !ours(context.rip) || stack_overflow(address, context.rsp) {
            return chain(sig, info, uc);
        }

        // The dispatch's frame, below the red zone and the words
        // `restore_context` writes there when it resumes this context.
        let at = (context.rsp - RED_ZONE - 64 - size_of::<Frame>() as u64) & !63;
        let frame = at as *mut Frame;
        frame.write(Frame { context, record });
        os::redirect(
            uc,
            trampoline as *const () as u64,
            at,
            (&raw mut (*frame).record) as u64,
            (&raw mut (*frame).context) as u64,
        );
    }
}

/// Whether the dispatch should see a fault at `pc`: a vectored handler is
/// there to ask, the thread runs title code, or `pc` is in the title.
fn ours(pc: u64) -> bool {
    super::VECTORED_COUNT.load(Ordering::Acquire) != 0
        || crate::teb::current() != 0
        || crate::image::image_base_of(pc as usize).is_some()
}

/// Whether a fault at `address` with the stack at `rsp` is the stack
/// running out: just below the stack pointer, in memory no one gave out.
fn stack_overflow(address: u64, rsp: u64) -> bool {
    address < rsp.wrapping_add(0x1000)
        && address >= rsp.wrapping_sub(0x10000)
        && vm::query(address as usize).is_none_or(|q| q.state == vm::MEM_FREE)
}

/// A code byte, if the page holding it is ours to read.
fn read_code(at: u64) -> Option<u8> {
    let page = vm::query(at as usize)?;
    if page.state == vm::MEM_COMMIT {
        // SAFETY: a committed page of the table.
        return Some(unsafe { (at as *const u8).read_volatile() });
    }
    // Code outside the table (Mac-Loader's own): readable where it runs.
    // SAFETY: the byte before an instruction that just executed.
    if page.state == vm::MEM_FREE { Some(unsafe { (at as *const u8).read_volatile() }) } else { None }
}

/// Whether the instruction at `pc` is one only the kernel may run.
fn privileged(pc: u64) -> bool {
    let Some(b0) = read_code(pc) else { return false };
    match b0 {
        0xf4 | 0xfa | 0xfb | 0xe4..=0xe7 | 0xec..=0xef | 0x6c..=0x6f => true, // hlt, cli, sti, in, out, ins, outs
        0x0f => matches!(read_code(pc + 1), Some(0x06 | 0x08 | 0x09 | 0x20..=0x23 | 0x30 | 0x32 | 0x35)),
        _ => false,
    }
}

/// `si_code` of a single-step `SIGTRAP` (the same on Linux and macOS).
const TRAP_TRACE: libc::c_int = 2;

/// `si_code`s of `SIGFPE`, which the libc crate leaves out and the two
/// systems number differently.
#[cfg(target_os = "linux")]
mod fpe {
    pub const INTDIV: libc::c_int = 1;
    pub const INTOVF: libc::c_int = 2;
    pub const FLTDIV: libc::c_int = 3;
    pub const FLTOVF: libc::c_int = 4;
    pub const FLTUND: libc::c_int = 5;
    pub const FLTRES: libc::c_int = 6;
    pub const FLTSUB: libc::c_int = 8;
}
#[cfg(not(target_os = "linux"))]
mod fpe {
    pub const FLTDIV: libc::c_int = 1;
    pub const FLTOVF: libc::c_int = 2;
    pub const FLTUND: libc::c_int = 3;
    pub const FLTRES: libc::c_int = 4;
    pub const FLTSUB: libc::c_int = 6;
    pub const INTDIV: libc::c_int = 7;
    pub const INTOVF: libc::c_int = 8;
}

fn fpe_status(code: libc::c_int) -> u32 {
    match code {
        fpe::INTDIV => STATUS_INTEGER_DIVIDE_BY_ZERO,
        fpe::INTOVF => STATUS_INTEGER_OVERFLOW,
        fpe::FLTDIV => STATUS_FLOAT_DIVIDE_BY_ZERO,
        fpe::FLTOVF => STATUS_FLOAT_OVERFLOW,
        fpe::FLTUND => STATUS_FLOAT_UNDERFLOW,
        fpe::FLTRES => STATUS_FLOAT_INEXACT_RESULT,
        fpe::FLTSUB => STATUS_FLOAT_DENORMAL_OPERAND,
        _ => STATUS_FLOAT_INVALID_OPERATION,
    }
}

/// Where the signal handler sends the faulting thread: its stack pointer
/// at a [`Frame`], the record in `rdi` and the context in `rsi`.
#[unsafe(naked)]
unsafe extern "C" fn trampoline() -> ! {
    core::arch::naked_asm!("call {dispatch}", "ud2", dispatch = sym dispatch_fault)
}

unsafe extern "C" fn dispatch_fault(record: *mut ExceptionRecord, context: *mut Context) -> ! {
    // SAFETY: the frame the handler wrote on this thread's stack, above us.
    unsafe {
        let (record, context) = (&mut *record, &mut *context);
        if super::dispatch(record, context) {
            super::restore_context(context);
        }
        super::unhandled(record, context)
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::Context;

    fn gregs(uc: *mut libc::c_void) -> *mut [libc::greg_t; 23] {
        // SAFETY: the kernel's ucontext.
        unsafe { &raw mut (*(uc as *mut libc::ucontext_t)).uc_mcontext.gregs }
    }

    /// The `fxsave` image of the signal frame, if there is one.
    fn fpstate(uc: *mut libc::c_void) -> *mut u8 {
        // SAFETY: the kernel's ucontext.
        unsafe { (*(uc as *mut libc::ucontext_t)).uc_mcontext.fpregs as *mut u8 }
    }

    pub(super) unsafe fn read(uc: *mut libc::c_void, c: &mut Context) {
        // SAFETY: the kernel's ucontext.
        let g = unsafe { &*gregs(uc) };
        let r = |i: libc::c_int| g[i as usize] as u64;
        c.rax = r(libc::REG_RAX);
        c.rcx = r(libc::REG_RCX);
        c.rdx = r(libc::REG_RDX);
        c.rbx = r(libc::REG_RBX);
        c.rsp = r(libc::REG_RSP);
        c.rbp = r(libc::REG_RBP);
        c.rsi = r(libc::REG_RSI);
        c.rdi = r(libc::REG_RDI);
        c.r8 = r(libc::REG_R8);
        c.r9 = r(libc::REG_R9);
        c.r10 = r(libc::REG_R10);
        c.r11 = r(libc::REG_R11);
        c.r12 = r(libc::REG_R12);
        c.r13 = r(libc::REG_R13);
        c.r14 = r(libc::REG_R14);
        c.r15 = r(libc::REG_R15);
        c.rip = r(libc::REG_RIP);
        c.eflags = r(libc::REG_EFL) as u32;
        let segments = r(libc::REG_CSGSFS);
        c.seg_cs = segments as u16;
        c.seg_gs = (segments >> 16) as u16;
        c.seg_fs = (segments >> 32) as u16;
        c.seg_ss = 0x2b;
        let fp = fpstate(uc);
        if !fp.is_null() {
            // SAFETY: the frame's fxsave image (512 bytes) into ours.
            unsafe { std::ptr::copy_nonoverlapping(fp, (&raw mut c.flt_save).cast::<u8>(), 512) };
            c.mx_csr = c.flt_save.mx_csr;
        }
    }

    pub(super) unsafe fn fault_state(uc: *mut libc::c_void) -> (u64, u64) {
        // SAFETY: the kernel's ucontext.
        let g = unsafe { &*gregs(uc) };
        (g[libc::REG_ERR as usize] as u64, g[libc::REG_TRAPNO as usize] as u64)
    }

    pub(super) unsafe fn fault_address(info: *mut libc::siginfo_t) -> usize {
        // SAFETY: the kernel's siginfo.
        unsafe { (*info).si_addr() as usize }
    }

    pub(super) unsafe fn redirect(uc: *mut libc::c_void, rip: u64, rsp: u64, rdi: u64, rsi: u64) {
        // SAFETY: the kernel's ucontext.
        let g = unsafe { &mut *gregs(uc) };
        g[libc::REG_RIP as usize] = rip as i64;
        g[libc::REG_RSP as usize] = rsp as i64;
        g[libc::REG_RDI as usize] = rdi as i64;
        g[libc::REG_RSI as usize] = rsi as i64;
        // Direction and trap flags clear, as code entered by a call expects.
        g[libc::REG_EFL as usize] &= !0x500;
    }
}

#[cfg(target_os = "macos")]
mod os {
    use super::Context;

    fn mcontext(uc: *mut libc::c_void) -> *mut libc::__darwin_mcontext64 {
        // SAFETY: the kernel's ucontext.
        unsafe { (*(uc as *mut libc::ucontext_t)).uc_mcontext }
    }

    pub(super) unsafe fn read(uc: *mut libc::c_void, c: &mut Context) {
        // SAFETY: the kernel's machine context.
        let mc = unsafe { &*mcontext(uc) };
        let s = &mc.__ss;
        c.rax = s.__rax;
        c.rcx = s.__rcx;
        c.rdx = s.__rdx;
        c.rbx = s.__rbx;
        c.rsp = s.__rsp;
        c.rbp = s.__rbp;
        c.rsi = s.__rsi;
        c.rdi = s.__rdi;
        c.r8 = s.__r8;
        c.r9 = s.__r9;
        c.r10 = s.__r10;
        c.r11 = s.__r11;
        c.r12 = s.__r12;
        c.r13 = s.__r13;
        c.r14 = s.__r14;
        c.r15 = s.__r15;
        c.rip = s.__rip;
        c.eflags = s.__rflags as u32;
        c.seg_cs = s.__cs as u16;
        c.seg_fs = s.__fs as u16;
        c.seg_gs = s.__gs as u16;
        c.seg_ss = 0x23;
        // The float state is two reserved words, then an fxsave image.
        // SAFETY: inside the machine context.
        unsafe {
            let fx = (&raw const mc.__fs).cast::<u8>().add(8);
            std::ptr::copy_nonoverlapping(fx, (&raw mut c.flt_save).cast::<u8>(), 512);
        }
        c.mx_csr = c.flt_save.mx_csr;
    }

    pub(super) unsafe fn fault_state(uc: *mut libc::c_void) -> (u64, u64) {
        // SAFETY: the kernel's machine context.
        let es = unsafe { &(*mcontext(uc)).__es };
        (u64::from(es.__err), u64::from(es.__trapno))
    }

    pub(super) unsafe fn fault_address(info: *mut libc::siginfo_t) -> usize {
        // SAFETY: the kernel's siginfo.
        unsafe { (*info).si_addr as usize }
    }

    pub(super) unsafe fn redirect(uc: *mut libc::c_void, rip: u64, rsp: u64, rdi: u64, rsi: u64) {
        // SAFETY: the kernel's machine context.
        let s = unsafe { &mut (*mcontext(uc)).__ss };
        s.__rip = rip;
        s.__rsp = rsp;
        s.__rdi = rdi;
        s.__rsi = rsi;
        s.__rflags &= !0x500;
    }
}
