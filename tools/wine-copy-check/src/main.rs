//! Checks Mac-Loader's in-process title memory copy (mac-loader-gpu `safecopy::wine`) under the Wine
//! it runs in: the same copy routine and fault handling, standalone. Exit code 0 when every
//! check passes. Also measures a kernel read and write of our own process against the copy,
//! which says what the in-process copy spares on this Wine (on Wine 9.0 and older on macOS
//! the kernel's read stops the whole process).
use std::ffi::c_void;

std::arch::global_asm!(
    ".section .text,\"xr\"",
    ".p2align 4",
    ".globl mac_loader_copy_wine",
    ".def mac_loader_copy_wine; .scl 2; .type 32; .endef",
    ".seh_proc mac_loader_copy_wine",
    "mac_loader_copy_wine:",
    "push rdi",
    ".seh_pushreg rdi",
    "push rsi",
    ".seh_pushreg rsi",
    ".seh_endprologue",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    ".globl mac_loader_copy_wine_at",
    "mac_loader_copy_wine_at:",
    "rep movsb",
    "xor eax, eax",
    "pop rsi",
    "pop rdi",
    "ret",
    ".globl mac_loader_copy_wine_fault",
    "mac_loader_copy_wine_fault:",
    "mov eax, 1",
    "pop rsi",
    "pop rdi",
    "ret",
    ".seh_endproc",
);

extern "C" {
    fn mac_loader_copy_wine(dst: *mut u8, src: *const u8, len: usize) -> u32;
    static mac_loader_copy_wine_at: u8;
    static mac_loader_copy_wine_fault: u8;
}

