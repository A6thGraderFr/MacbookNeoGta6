//! Reads of title memory in place, without a call into the system (x86_64
//! builds), where we know the pages are readable before touching them.
//!
//! A refresh reads title memory through the kernel
//! (`crate::host::copy_mapped`, `ReadProcessMemory` of our own process) so
//! that a page that is not there (the runtime remapping it, a streamed
//! texture's missing mips) makes the read fail instead of faulting. That is
//! a system call per range: 19,592 a frame in the refresh phase of one run,
//! 75.9 ms with their bytes, and under Wine each one also takes the lock
//! over the process's memory map.
//!
//! Here the bytes are copied by one `rep movsb`, only where the source is
//! known readable from our own notes, decided before the copy
//! (`crate::watch::read_only_why`): every 64 KiB block of the range is
//! view memory we made read-only ourselves and the runtime has not remapped
//! since, and the copy runs while the runtime cannot remap it
//! (`crate::watch::title_memory_reading_now`). Only into memory of ours
//! (`crate::host::read_to`). Anything else (write-watched heaps, whose
//! protection is the title's; blocks open for writing; memory that is no
//! title memory, such as the thread stack beside title memory that one run
//! read through its guard page) goes through the kernel, as before.
//!
//! Two kinds of memory are read in place with the guards not asked:
//! - a range that lies whole in one of the title's heaps committed at their
//!   reservation, the write-combined heap and the coherent heaps
//!   (`crate::regions::in_committed_heap`), with nothing asked at all: the
//!   title makes each with one call that reserves and commits it readable
//!   and writable, the runtime answers the call with plain committed memory
//!   and maps no view into it (`larp_hle`, `XMemVirtualAlloc`), the
//!   title has no call that changes a protection, and it frees them only as
//!   it ends. Buffer objects' and taken buffers' bytes are read from them
//!   at every close of a lock;
//! - a range that views the runtime mapped show whole
//!   (`crate::titleviews::shown`), asked while the mapping holds still, for
//!   every reader ([`read`] says why such a view is readable).
//!
//! A vectored handler stays as a backstop: an access violation or in-page
//! error at the routine's one copy instruction sends the thread to the
//! failure return, and the kernel then reads the range. The reads above
//! expect none; one reader relies on it ([`copy_known`] of memory that
//! may be gone). Guard pages and stack overflows are not taken.
//!
//! Under Wine with the Mac defaults ([`wine`], `LARP_WINE_IN_PLACE`), every
//! other copy of title memory, into it or out of it, is made in the process
//! the same way, as Wine 9.20 and later make a read of their own process
//! (`NtReadVirtualMemory`: a `memmove` under an exception handler, after
//! touching each destination page). Wine 9.0 and older, which CrossOver 24,
//! Apple's toolkit 2 and Whisky are built on, send that read to the
//! wineserver instead, and on macOS the server suspends the whole process
//! around a `mach_vm_read` of it (`server/mach.c`): every game thread
//! stopped, at each of thousands of copies a frame. Writes into our own
//! process (`NtWriteVirtualMemory`) are wineserver requests in every Wine.

#[cfg(target_arch = "x86_64")]
std::arch::global_asm!(
    ".section .text,\"xr\"",
    ".p2align 4",
    ".globl larp_read_in_place",
    ".def larp_read_in_place; .scl 2; .type 32; .endef",
    ".seh_proc larp_read_in_place",
    "larp_read_in_place:",
    "push rdi",
    ".seh_pushreg rdi",
    "push rsi",
    ".seh_pushreg rsi",
    ".seh_endprologue",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    ".globl larp_read_in_place_at",
    "larp_read_in_place_at:",
    "rep movsb",
    "xor eax, eax",
    "pop rsi",
    "pop rdi",
    "ret",
    ".globl larp_read_in_place_fault",
    "larp_read_in_place_fault:",
    "mov eax, 1",
    "pop rsi",
    "pop rdi",
    "ret",
    ".seh_endproc",
);

