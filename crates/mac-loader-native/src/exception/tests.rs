use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::*;
use crate::image::tests::{TITLE, bind};
use crate::image::{Export, Image, Placement};
use crate::vm;

fn export(image: &Image, name: &str) -> usize {
    match image.export(name) {
        Some(Export::Address(at)) => at,
        other => panic!("{name}: {other:?}"),
    }
}

#[test]
fn capture_and_restore_return_twice() {
    static PASSES: AtomicU32 = AtomicU32::new(0);
    let mut context = Box::new(Context::new());
    // SAFETY: the context is captured here and restored while this frame
    // is live; what changes between is in a static.
    unsafe {
        capture_context(&mut *context);
        if PASSES.fetch_add(1, Ordering::SeqCst) == 0 {
            restore_context(&*context);
        }
    }
    assert_eq!(PASSES.load(Ordering::SeqCst), 2);
    assert_ne!(context.rip, 0);
    assert_eq!(context.mx_csr, context.flt_save.mx_csr);
}

static FIXED_PAGE: AtomicU64 = AtomicU64::new(0);
static SMALL_STACK_PAGE: AtomicU64 = AtomicU64::new(0);

fn fix_the_page(pointers: &mut ExceptionPointers) -> i32 {
    fix(pointers, &FIXED_PAGE)
}

fn fix_the_small_stack_page(pointers: &mut ExceptionPointers) -> i32 {
    fix(pointers, &SMALL_STACK_PAGE)
}