#[link(name = "kernel32")]
extern "system" {
    fn VirtualAlloc(addr: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualProtect(addr: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn ReadProcessMemory(p: *mut c_void, base: *const c_void, buf: *mut c_void, size: usize, read: *mut usize) -> i32;
    fn AddVectoredExceptionHandler(first: u32, handler: unsafe extern "system" fn(*mut [*mut u8; 2]) -> i32) -> *mut c_void;
    fn GetWriteWatch(flags: u32, base: *mut c_void, size: usize, addrs: *mut *mut c_void, count: *mut usize, gran: *mut u32) -> u32;
    fn ResetWriteWatch(base: *mut c_void, size: usize) -> u32;
}
#[link(name = "ntdll", kind = "raw-dylib")]
extern "system" {
    fn NtWriteVirtualMemory(p: *mut c_void, base: *mut c_void, buf: *const c_void, size: usize, written: *mut usize) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleA(name: *const u8) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}
fn wine_version() -> String {
    unsafe {
        let f = GetProcAddress(GetModuleHandleA(b"ntdll.dll\0".as_ptr()), b"wine_get_version\0".as_ptr());
        if f.is_null() { return "(not Wine)".into(); }
        let f: extern "C" fn() -> *const i8 = std::mem::transmute(f);
        std::ffi::CStr::from_ptr(f()).to_string_lossy().into_owned()
    }
}

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_WRITE_WATCH: u32 = 0x200000;
const PAGE_NOACCESS: u32 = 1;
const PAGE_READONLY: u32 = 2;
const PAGE_READWRITE: u32 = 4;
const PAGE_GUARD: u32 = 0x100;
const EXCEPTION_ACCESS_VIOLATION: u32 = 0xC0000005;
const EXCEPTION_IN_PAGE_ERROR: u32 = 0xC0000006;
const EXCEPTION_GUARD_PAGE: u32 = 0x80000001;
const RIP: usize = 0xF8; // CONTEXT.Rip on x86-64

// The fork's handler logic for this routine.
unsafe extern "system" fn on_fault(info: *mut [*mut u8; 2]) -> i32 {
    let record = (*info)[0];
    let context = (*info)[1];
    let code = *(record as *const u32);
    let rip = context.add(RIP) as *mut u64;
    let faulted = code == EXCEPTION_ACCESS_VIOLATION || code == EXCEPTION_IN_PAGE_ERROR;
    if *rip as usize == std::ptr::addr_of!(mac_loader_copy_wine_at) as usize && (faulted || code == EXCEPTION_GUARD_PAGE) {
        *rip = std::ptr::addr_of!(mac_loader_copy_wine_fault) as u64;
        return -1; // EXCEPTION_CONTINUE_EXECUTION
    }
    0 // EXCEPTION_CONTINUE_SEARCH
}

fn alloc(size: usize, kind: u32, protect: u32) -> *mut u8 {
    let p = unsafe { VirtualAlloc(std::ptr::null_mut(), size, kind, protect) } as *mut u8;
    assert!(!p.is_null(), "VirtualAlloc failed");
    p
}

fn check(name: &str, ok: bool) -> bool {
    println!("{} {name}", if ok { "PASS" } else { "FAIL" });
    ok
}

fn main() {
    let version = wine_version();
    println!("wine {version}");
    unsafe { AddVectoredExceptionHandler(1, on_fault) };
    let mut all = true;
    const PAGE: usize = 4096;

    // 1. A readable source: copied whole.
    let src = alloc(1 << 20, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    let dst = alloc(1 << 20, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    for i in 0..(1 << 20) { unsafe { *src.add(i) = (i * 7 + 3) as u8 }; }
    let r = unsafe { mac_loader_copy_wine(dst, src, 1 << 20) };
    let same = (0..(1 << 20)).all(|i| unsafe { *dst.add(i) == *src.add(i) });
    all &= check("readable source copied whole", r == 0 && same);

    // 2. A source whose second page is no-access: failure return, no crash.
    let holes = alloc(4 * PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    let mut old = 0;
    unsafe { VirtualProtect(holes.add(PAGE) as _, PAGE, PAGE_NOACCESS, &mut old) };
    let r = unsafe { mac_loader_copy_wine(dst, holes, 4 * PAGE) };
    all &= check("no-access page: failure return", r == 1);
    // ...and the kernel's read gives the same answer.
    let mut done = 0;
    let k = unsafe { ReadProcessMemory(GetCurrentProcess(), holes as _, dst as _, 4 * PAGE, &mut done) };
    all &= check("kernel read of the same range also fails", k == 0);

    // 3. A reserved, uncommitted source.
    let reserved = alloc(4 * PAGE, MEM_RESERVE, PAGE_NOACCESS);
    let r = unsafe { mac_loader_copy_wine(dst, reserved, PAGE) };
    all &= check("uncommitted page: failure return", r == 1);

    // 4. A guard page: failure return, guard taken off (as Wine's own read does).
    let guarded = alloc(2 * PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    unsafe { VirtualProtect(guarded as _, PAGE, PAGE_READWRITE | PAGE_GUARD, &mut old) };
    let r = unsafe { mac_loader_copy_wine(dst, guarded, PAGE) };
    all &= check("guard page: failure return", r == 1);
    let again = unsafe { mac_loader_copy_wine(dst, guarded, PAGE) };
    all &= check("guard page: readable after (guard taken off)", again == 0);

    // 5. Writing into write-watched memory: done, and the page is reported written.
    let watched = alloc(16 * PAGE, MEM_COMMIT | MEM_RESERVE | MEM_WRITE_WATCH, PAGE_READWRITE);
    unsafe { ResetWriteWatch(watched as _, 16 * PAGE) };
    let r = unsafe { mac_loader_copy_wine(watched.add(5 * PAGE + 100), src, 300) };
    let mut addrs = [std::ptr::null_mut(); 16];
    let mut count = 16usize;
    let mut gran = 0u32;
    unsafe { GetWriteWatch(0, watched as _, 16 * PAGE, addrs.as_mut_ptr(), &mut count, &mut gran) };
    let written: Vec<usize> = addrs[..count].iter().map(|&a| (a as usize - watched as usize) / PAGE).collect();
    let bytes = (0..300).all(|i| unsafe { *watched.add(5 * PAGE + 100 + i) == *src.add(i) });
    all &= check(&format!("write-watched destination: written, pages reported {written:?}"), r == 0 && bytes && written == vec![5]);

    // 6. Writing into a read-only page: failure return (the caller then goes the old way).
    let ro = alloc(2 * PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    unsafe { VirtualProtect(ro as _, 2 * PAGE, PAGE_READONLY, &mut old) };
    let r = unsafe { mac_loader_copy_wine(ro, src, 64) };
    all &= check("read-only destination: failure return", r == 1);

    // 7. Cost per copy: the kernel's read and write of our own process against the copy.
    let n = 20_000;
    let size = 4096;
    let time = |f: &dyn Fn()| { let t = std::time::Instant::now(); for _ in 0..n { f() } t.elapsed().as_secs_f64() * 1e6 / n as f64 };
    let rpm = time(&|| unsafe { ReadProcessMemory(GetCurrentProcess(), src as _, dst as _, size, std::ptr::null_mut()); });
    let wvm = time(&|| unsafe { NtWriteVirtualMemory(GetCurrentProcess(), dst as _, src as _, size, std::ptr::null_mut()); });
    let inp = time(&|| unsafe { mac_loader_copy_wine(dst, src, size); });
    println!("cost per 4 KiB copy: ReadProcessMemory {rpm:.2} us, NtWriteVirtualMemory {wvm:.2} us, in process {inp:.3} us");
    println!("{}", if all { "ALL PASS" } else { "SOME FAILED" });
    std::process::exit(if all { 0 } else { 1 });
}