// The same routine for the copies under Wine ([`wine`]), with labels of its
// own: its fault return also takes a guard page's fault, and the guards'
// handler knows its instruction (`crate::watch`).
#[cfg(target_arch = "x86_64")]
std::arch::global_asm!(
    ".section .text,\"xr\"",
    ".p2align 4",
    ".globl larp_copy_wine",
    ".def larp_copy_wine; .scl 2; .type 32; .endef",
    ".seh_proc larp_copy_wine",
    "larp_copy_wine:",
    "push rdi",
    ".seh_pushreg rdi",
    "push rsi",
    ".seh_pushreg rsi",
    ".seh_endprologue",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    ".globl larp_copy_wine_at",
    "larp_copy_wine_at:",
    "rep movsb",
    "xor eax, eax",
    "pop rsi",
    "pop rdi",
    "ret",
    ".globl larp_copy_wine_fault",
    "larp_copy_wine_fault:",
    "mov eax, 1",
    "pop rsi",
    "pop rdi",
    "ret",
    ".seh_endproc",
);

#[cfg(target_arch = "x86_64")]
unsafe extern "C" {
    /// Copies `len` bytes from `src` to `dst`; 0 if done, 1 if a page
    /// faulted (part of `dst` may be written).
    fn larp_read_in_place(dst: *mut u8, src: *const u8, len: usize) -> u32;
    /// The copy instruction, and where a fault in it goes on.
    static larp_read_in_place_at: u8;
    static larp_read_in_place_fault: u8;
    /// [`larp_read_in_place`] for [`wine`].
    fn larp_copy_wine(dst: *mut u8, src: *const u8, len: usize) -> u32;
    static larp_copy_wine_at: u8;
    static larp_copy_wine_fault: u8;
}

/// Whether `rip` is the copy instruction of either routine here ([`read`]'s
/// and [`wine`]'s): a fault there goes to its failure return.
pub(crate) fn at_copy(rip: u64) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        at_wine_copy(rip) || rip as usize == std::ptr::addr_of!(larp_read_in_place_at) as usize
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = rip;
        false
    }
}

/// Whether `rip` is the copy instruction of [`wine`]'s routine: a fault there
/// goes to its failure return, and the caller copies the old way.
pub(crate) fn at_wine_copy(rip: u64) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        rip as usize == std::ptr::addr_of!(larp_copy_wine_at) as usize
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = rip;
        false
    }
}