/// Makes the page in `slot` writable if the fault is a write to it.
fn fix(pointers: &mut ExceptionPointers, slot: &AtomicU64) -> i32 {
    // SAFETY: the dispatcher's records.
    let record = unsafe { &*pointers.record };
    let page = slot.load(Ordering::SeqCst);
    if record.code == STATUS_ACCESS_VIOLATION && page != 0 && record.information[1] & !0xfff == page {
        let _ = vm::protect(page as usize, 0x1000, vm::PAGE_READWRITE);
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    EXCEPTION_CONTINUE_SEARCH
}

#[test]
fn a_vectored_handler_fixes_a_fault_in_mac_loaders_code() {
    signal::install().unwrap();
    let page = vm::allocate(0, 0x1000, vm::MEM_RESERVE | vm::MEM_COMMIT, vm::PAGE_NOACCESS).unwrap();
    FIXED_PAGE.store(page as u64, Ordering::SeqCst);
    let id = add_vectored_handler(true, VectoredHandler::Host(fix_the_page));
    // SAFETY: the write faults; the handler makes the page writable and the
    // write runs again.
    unsafe { std::ptr::write_volatile((page + 0x10) as *mut u32, 0xabcd) };
    // SAFETY: as above.
    assert_eq!(unsafe { std::ptr::read_volatile((page + 0x10) as *const u32) }, 0xabcd);
    assert_eq!(vm::query(page).unwrap().protect, vm::PAGE_READWRITE);
    assert!(remove_vectored_handler(id));
    FIXED_PAGE.store(0, Ordering::SeqCst);
    vm::release(page).unwrap();
}

#[test]
fn write_watch_through_real_faults() {
    signal::install().unwrap();
    let base = vm::allocate(0, 0x4000, vm::MEM_RESERVE | vm::MEM_COMMIT | vm::MEM_WRITE_WATCH, vm::PAGE_READWRITE).unwrap();
    // SAFETY: committed, writable pages (mapped read-only until written).
    unsafe {
        std::ptr::write_volatile((base + 0x1008) as *mut u64, 1);
        std::ptr::write_volatile((base + 0x3000) as *mut u8, 2);
        std::ptr::write_volatile((base + 0x3001) as *mut u8, 3);
        assert_eq!(std::ptr::read_volatile((base + 0x2000) as *const u8), 0);
    }
    assert_eq!(vm::written(base, 0x4000, true).unwrap(), vec![base + 0x1000, base + 0x3000]);
    // SAFETY: as above.
    unsafe { std::ptr::write_volatile(base as *mut u8, 4) };
    assert_eq!(vm::written(base, 0x4000, false).unwrap(), vec![base]);
    vm::release(base).unwrap();
}

#[test]
fn the_titles_except_block_catches_its_fault() {
    signal::install().unwrap();
    let image = Image::map(TITLE, Placement::Anywhere, &mut bind).unwrap();
    // SAFETY: the export's signature; faults it takes are its own.
    unsafe {
        let fault: extern "win64" fn(*mut i32) -> i32 = std::mem::transmute(export(&image, "title_fault"));
        let mut x = 0;
        assert_eq!(fault(&mut x), 2);
        assert_eq!(x, 42);
        assert_eq!(fault(std::ptr::null_mut()), 3);
        // Again: nothing was left behind by the first.
        assert_eq!(fault(16 as *mut i32), 3);
        image.unmap();
    }
}

#[test]
fn raised_exceptions_reach_the_titles_filters_and_finally_blocks() {
    signal::install().unwrap();
    let image = Image::map(TITLE, Placement::Anywhere, &mut bind).unwrap();
    // SAFETY: the export's signature.
    unsafe {
        let catch: extern "win64" fn(u32) -> i32 = std::mem::transmute(export(&image, "title_catch"));
        // __finally ran (1), then the __except block: 100 + 1.
        assert_eq!(catch(0xE000_0001), 101);
        assert_eq!(catch(0xE000_0001), 102);
        image.unmap();
    }
}

fn continue_e2(pointers: &mut ExceptionPointers) -> i32 {
    // SAFETY: the dispatcher's records.
    let record = unsafe { &*pointers.record };
    if record.code == 0xE000_0002 && record.number_parameters == 2 && record.information[..2] == [0xE000_0002, 7] {
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    EXCEPTION_CONTINUE_SEARCH
}

#[test]
fn a_vectored_handler_continues_a_raised_exception() {
    let image = Image::map(TITLE, Placement::Anywhere, &mut bind).unwrap();
    let id = add_vectored_handler(false, VectoredHandler::Host(continue_e2));
    // SAFETY: the export's signature.
    unsafe {
        let catch: extern "win64" fn(u32) -> i32 = std::mem::transmute(export(&image, "title_catch"));
        // host_raise returned; the __finally ran on the way out: 50 + 1.
        assert_eq!(catch(0xE000_0002), 51);
        // The filter still takes its own code afterwards.
        assert_eq!(catch(0xE000_0001), 102);
        image.unmap();
    }
    assert!(remove_vectored_handler(id));
}

static STEPPING: AtomicU64 = AtomicU64::new(0);
static STEPPED: AtomicU32 = AtomicU32::new(0);

fn step_over(pointers: &mut ExceptionPointers) -> i32 {
    // SAFETY: the dispatcher's records.
    let (record, context) = unsafe { (&*pointers.record, &mut *pointers.context) };
    if STEPPING.load(Ordering::SeqCst) != crate::teb::thread_id() as u64 {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    // SAFETY: the faulting instruction, in this test's code.
    let at = unsafe { std::slice::from_raw_parts(context.rip as *const u8, 2) };
    let length = match record.code {
        STATUS_ILLEGAL_INSTRUCTION if at == [0x0f, 0x0b] => 2,
        STATUS_BREAKPOINT if at[0] == 0xcc && record.address == context.rip => 1,
        _ => return EXCEPTION_CONTINUE_SEARCH,
    };
    context.rip += length;
    STEPPED.fetch_add(1, Ordering::SeqCst);
    EXCEPTION_CONTINUE_EXECUTION
}

#[test]
fn illegal_instructions_and_breakpoints_are_stepped_over() {
    signal::install().unwrap();
    let id = add_vectored_handler(true, VectoredHandler::Host(step_over));
    STEPPING.store(crate::teb::thread_id() as u64, Ordering::SeqCst);
    let mut kept: u64 = 0x1234;
    // SAFETY: each instruction faults and the handler steps over it; the
    // registers are as they were (the context is restored whole).
    unsafe {
        std::arch::asm!("mov {k}, 77", "ud2", "add {k}, 1", "int3", "add {k}, 1", k = inout(reg) kept);
    }
    STEPPING.store(0, Ordering::SeqCst);
    assert_eq!(kept, 79);
    assert_eq!(STEPPED.load(Ordering::SeqCst), 2);
    assert!(remove_vectored_handler(id));
}

#[test]
fn integer_division_by_zero_is_reported_as_windows_does() {
    static SEEN: AtomicU32 = AtomicU32::new(0);
    fn skip_div(pointers: &mut ExceptionPointers) -> i32 {
        // SAFETY: the dispatcher's records.
        let (record, context) = unsafe { (&*pointers.record, &mut *pointers.context) };
        if record.code == STATUS_INTEGER_DIVIDE_BY_ZERO && STEPPING_DIV.load(Ordering::SeqCst) == crate::teb::thread_id() as u64 {
            // `div rcx` is 48 f7 f1.
            context.rip += 3;
            context.rax = 0xdead;
            SEEN.fetch_add(1, Ordering::SeqCst);
            return EXCEPTION_CONTINUE_EXECUTION;
        }
        EXCEPTION_CONTINUE_SEARCH
    }
    static STEPPING_DIV: AtomicU64 = AtomicU64::new(0);
    signal::install().unwrap();
    let id = add_vectored_handler(true, VectoredHandler::Host(skip_div));
    STEPPING_DIV.store(crate::teb::thread_id() as u64, Ordering::SeqCst);
    let result: u64;
    // SAFETY: the division faults; the handler skips it and sets rax.
    unsafe {
        std::arch::asm!("xor edx, edx", "mov rax, 10", "xor ecx, ecx", "div rcx", out("rax") result, out("rdx") _, out("rcx") _);
    }
    STEPPING_DIV.store(0, Ordering::SeqCst);
    assert_eq!(result, 0xdead);
    assert_eq!(SEEN.load(Ordering::SeqCst), 1);
    assert!(remove_vectored_handler(id));
}

#[test]
fn the_handler_gets_room_on_threads_with_small_signal_stacks() {
    // Rust gives threads 8 KiB of signal stack on most x86-64 machines; a
    // debug build's handler needs more (CI crashed so).
    std::thread::spawn(|| {
        // As small as the system takes (macOS refuses less than 32 KiB).
        const SMALL: usize = if libc::MINSIGSTKSZ > 8192 { libc::MINSIGSTKSZ } else { 8192 };
        // SAFETY: a small signal stack of this thread's own, which stays
        // mapped (leaked) since it is switched away from below.
        unsafe {
            let at = libc::mmap(
                std::ptr::null_mut(),
                SMALL,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            );
            assert_ne!(at, libc::MAP_FAILED);
            let small = libc::stack_t { ss_sp: at, ss_flags: 0, ss_size: SMALL };
            assert_eq!(libc::sigaltstack(&small, std::ptr::null_mut()), 0);
        }
        signal::install().unwrap();
        // SAFETY: reads this thread's signal stack.
        let mut now: libc::stack_t = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { libc::sigaltstack(std::ptr::null(), &mut now) }, 0);
        assert!(now.ss_size >= 64 * 1024);

        let page = vm::allocate(0, 0x1000, vm::MEM_RESERVE | vm::MEM_COMMIT, vm::PAGE_NOACCESS).unwrap();
        SMALL_STACK_PAGE.store(page as u64, Ordering::SeqCst);
        let id = add_vectored_handler(true, VectoredHandler::Host(fix_the_small_stack_page));
        // SAFETY: faults once; the handler makes the page writable.
        unsafe { std::ptr::write_volatile((page + 0x20) as *mut u32, 7) };
        assert!(remove_vectored_handler(id));
        SMALL_STACK_PAGE.store(0, Ordering::SeqCst);
        vm::release(page).unwrap();
    })
    .join()
    .unwrap();
}
