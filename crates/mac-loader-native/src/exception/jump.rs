//! `setjmp` and `longjmp` as the Windows x64 C runtime does them.
//!
//! The jump buffer is Windows' `_JUMP_BUFFER`. `setjmp` records the
//! caller's non-volatile registers, and the frame the compiler passes. A
//! `longjmp` to a buffer with a frame unwinds to it as Windows does
//! (`RtlUnwind` with `STATUS_LONGJUMP`), so the `__finally` blocks in
//! between run; without a frame, or when that frame is not on the way up,
//! it goes straight back.

use super::context::{Context, save_caller_context};
use super::unwind::step;
use super::{ExceptionRecord, STATUS_LONGJUMP, UNW_FLAG_UHANDLER, restore_context, unwind};

/// `_JUMP_BUFFER` (x64): `jmp_buf`, 256 bytes.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy)]
pub struct JumpBuffer {
    pub frame: u64,
    pub rbx: u64,
    pub rsp: u64,
    pub rbp: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rip: u64,
    pub mx_csr: u32,
    pub fp_csr: u16,
    pub spare: u16,
    pub xmm: [[u64; 2]; 10],
}

const _: () = assert!(std::mem::size_of::<JumpBuffer>() == 256);

/// `_setjmp(buffer, frame)` (and `_setjmpex`): saves the caller's
/// non-volatile registers; returns 0.
///
/// # Safety
/// `buffer` is 256 writable bytes.
#[unsafe(naked)]
pub unsafe extern "win64" fn setjmp(buffer: *mut JumpBuffer, frame: u64) -> i32 {
    core::arch::naked_asm!(
        "mov [rcx], rdx",
        "mov [rcx+0x08], rbx",
        "lea rax, [rsp+8]",
        "mov [rcx+0x10], rax",
        "mov [rcx+0x18], rbp",
        "mov [rcx+0x20], rsi",
        "mov [rcx+0x28], rdi",
        "mov [rcx+0x30], r12",
        "mov [rcx+0x38], r13",
        "mov [rcx+0x40], r14",
        "mov [rcx+0x48], r15",
        "mov rax, [rsp]",
        "mov [rcx+0x50], rax",
        "stmxcsr [rcx+0x58]",
        "fnstcw [rcx+0x5c]",
        "movdqu [rcx+0x60], xmm6",
        "movdqu [rcx+0x70], xmm7",
        "movdqu [rcx+0x80], xmm8",
        "movdqu [rcx+0x90], xmm9",
        "movdqu [rcx+0xa0], xmm10",
        "movdqu [rcx+0xb0], xmm11",
        "movdqu [rcx+0xc0], xmm12",
        "movdqu [rcx+0xd0], xmm13",
        "movdqu [rcx+0xe0], xmm14",
        "movdqu [rcx+0xf0], xmm15",
        "xor eax, eax",
        "ret",
    )
}

/// `longjmp(buffer, value)`: back to the `setjmp` that filled `buffer`,
/// which then returns `value` (1 if `value` is 0).
///
/// # Safety
/// `buffer` was filled by `setjmp` in a function still running on this
/// thread.
#[unsafe(naked)]
pub unsafe extern "win64" fn longjmp(buffer: *const JumpBuffer, value: i32) -> ! {
    core::arch::naked_asm!(
        save_caller_context!(),
        "mov rdi, rcx",
        "mov esi, edx",
        "mov rdx, rsp",
        "call {jump}",
        "ud2",
        jump = sym jump_from,
    )
}

unsafe extern "C" fn jump_from(buffer: *const JumpBuffer, value: i32, caller: *const Context) -> ! {
    // SAFETY: the caller's buffer and the context the thunk saved.
    let (buffer, caller) = unsafe { (&*buffer, &*caller) };
    let value = if value == 0 { 1 } else { value as u32 as u64 };
    if buffer.frame != 0 && on_the_way_up(caller, buffer) {
        let mut record = ExceptionRecord::new(STATUS_LONGJUMP, caller.rip, &[buffer as *const JumpBuffer as u64]);
        // SAFETY: the frame is above us on this thread (just walked to).
        unsafe { unwind(buffer.frame, buffer.rip, Some(&mut record), value, caller) }
    }
    let mut context = *caller;
    resume_at(&mut context, buffer);
    context.rax = value;
    // SAFETY: the buffer's registers, its frame live above.
    unsafe { restore_context(&context) }
}

/// Whether unwinding from `caller` reaches the buffer's frame before it
/// passes the stack pointer `setjmp` saw.
fn on_the_way_up(caller: &Context, buffer: &JumpBuffer) -> bool {
    let mut context = *caller;
    for _ in 0..4096 {
        let mut next = context;
        let Some((found, _, _)) = step(UNW_FLAG_UHANDLER, &mut next) else {
            return false;
        };
        if found.frame == buffer.frame {
            return true;
        }
        if next.rsp > buffer.rsp {
            return false;
        }
        context = next;
    }
    false
}

/// Puts the buffer's registers in `context`.
pub(super) fn resume_at(context: &mut Context, buffer: &JumpBuffer) {
    context.rbx = buffer.rbx;
    context.rsp = buffer.rsp;
    context.rbp = buffer.rbp;
    context.rsi = buffer.rsi;
    context.rdi = buffer.rdi;
    context.r12 = buffer.r12;
    context.r13 = buffer.r13;
    context.r14 = buffer.r14;
    context.r15 = buffer.r15;
    context.rip = buffer.rip;
    context.mx_csr = buffer.mx_csr;
    context.flt_save.mx_csr = buffer.mx_csr;
    context.flt_save.control_word = buffer.fp_csr;
    for (i, xmm) in buffer.xmm.iter().enumerate() {
        context.flt_save.xmm_registers[6 + i].low = xmm[0];
        context.flt_save.xmm_registers[6 + i].high = xmm[1];
    }
}