#[cfg(target_arch = "x86_64")]
fn install() {
    use windows_sys::Win32::Foundation::{
        EXCEPTION_ACCESS_VIOLATION, EXCEPTION_GUARD_PAGE, EXCEPTION_IN_PAGE_ERROR, NTSTATUS,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn on_fault(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched and the
        // faulting thread's context.
        unsafe {
            let r = &*(*info).ExceptionRecord;
            let code = r.ExceptionCode;
            let context = &mut *(*info).ContextRecord;
            let faulted = code == EXCEPTION_ACCESS_VIOLATION as NTSTATUS || code == EXCEPTION_IN_PAGE_ERROR as NTSTATUS;
            // [`wine`]'s copy: also a guard page (Wine has taken the guard
            // off; the kernel's read then reads it, as Wine's own does).
            if at_wine_copy(context.Rip) && (faulted || code == EXCEPTION_GUARD_PAGE as NTSTATUS) {
                context.Rip = std::ptr::addr_of!(larp_copy_wine_fault) as u64;
                return EXCEPTION_CONTINUE_EXECUTION;
            }
            if !faulted {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            if context.Rip as usize != std::ptr::addr_of!(larp_read_in_place_at) as usize {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            // Not expected (the source is known readable, the destination
            // is ours): the kernel reads the range, as it would have.
            context.Rip = std::ptr::addr_of!(larp_read_in_place_fault) as u64;
            EXCEPTION_CONTINUE_EXECUTION
        }
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: the handler reads the exception and moves only a thread that
    // faulted on our copy instruction to that routine's failure return.
    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(on_fault));
    });
}

/// Since the last frame-rate line, reads of title memory that went through
/// the kernel, by why, as (reads, bytes): 0 into title memory (a title
/// buffer copy), 1 unused, 2 the runtime was changing the
/// range's mapping, 3 the guards' lock was held, 4 view memory the guards
/// know but do not hold read-only now, 5 memory the guards do not keep.
pub(crate) static NOT_IN_PLACE: [[std::sync::atomic::AtomicU64; 2]; 6] =
    [const { [const { std::sync::atomic::AtomicU64::new(0) }; 2] }; 6];

/// Counts a read the kernel does, `why` as in [`NOT_IN_PLACE`].
pub(crate) fn not_in_place(why: usize, len: usize) {
    NOT_IN_PLACE[why][0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    NOT_IN_PLACE[why][1].fetch_add(len as u64, std::sync::atomic::Ordering::Relaxed);
}

/// How a copy or fill step's first read of title memory went
/// ([`step`]); the index of a row of [`STEPS`].
pub(crate) mod how {
    /// In place: views the runtime mapped show every byte ([`super::read`]).
    pub(crate) const VIEWS: u8 = 0;
    /// In place by the guards' rule (blocks read-only by our hand).
    pub(crate) const GUARDS: u8 = 1;
    /// Done on the card (`host::copy_late`, `host::fill_late`): no
    /// read on the CPU.
    #[cfg(feature = "diagnostics")]
    pub(crate) const CARD: u8 = 2;
    /// Through the kernel: the destination is title memory (a title buffer
    /// copy on the CPU), which is only written through it.
    pub(crate) const TITLE_DST: u8 = 3;
    /// Through the kernel: views do not show every byte and the guards'
    /// rule says no.
    pub(crate) const NOT_SHOWN: u8 = 4;
    /// Through the kernel: the runtime was changing the range's mapping.
    pub(crate) const CHANGING: u8 = 5;
    /// Through the kernel: the copy in place faulted (expected never).
    pub(crate) const FAULTED: u8 = 6;
    /// In place: the source lies whole in a heap of the title's committed
    /// at its reservation, for the run ([`super::read`]).
    pub(crate) const HEAPS: u8 = 7;
    /// No read of title memory (nothing to copy, or a diagnostics copy
    /// mode).
    pub(crate) const NONE: u8 = 8;
    /// In the process under Wine, where it would have gone through the
    /// kernel ([`super::wine`]).
    pub(crate) const WINE: u8 = 9;
    #[cfg(feature = "diagnostics")]
    pub(crate) const N: usize = 10;
}

/// Outside a step.
const NOT_STEP: u8 = u8::MAX;

thread_local! {
    /// In a copy or fill step: [`how::NONE`] until its first read says how
    /// it went; [`NOT_STEP`] outside one.
    static STEP: std::cell::Cell<u8> = const { std::cell::Cell::new(NOT_STEP) };
}

/// While it lives, reads of title memory on this thread are a copy or
/// fill step's ([`step`]).
pub(crate) struct Step(());

impl Step {
    /// How the step's first read went ([`how`]).
    #[cfg(feature = "diagnostics")]
    pub(crate) fn how(&self) -> u8 {
        STEP.with(|s| s.get())
    }
}

impl Drop for Step {
    fn drop(&mut self) {
        STEP.with(|s| s.set(NOT_STEP));
    }
}

/// Reads of title memory on this thread are a copy or fill step's until
/// what it returns is dropped.
pub(crate) fn step() -> Step {
    STEP.with(|s| s.set(how::NONE));
    Step(())
}

/// Notes how a read went, if it is a step's first.
pub(crate) fn step_read(how: u8) {
    STEP.with(|s| {
        if s.get() == how::NONE {
            s.set(how);
        }
    });
}

/// Diagnostics: copy and fill steps since the last line, by producer
/// (`crate::host::StepFrom`) and [`how`] their first read went, as
/// (steps, bytes).
#[cfg(feature = "diagnostics")]
static STEPS: [[[std::sync::atomic::AtomicU64; 2]; how::N]; crate::host::StepFrom::N] =
    [const { [const { [const { std::sync::atomic::AtomicU64::new(0) }; 2] }; how::N] }; crate::host::StepFrom::N];

/// Diagnostics: counts a step of `from` of `len` bytes that went `how`.
#[cfg(feature = "diagnostics")]
pub(crate) fn count_step(from: crate::host::StepFrom, how: u8, len: usize) {
    use std::sync::atomic::Ordering::Relaxed;
    let row = &STEPS[from as usize][usize::from(how).min(how::N - 1)];
    row[0].fetch_add(1, Relaxed);
    row[1].fetch_add(len as u64, Relaxed);
}

/// Diagnostics: the steps' lines, one per producer that made steps, per
/// frame.
#[cfg(feature = "diagnostics")]
pub(crate) fn steps_line(frames: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    for from in crate::host::StepFrom::ALL {
        let r: Vec<[f64; 2]> = STEPS[from as usize]
            .iter()
            .map(|r| [r[0].swap(0, Relaxed) as f64 / frames, r[1].swap(0, Relaxed) as f64 / 1e6 / frames])
            .collect();
        let (steps, mb) = r.iter().fold((0.0, 0.0), |(n, b), r| (n + r[0], b + r[1]));
        if steps == 0.0 {
            continue;
        }
        let kernel: f64 = [how::TITLE_DST, how::NOT_SHOWN, how::CHANGING, how::FAULTED]
            .iter()
            .map(|&h| r[usize::from(h)][0])
            .sum();
        let f = |h: u8| {
            let r = r[usize::from(h)];
            format!("{:.0} ({:.2} MB)", r[0], r[1])
        };
        tracing::debug!(
            "  copy and fill steps per frame, {}: {steps:.0} steps, {mb:.2} MB; in place by the runtime's views {}, \
             by the guards' rule {}, in a heap committed at its reservation {}, in the process under Wine {}; on the card {}; \
             through the kernel {kernel:.0}: the destination title memory {}, \
             views not showing every byte {}, the runtime changing the mapping {}, the copy in place faulted {}; \
             no read {}",
            from.name(),
            f(how::VIEWS),
            f(how::GUARDS),
            f(how::HEAPS),
            f(how::WINE),
            f(how::CARD),
            f(how::TITLE_DST),
            f(how::NOT_SHOWN),
            f(how::CHANGING),
            f(how::FAULTED),
            f(how::NONE),
        );
    }
}

/// Copies `len` bytes of title memory at `src` to `dst` with the routine's
/// one instruction and nothing asked first: for a source the caller knows
/// committed (the fed heap's memory, `crate::heapfeed`, shown whole by the
/// runtime's views when its card buffer was made, and reserved for the
/// run), or for one that may be gone, where a failed read is the answer
/// (a piece's system copy in the streaming allocator's arena, read by the
/// rectangle expansion at submission: `crate::draw`). False if a page
/// faulted (the vectored handler's backstop; part of `dst` may be
/// written): the caller then reads through the kernel or gives up. `dst`
/// is mapped writable memory of ours of `len` bytes.
pub(crate) fn copy_known(src: *const u8, dst: *mut u8, len: usize) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        install();
        // SAFETY: `dst` is the caller's mapped writable memory of `len`
        // bytes; a fault reading the source goes to the failure return.
        unsafe { larp_read_in_place(dst, src, len) == 0 }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (src, dst, len);
        false
    }
}

