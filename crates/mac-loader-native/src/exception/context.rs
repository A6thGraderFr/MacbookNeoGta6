//! The Windows x64 `CONTEXT`, and capturing and restoring one.

use core::mem::offset_of;

/// `M128A`: one SSE register.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct M128 {
    pub low: u64,
    pub high: u64,
}

/// `XMM_SAVE_AREA32`: the `fxsave` image.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy)]
pub struct XmmSaveArea {
    pub control_word: u16,
    pub status_word: u16,
    pub tag_word: u8,
    pub reserved1: u8,
    pub error_opcode: u16,
    pub error_offset: u32,
    pub error_selector: u16,
    pub reserved2: u16,
    pub data_offset: u32,
    pub data_selector: u16,
    pub reserved3: u16,
    pub mx_csr: u32,
    pub mx_csr_mask: u32,
    pub float_registers: [M128; 8],
    pub xmm_registers: [M128; 16],
    pub reserved4: [u8; 96],
}

/// `CONTEXT` (x64): what an exception handler sees and changes.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy)]
pub struct Context {
    pub p_home: [u64; 6],
    pub context_flags: u32,
    pub mx_csr: u32,
    pub seg_cs: u16,
    pub seg_ds: u16,
    pub seg_es: u16,
    pub seg_fs: u16,
    pub seg_gs: u16,
    pub seg_ss: u16,
    pub eflags: u32,
    pub dr0: u64,
    pub dr1: u64,
    pub dr2: u64,
    pub dr3: u64,
    pub dr6: u64,
    pub dr7: u64,
    pub rax: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rbx: u64,
    pub rsp: u64,
    pub rbp: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rip: u64,
    pub flt_save: XmmSaveArea,
    pub vector_register: [M128; 26],
    pub vector_control: u64,
    pub debug_control: u64,
    pub last_branch_to_rip: u64,
    pub last_branch_from_rip: u64,
    pub last_exception_to_rip: u64,
    pub last_exception_from_rip: u64,
}

pub const CONTEXT_AMD64: u32 = 0x10_0000;
pub const CONTEXT_CONTROL: u32 = CONTEXT_AMD64 | 0x1;
pub const CONTEXT_INTEGER: u32 = CONTEXT_AMD64 | 0x2;
pub const CONTEXT_SEGMENTS: u32 = CONTEXT_AMD64 | 0x4;
pub const CONTEXT_FLOATING_POINT: u32 = CONTEXT_AMD64 | 0x8;
pub const CONTEXT_FULL: u32 = CONTEXT_CONTROL | CONTEXT_INTEGER | CONTEXT_FLOATING_POINT;

const _: () = {
    assert!(size_of::<XmmSaveArea>() == 512);
    assert!(size_of::<Context>() == 0x4d0);
    assert!(offset_of!(Context, context_flags) == 0x30);
    assert!(offset_of!(Context, mx_csr) == 0x34);
    assert!(offset_of!(Context, seg_cs) == 0x38);
    assert!(offset_of!(Context, eflags) == 0x44);
    assert!(offset_of!(Context, rax) == 0x78);
    assert!(offset_of!(Context, rsp) == 0x98);
    assert!(offset_of!(Context, r15) == 0xf0);
    assert!(offset_of!(Context, rip) == 0xf8);
    assert!(offset_of!(Context, flt_save) == 0x100);
    assert!(offset_of!(Context, vector_register) == 0x300);
    assert!(offset_of!(Context, vector_control) == 0x4a0);
};

impl Context {
    /// An empty context with sane floating-point control (all exceptions
    /// masked, as Windows starts threads), for filling in.
    pub fn new() -> Context {
        // SAFETY: every field is an integer or an array of them.
        let mut c: Context = unsafe { core::mem::zeroed() };
        c.mx_csr = 0x1f80;
        c.flt_save.mx_csr = 0x1f80;
        c.flt_save.mx_csr_mask = 0xffff;
        c.flt_save.control_word = 0x27f;
        c.context_flags = CONTEXT_FULL | CONTEXT_SEGMENTS;
        c
    }

    /// The integer register an unwind code names (0 RAX .. 15 R15).
    pub fn gpr(&mut self, i: u8) -> &mut u64 {
        match i & 15 {
            0 => &mut self.rax,
            1 => &mut self.rcx,
            2 => &mut self.rdx,
            3 => &mut self.rbx,
            4 => &mut self.rsp,
            5 => &mut self.rbp,
            6 => &mut self.rsi,
            7 => &mut self.rdi,
            8 => &mut self.r8,
            9 => &mut self.r9,
            10 => &mut self.r10,
            11 => &mut self.r11,
            12 => &mut self.r12,
            13 => &mut self.r13,
            14 => &mut self.r14,
            _ => &mut self.r15,
        }
    }
}

impl Default for Context {
    fn default() -> Context {
        Context::new()
    }
}

/// The stack bytes a [`save_caller_context!`] frame takes: a `CONTEXT`,
/// then room above it that [`restore_context`] may write when it resumes
/// the caller (see there). Odd multiple of 8, so the `CONTEXT` is 16-byte
/// aligned below a return address.
pub(crate) const SAVED_FRAME: usize = 0x578;
const _: () = assert!(SAVED_FRAME >= size_of::<Context>() + 0xa0 - 8 && SAVED_FRAME % 16 == 8);

