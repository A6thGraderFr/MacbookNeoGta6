//! The thunks, stand-ins and own-memory copies, called through their C
//! symbols as Mac-Loader's code calls them.

use std::ffi::c_void;

unsafe extern "C" {
    fn GetLastError() -> u32;
    fn SetLastError(code: u32);
    fn GetCurrentThreadId() -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn WriteFile(file: *mut c_void, data: *const c_void, len: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn VirtualAlloc(at: *mut c_void, len: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualProtect(at: *mut c_void, len: usize, protect: u32, old: *mut u32) -> i32;
    fn VirtualFree(at: *mut c_void, len: usize, kind: u32) -> i32;
    fn D3D12CreateDevice(adapter: *mut c_void, level: i32, iid: *const c_void, device: *mut *mut c_void) -> i32;
    fn XInputGetState(user: u32, state: *mut c_void) -> u32;
}

const CURRENT_PROCESS: *mut c_void = usize::MAX as *mut c_void;

#[test]
fn thunks_reach_mac_loader_native() {
    // SAFETY: plain calls.
    unsafe {
        SetLastError(1234);
        assert_eq!(GetLastError(), 1234);
        assert_ne!(GetCurrentThreadId(), 0);
        assert_eq!(GetCurrentThreadId() % 4, 0);
    }
}

#[test]
fn seven_arguments_and_a_descriptor() {
    let path = std::env::temp_dir().join(format!("mac-loader-win32-{}.txt", std::process::id()));
    let wide: Vec<u16> = path.to_str().unwrap().encode_utf16().chain([0]).collect();
    // SAFETY: a file of the test's own; every pointer is live for the call.
    unsafe {
        const GENERIC_READ_WRITE: u32 = 0xC000_0000;
        const CREATE_ALWAYS: u32 = 2;
        let h = CreateFileW(wide.as_ptr(), GENERIC_READ_WRITE, 0, std::ptr::null(), CREATE_ALWAYS, 0x80, std::ptr::null_mut());
        assert_ne!(h as usize, usize::MAX, "CreateFileW: {}", GetLastError());
        let mut written = 0;
        assert_ne!(WriteFile(h, b"native".as_ptr().cast(), 6, &mut written, std::ptr::null_mut()), 0);
        assert_eq!(written, 6);
        let fd = crate::mac_loader_handle_into_fd(h);
        assert!(fd >= 0);
        assert_eq!(CloseHandle(h), 0, "the handle went to the descriptor");
        use std::io::{Read, Seek};
        use std::os::fd::FromRawFd;
        let mut file = std::fs::File::from_raw_fd(fd);
        file.rewind().unwrap();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        assert_eq!(text, "native");
        let again = crate::mac_loader_fd_to_handle(fd);
        assert!(!again.is_null());
        assert_ne!(CloseHandle(again), 0);
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn own_memory_copies_fail_instead_of_faulting() {
    const MEM_COMMIT_RESERVE: u32 = 0x3000;
    const PAGE_READWRITE: u32 = 4;
    const PAGE_READONLY: u32 = 2;
    const PAGE_NOACCESS: u32 = 1;
    // SAFETY: pages of the test's own.
    unsafe {
        let page = VirtualAlloc(std::ptr::null_mut(), 0x2000, MEM_COMMIT_RESERVE, PAGE_READWRITE);
        assert!(!page.is_null());
        let data = [7u8; 16];
        let mut done = 0;
        assert_eq!(crate::NtWriteVirtualMemory(CURRENT_PROCESS, page, data.as_ptr().cast(), 16, &mut done), 0);
        assert_eq!(done, 16);
        let mut back = [0u8; 16];
        assert_ne!(crate::ReadProcessMemory(CURRENT_PROCESS, page, back.as_mut_ptr().cast(), 16, &mut done), 0);
        assert_eq!(back, data);

        let mut old = 0;
        assert_ne!(VirtualProtect(page, 0x1000, PAGE_READONLY, &mut old), 0);
        assert!(crate::NtWriteVirtualMemory(CURRENT_PROCESS, page, data.as_ptr().cast(), 16, &mut done) < 0);
        let second = page.cast::<u8>().add(0x1000).cast::<c_void>();
        assert_ne!(VirtualProtect(second, 0x1000, PAGE_NOACCESS, &mut old), 0);
        assert_eq!(crate::ReadProcessMemory(CURRENT_PROCESS, second, back.as_mut_ptr().cast(), 16, &mut done), 0);
        assert_ne!(VirtualFree(page, 0, 0x8000), 0);
    }
}

#[test]
fn stand_ins_fail_as_the_real_ones_do() {
    // SAFETY: the stand-ins touch no argument.
    unsafe {
        let mut device = std::ptr::null_mut();
        assert_eq!(D3D12CreateDevice(std::ptr::null_mut(), 0xC000, std::ptr::null(), &mut device) as u32, 0x8000_4001);
        assert!(device.is_null());
        assert_eq!(XInputGetState(0, std::ptr::null_mut()), 1167);
        assert_eq!(GetLastError(), 120);
    }
}