/// Whether every 4 KiB page of `[at, at + len)` can be read now: a byte of
/// each is read with the routine's one instruction, a fault going to the
/// failure return, and nothing is asked of the system. For memory of the
/// runtime's that it reads whole before giving it back (`larp_hle` xmem: a
/// physical page taken away from private memory keeps its bytes), where the
/// title's own protection calls, which go to the host, could have left a
/// page unreadable. A guard page is not taken (see above). False where the
/// routine is not built (not x86_64): the caller then makes the range
/// readable itself.
pub fn title_memory_readable(at: usize, len: usize) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        install();
        let mut byte = 0u8;
        let end = at.saturating_add(len);
        let mut page = at;
        while page < end {
            // SAFETY: one byte into ours; a fault reading the source goes
            // to the failure return.
            if unsafe { larp_read_in_place(&mut byte, page as *const u8, 1) } != 0 {
                return false;
            }
            page = (page | 0xFFF) + 1;
        }
        true
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (at, len);
        false
    }
}

/// Copies `len` bytes of title memory at `src` to `dst` in place; false if
/// it did not (the source is not known readable, the runtime is changing
/// the range's mapping, or reads in place are off): the caller then reads
/// through the kernel. `dst` is mapped writable memory of ours of `len`
/// bytes.
///
/// A source that views the runtime mapped show whole is read in place,
/// whoever reads it. The guards' rule
/// ([`crate::watch::read_only_why`]) knows readable only what they made
/// read-only themselves; memory nothing guards would go to the kernel. A
/// view the runtime mapped and told of (`crate::titleviews::title_memory_view`) is
/// committed (`xmem` commits a reserved section's pages before it tells;
/// under Wine the section is committed whole) and read-write, or read-only
/// by the guards' hand; it stays so until the runtime changes the mapping,
/// which it does only under [`crate::watch::title_memory_remapping`] and
/// after taking the view out of the table
/// ([`crate::watch::title_memory_remapped`]). The read holds
/// [`crate::watch::title_memory_reading_now`] across the question and the
/// copy, so a view found there stays mapped until the bytes are read.
///
/// What it assumes, as the guards do: the title changes view memory's
/// mapping and protection only through the runtime. If not, the copy
/// faults, the vectored handler sends it to the failure return, and the
/// kernel reads the range (counted as "the copy faulted").
pub(crate) fn read(src: *const u8, dst: *mut u8, len: usize) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        install();
        // A heap the title committed at its reservation: no view of the
        // runtime's, so nothing there is remapped or guarded and neither is
        // asked.
        if crate::regions::in_committed_heap(src as usize, len) {
            // SAFETY: `dst` is the caller's mapped writable memory of `len`
            // bytes; the source is committed readable memory of the
            // title's for the run (a fault goes to the failure return).
            let done = crate::vmcalls::timed(
                || unsafe { larp_read_in_place(dst, src, len) } == 0,
                |_| crate::vmcalls::Vm::ReadInPlace,
            );
            step_read(if done { how::HEAPS } else { how::FAULTED });
            return done;
        }
        // While the runtime cannot change what the range shows; if it is
        // changing it now, the kernel reads it (and waits for it there).
        let Some(_held) = crate::watch::title_memory_reading_now(src as usize, len) else {
            not_in_place(2, len);
            step_read(how::CHANGING);
            return false;
        };
        // A source that views the runtime mapped show whole, asked while
        // the mapping holds still: a step's or any other reader's.
        let shown = crate::titleviews::shown(src as usize, len);
        let taken = if shown {
            how::VIEWS
        } else {
            // Known readable, asked while the mapping holds still.
            let why = crate::watch::read_only_why(src as usize, len);
            if why != 0 {
                not_in_place(2 + usize::from(why), len);
                step_read(how::NOT_SHOWN);
                return false;
            }
            how::GUARDS
        };
        // SAFETY: `dst` is the caller's mapped writable memory of `len`
        // bytes; the source's pages are committed and read-only by our
        // hand, or shown by views the runtime mapped committed, and stay
        // committed while `_held` is held.
        let done = crate::vmcalls::timed(
            || unsafe { larp_read_in_place(dst, src, len) } == 0,
            |_| crate::vmcalls::Vm::ReadInPlace,
        );
        step_read(if done { taken } else { how::FAULTED });
        done
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (src, dst, len);
        false
    }
}