/// Assembly that saves the caller's context into a `CONTEXT` at `[rsp]`,
/// at the start of a naked function: every register as the caller left it,
/// `Rip` the return address, `Rsp` the caller's stack pointer after the
/// return. Leaves `rsp` at the `CONTEXT` and every register but `rax`
/// unchanged.
macro_rules! save_caller_context {
    () => {
        concat!(
            "sub rsp, 0x578\n",
            "mov [rsp+0x78], rax\n",
            "mov [rsp+0x80], rcx\n",
            "mov [rsp+0x88], rdx\n",
            "mov [rsp+0x90], rbx\n",
            "lea rax, [rsp+0x580]\n",
            "mov [rsp+0x98], rax\n",
            "mov [rsp+0xa0], rbp\n",
            "mov [rsp+0xa8], rsi\n",
            "mov [rsp+0xb0], rdi\n",
            "mov [rsp+0xb8], r8\n",
            "mov [rsp+0xc0], r9\n",
            "mov [rsp+0xc8], r10\n",
            "mov [rsp+0xd0], r11\n",
            "mov [rsp+0xd8], r12\n",
            "mov [rsp+0xe0], r13\n",
            "mov [rsp+0xe8], r14\n",
            "mov [rsp+0xf0], r15\n",
            "mov rax, [rsp+0x578]\n",
            "mov [rsp+0xf8], rax\n",
            "pushfq\n",
            "pop rax\n",
            "mov [rsp+0x44], eax\n",
            "mov word ptr [rsp+0x38], cs\n",
            "mov word ptr [rsp+0x3a], ds\n",
            "mov word ptr [rsp+0x3c], es\n",
            "mov word ptr [rsp+0x3e], fs\n",
            "mov word ptr [rsp+0x40], gs\n",
            "mov word ptr [rsp+0x42], ss\n",
            "fxsave [rsp+0x100]\n",
            "stmxcsr [rsp+0x34]\n",
            "mov dword ptr [rsp+0x30], 0x10000f\n",
            "mov rax, [rsp+0x78]\n",
        )
    };
}
pub(crate) use save_caller_context;

/// `RtlCaptureContext`: the caller's context, as at the return from this
/// call.
///
/// # Safety
/// `context` points to a writable, 16-byte aligned `CONTEXT`.
#[unsafe(naked)]
pub unsafe extern "win64" fn capture_context(context: *mut Context) {
    core::arch::naked_asm!(
        "pushfq",
        "mov [rcx+0x78], rax",
        "mov [rcx+0x80], rcx",
        "mov [rcx+0x88], rdx",
        "mov [rcx+0x90], rbx",
        "lea rax, [rsp+0x10]",
        "mov [rcx+0x98], rax",
        "mov [rcx+0xa0], rbp",
        "mov [rcx+0xa8], rsi",
        "mov [rcx+0xb0], rdi",
        "mov [rcx+0xb8], r8",
        "mov [rcx+0xc0], r9",
        "mov [rcx+0xc8], r10",
        "mov [rcx+0xd0], r11",
        "mov [rcx+0xd8], r12",
        "mov [rcx+0xe0], r13",
        "mov [rcx+0xe8], r14",
        "mov [rcx+0xf0], r15",
        "mov rax, [rsp+8]",
        "mov [rcx+0xf8], rax",
        "pop rax",
        "mov [rcx+0x44], eax",
        "mov word ptr [rcx+0x38], cs",
        "mov word ptr [rcx+0x3a], ds",
        "mov word ptr [rcx+0x3c], es",
        "mov word ptr [rcx+0x3e], fs",
        "mov word ptr [rcx+0x40], gs",
        "mov word ptr [rcx+0x42], ss",
        "fxsave [rcx+0x100]",
        "stmxcsr [rcx+0x34]",
        "mov dword ptr [rcx+0x30], 0x10000f",
        "mov rax, [rcx+0x78]",
        "ret",
    )
}

/// `RtlRestoreContext`: continues at `context` (its `Rip`, with its stack
/// pointer and registers). Never returns.
///
/// The jump goes through four words written at `Rsp - 0xa0`: below the
/// System V red zone, so code interrupted with live data there (Mac-Loader's
/// own, which a vectored handler resumes) keeps it. `context` must not lie
/// in those words.
///
/// # Safety
/// `context` is a whole context of a place that may run again: its stack
/// valid, its registers what that code expects.
#[unsafe(naked)]
pub unsafe extern "win64" fn restore_context(context: *const Context) -> ! {
    core::arch::naked_asm!(
        "fxrstor [rcx+0x100]",
        "ldmxcsr [rcx+0x34]",
        "mov r11, [rcx+0x98]",
        "sub r11, 0xa0",
        "mov rax, [rcx+0x80]",
        "mov [r11], rax",
        "mov rax, [rcx+0x78]",
        "mov [r11+0x8], rax",
        "mov eax, [rcx+0x44]",
        "mov [r11+0x10], rax",
        "mov rax, [rcx+0xf8]",
        "mov [r11+0x18], rax",
        "mov rdx, [rcx+0x88]",
        "mov rbx, [rcx+0x90]",
        "mov rbp, [rcx+0xa0]",
        "mov rsi, [rcx+0xa8]",
        "mov rdi, [rcx+0xb0]",
        "mov r8, [rcx+0xb8]",
        "mov r9, [rcx+0xc0]",
        "mov r10, [rcx+0xc8]",
        "mov r12, [rcx+0xd8]",
        "mov r13, [rcx+0xe0]",
        "mov r14, [rcx+0xe8]",
        "mov r15, [rcx+0xf0]",
        "mov rsp, r11",
        "mov r11, [rcx+0xd0]",
        "pop rcx",
        "pop rax",
        "popfq",
        "ret 0x80",
    )
}