/// Which side of a copy is title memory ([`wine`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Title {
    /// The source; the destination is mapped writable memory of ours.
    Source,
    /// The destination (what shaders wrote, put back); the source is ours.
    Destination,
    /// Both (a title buffer copy done on the CPU).
    Both,
}

/// `LARP_WINE_IN_PLACE`: whether [`wine`] copies. Unset: under Wine with the
/// Mac defaults (`crate::platform::mac_defaults`); `1` under any Wine; `0` or
/// `off` never. Never outside Wine, where the kernel's copies are the
/// system's own.
pub(crate) fn wine_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        if !crate::platform::on_wine() {
            return false;
        }
        let on = match std::env::var("LARP_WINE_IN_PLACE").ok().as_deref().map(str::trim) {
            Some("0") => false,
            Some(v) if v.eq_ignore_ascii_case("off") => false,
            Some("1") => true,
            _ => crate::platform::mac_defaults(),
        };
        if on {
            tracing::info!(
                "title memory copies: made in the process under Wine, not through the wineserver \
                 (LARP_WINE_IN_PLACE; 0 turns it off)"
            );
        }
        on
    })
}

/// Since the last report, copies [`wine`] made, and those it gave back to the kernel because a
/// page faulted: (copies, bytes) each.
pub(crate) static WINE_COPIES: [[std::sync::atomic::AtomicU64; 2]; 2] =
    [const { [const { std::sync::atomic::AtomicU64::new(0) }; 2] }; 2];

/// Copies `len` bytes from `src` to `dst` in the process, under Wine ([`wine_on`]), where the
/// copy would otherwise go through the kernel: true if done. False if it is off, a title side
/// is not wholly inside one of the title's reservations
/// (`crate::regions::in_title_reserved`: never a thread's stack and its guard page), the
/// runtime is changing the mapping of a title side, or a page faulted (the handler's
/// backstop; part of `dst` may be written): the caller then copies through the kernel, as
/// before, and gets the same answer the kernel would have given.
///
/// The same copy as Wine's own read of its own process in Wine 9.20 and later (a `memmove`
/// under an exception handler), made without the call: what changes is only that older Wines
/// do not stop every thread of the process for it, and that a write needs no wineserver
/// request. A title destination is written by our thread as the title's threads write it:
/// a write-watched page is taken by Wine's fault handler and noted written (as the kernel's
/// write notes it), and a block the guards made read-only must have been opened by the
/// caller (`crate::watch::writing`, `crate::watch::our_write`), as for the kernel's write.
/// Each title side is held against the runtime's changes of mapping for the copy
/// ([`crate::watch::title_memory_reading_now`]), so a view found mapped stays mapped.
pub(crate) fn wine(src: *const u8, dst: *mut u8, len: usize, title: Title) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::sync::atomic::Ordering::Relaxed;
        if len == 0 || !wine_on() {
            return false;
        }
        let from_title = title != Title::Destination;
        let into_title = title != Title::Source;
        if (from_title && !crate::regions::in_title_reserved(src as usize, len))
            || (into_title && !crate::regions::in_title_reserved(dst as usize, len))
        {
            return false;
        }
        // Held for the copy; taken without waiting (a change under way: the kernel copies).
        let _source = if from_title {
            match crate::watch::title_memory_reading_now(src as usize, len) {
                Some(held) => Some(held),
                None => return false,
            }
        } else {
            None
        };
        let _destination = if into_title {
            match crate::watch::title_memory_reading_now(dst as usize, len) {
                Some(held) => Some(held),
                None => return false,
            }
        } else {
            None
        };
        install();
        // SAFETY: each side is mapped memory of ours or lies in one of the title's
        // reservations, held against changes of its mapping; a fault in the copy goes to the
        // routine's failure return (the handler above), and the destination is written only
        // where the caller would have had the kernel write it.
        let done = crate::vmcalls::timed(
            || unsafe { larp_copy_wine(dst, src, len) } == 0,
            |_| crate::vmcalls::Vm::ReadInPlace,
        );
        let row = &WINE_COPIES[usize::from(!done)];
        row[0].fetch_add(1, Relaxed);
        row[1].fetch_add(len as u64, Relaxed);
        if done && from_title {
            step_read(how::WINE);
        }
        done
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (src, dst, len, title);
        false
    }
}

/// The once-a-minute line of [`wine`]'s copies, with the Mac defaults; nothing when it is off.
pub(crate) fn wine_line(minutes: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    if !wine_on() {
        return;
    }
    let [made, faulted] = WINE_COPIES.each_ref().map(|r| [r[0].swap(0, Relaxed), r[1].swap(0, Relaxed)]);
    tracing::info!(
        "title memory copies in the process under Wine: {:.0} a minute ({:.1} MB), {:.0} a minute given back \
         to the kernel because a page faulted ({:.1} MB)",
        made[0] as f64 / minutes,
        made[1] as f64 / 1e6 / minutes,
        faulted[0] as f64 / minutes,
        faulted[1] as f64 / 1e6 / minutes,
    );
}
