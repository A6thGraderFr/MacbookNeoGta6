//! The Windows API under Mac-Loader's own code in the native macOS build (no
//! Wine).
//!
//! Mac-Loader's crates call Windows through `windows-sys` and `windows`, whose
//! imports off Windows are plain C symbols (`GetLastError` and the rest)
//! with the C calling convention. This crate defines each of them:
//!
//! - the functions mac-loader-native has (its `kernel32`) become a thunk that
//!   moves the C convention's arguments to Windows' and calls mac-loader-native's
//!   function, so Mac-Loader's own code and the title's share one Windows: one
//!   memory map, one handle table, one set of threads;
//! - the rest (windows, GDI, D3D12 and DXGI, HID, XInput, the registry) are
//!   stand-ins that log once and return what the real function returns when
//!   it fails. D3D12 and DXGI are placeholders until a Metal backend takes
//!   their place;
//! - a few Mac-Loader needs to work are written here: its reads and writes of its
//!   own memory (`ReadProcessMemory`, `NtWriteVirtualMemory`), and Windows
//!   file handles as descriptors for `mac_loader_core::os::io`.
//!
//! The lists below are the symbols Mac-Loader's link asks for. A new Windows call
//! in Mac-Loader's code fails the macOS link with `undefined symbol: <name>`: add
//! the name to [`FORWARDED`] if mac-loader-native has the function
//! (`mac_loader_native::kernel32::names()`), else to the stand-ins.
//!
//! Every thread that comes through a thunk without a TEB is given one (as
//! on Windows, where every thread has one), so title code that Mac-Loader's
//! threads call finds it at `gs`.
//!
//! See `docs/native-macos.md`.

#![cfg(all(unix, target_arch = "x86_64"))]

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// A label every object of the program can call: global, with Mach-O's
/// underscore on macOS.
#[cfg(target_os = "macos")]
macro_rules! global {
    ($name:ident) => {
        concat!("\n.globl _", stringify!($name), "\n.p2align 3\n_", stringify!($name), ":\n")
    };
}

#[cfg(not(target_os = "macos"))]
macro_rules! global {
    ($name:ident) => {
        concat!("\n.globl ", stringify!($name), "\n.type ", stringify!($name), ",@function\n.p2align 3\n", stringify!($name), ":\n")
    };
}

/// The functions mac-loader-native provides: each symbol is a thunk that puts its
/// index in eax and goes on to [`forward`].
macro_rules! forwarded {
    ($($index:literal $name:ident)*) => {
        /// The Windows functions Mac-Loader's code calls that mac-loader-native has.
        pub const FORWARDED: &[&str] = &[$(stringify!($name)),*];

        std::arch::global_asm!(
            ".text",
            $(global!($name), concat!("mov eax, ", $index, "\njmp {forward}\n"),)*
            forward = sym forward,
        );
    };
}

/// The stand-ins: each puts its index in edi and goes on to [`missing`],
/// which returns the value given here.
macro_rules! stand_ins {
    ($($index:literal $name:ident = $ret:expr,)*) => {
        /// The Windows functions Mac-Loader's code calls that nothing here does,
        /// with what each returns.
        pub const STAND_INS: &[(&str, usize)] = &[$((stringify!($name), $ret as usize)),*];

        std::arch::global_asm!(
            ".text",
            $(global!($name), concat!("mov edi, ", $index, "\njmp {missing}\n"),)*
            missing = sym missing,
        );
    };
}

// What the stand-ins return: each function's own failure.
const E_NOTIMPL: u32 = 0x8000_4001;
const INVALID_HANDLE: usize = usize::MAX;
const STATUS_NOT_IMPLEMENTED: u32 = 0xC000_0002;
const HIDP_STATUS_INVALID_PREPARSED_DATA: u32 = 0xC011_0001;
const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const GDI_ERROR: u32 = 0xFFFF_FFFF;
const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;

forwarded! {
    0 AddVectoredExceptionHandler
    1 CancelIoEx
    2 CloseHandle
    3 CreateEventW
    4 CreateFileMappingW
    5 CreateFileW
    6 DebugBreak
    7 DisableThreadLibraryCalls
    8 DuplicateHandle
    9 FlushInstructionCache
    10 FreeLibrary
    11 GetCurrentProcess
    12 GetCurrentProcessId
    13 GetCurrentProcessorNumber
    14 GetCurrentThread
    15 GetCurrentThreadId
    16 GetCurrentThreadStackLimits
    17 GetDiskFreeSpaceExW
    18 GetLastError
    19 GetLogicalDrives
    20 GetModuleFileNameA
    21 GetModuleFileNameW
    22 GetModuleHandleA
    23 GetModuleHandleExW
    24 GetModuleHandleW
    25 GetOverlappedResult
    26 GetOverlappedResultEx
    27 GetPhysicallyInstalledSystemMemory
    28 GetProcAddress
    29 GetProcessHeap
    30 GetProcessTimes
    31 GetSystemInfo
    32 GetSystemTimePreciseAsFileTime
    33 GetThreadDescription
    34 GetWriteWatch
    35 GlobalMemoryStatusEx
    36 HeapAlloc
    37 HeapFree
    38 IsDebuggerPresent
    39 K32GetProcessMemoryInfo
    40 LoadLibraryExA
    41 LoadLibraryExW
    42 LoadLibraryW
    43 LocalFree
    44 MapViewOfFileEx
    45 MultiByteToWideChar
    46 QueryPerformanceCounter
    47 ReadFile
    48 ResetWriteWatch
    49 ResumeThread
    50 RtlCaptureStackBackTrace
    51 RtlLookupFunctionEntry
    52 RtlVirtualUnwind
    53 SetEvent
    54 SetLastError
    55 SetProcessWorkingSetSize
    56 SetThreadPriority
    57 SetUnhandledExceptionFilter
    58 Sleep
    59 SuspendThread
    60 TerminateProcess
    61 TerminateThread
    62 UnmapViewOfFile
    63 VirtualAlloc
    64 VirtualAlloc2
    65 VirtualFree
    66 VirtualLock
    67 VirtualProtect
    68 VirtualQuery
    69 VirtualQueryEx
    70 VirtualUnlock
    71 WaitForSingleObject
    72 WriteFile
}

stand_ins! {
    0 AdjustWindowRect = 0,
    1 CallWindowProcW = 0,
    2 ClientToScreen = 0,
    3 ClipCursor = 0,
    4 CreateCompatibleDC = 0,
    5 CreateDXGIFactory1 = E_NOTIMPL,
    6 CreateDXGIFactory2 = E_NOTIMPL,
    7 CreateFontW = 0,
    8 CreateToolhelp32Snapshot = INVALID_HANDLE,
    9 CreateWindowExA = 0,
    10 CreateWindowExW = 0,
    11 D3D12CreateDevice = E_NOTIMPL,
    12 D3D12GetDebugInterface = E_NOTIMPL,
    13 D3D12SerializeRootSignature = E_NOTIMPL,
    14 D3D12SerializeVersionedRootSignature = E_NOTIMPL,
    15 D3DCompile = E_NOTIMPL,
    16 DefWindowProcW = 0,
    17 DeleteDC = 0,
    18 DeleteObject = 0,
    19 DialogBoxIndirectParamW = INVALID_HANDLE,
    20 DispatchMessageW = 0,
    21 DwmSetWindowAttribute = E_NOTIMPL,
    22 EndDialog = 0,
    23 EnumWindows = 1,
    24 GetAsyncKeyState = 0,
    25 GetClientRect = 0,
    26 GetDlgItem = 0,
    27 GetDpiForMonitor = E_NOTIMPL,
    28 GetForegroundWindow = 0,
    29 GetGlyphIndicesW = GDI_ERROR,
    30 GetGlyphOutlineW = GDI_ERROR,
    31 GetKeyboardLayout = 0,
    32 GetMessageW = 0,
    33 GetMonitorInfoW = 0,
    34 GetParent = 0,
    35 GetProcessWorkingSetSize = 0,
    36 GetPropW = 0,
    37 GetRawInputData = 0,
    38 GetSystemFirmwareTable = 0,
    39 GetThreadContext = 0,
    40 GetWindowLongPtrW = 0,
    41 GetWindowPlacement = 0,
    42 GetWindowTextLengthW = 0,
    43 GetWindowTextW = 0,
    44 GetWindowThreadProcessId = 0,
    45 HidD_FreePreparsedData = 0,
    46 HidD_GetAttributes = 0,
    47 HidD_GetFeature = 0,
    48 HidD_GetHidGuid = 0,
    49 HidD_GetPreparsedData = 0,
    50 HidD_GetSerialNumberString = 0,
    51 HidP_GetCaps = HIDP_STATUS_INVALID_PREPARSED_DATA,
    52 InternalGetWindowText = 0,
    53 IsIconic = 0,
    54 IsWindowVisible = 0,
    55 K32GetPerformanceInfo = 0,
    56 K32QueryWorkingSetEx = 0,
    57 LoadCursorW = 0,
    58 MapVirtualKeyExW = 0,
    59 MapVirtualKeyW = 0,
    60 MonitorFromWindow = 0,
    61 NtQueryInformationThread = STATUS_NOT_IMPLEMENTED,
    62 OpenThread = 0,
    63 PeekMessageW = 0,
    64 PostMessageW = 0,
    65 PowerClearRequest = 0,
    66 PowerCreateRequest = INVALID_HANDLE,
    67 PowerSetRequest = 0,
    68 RegGetValueW = ERROR_FILE_NOT_FOUND,
    69 RegisterClassExW = 0,
    70 RegisterRawInputDevices = 0,
    71 RemovePropW = 0,
    72 SelectObject = 0,
    73 SendMessageW = 0,
    74 SetCursor = 0,
    75 SetFocus = 0,
    76 SetPropW = 0,
    77 SetThreadDpiAwarenessContext = 0,
    78 SetWindowLongPtrW = 0,
    79 SetWindowPlacement = 0,
    80 SetWindowPos = 0,
    81 SetWindowTextW = 0,
    82 SetupDiDestroyDeviceInfoList = 0,
    83 SetupDiEnumDeviceInterfaces = 0,
    84 SetupDiGetClassDevsW = INVALID_HANDLE,
    85 SetupDiGetDeviceInterfaceDetailW = 0,
    86 ShowCursor = 0,
    87 SystemParametersInfoW = 0,
    88 Thread32First = 0,
    89 Thread32Next = 0,
    90 TranslateMessage = 0,
    91 XInputGetState = ERROR_DEVICE_NOT_CONNECTED,
    92 XInputSetState = ERROR_DEVICE_NOT_CONNECTED,
    93 timeBeginPeriod = 0,
}

/// Each forwarded function's address in mac-loader-native, 0 until first called.
static TARGETS: [AtomicUsize; FORWARDED.len()] = [const { AtomicUsize::new(0) }; FORWARDED.len()];

/// Whether each stand-in has been logged.
static WARNED: [AtomicBool; STAND_INS.len()] = [const { AtomicBool::new(false) }; STAND_INS.len()];

/// On macOS, whether the calling thread has a TEB, read where Windows code
/// reads it (`gs:[0x30]`, a TSD slot macOS reserves for it and leaves 0):
/// the fast path's one check. Linux keeps `gs` unset on threads without a
/// TEB, so there every call takes the slow path (Linux is for testing).
#[cfg(target_os = "macos")]
macro_rules! teb_or_slow {
    () => {
        "cmp qword ptr gs:[0x30], 0\nje 3f"
    };
}

#[cfg(not(target_os = "macos"))]
macro_rules! teb_or_slow {
    () => {
        "jmp 3f"
    };
}

/// From a thunk: eax is the function's index in [`FORWARDED`], the
/// arguments are where the C convention puts them (rdi, rsi, rdx, rcx, r8,
/// r9, then the stack). Calls the function with Windows' convention (rcx,
/// rdx, r8, r9, then the stack above 32 bytes of shadow space), passing on
/// twelve arguments: none of these functions takes more, or a float, or a
/// structure by value. Windows' convention keeps every register the C
/// one does (and rsi, rdi, xmm6 to xmm15 besides), so nothing is saved
/// around the call.
///
/// The fast path (label 2), once [`init`] has looked every function up and
/// the thread has its TEB: a table load, a test, the argument moves and
/// the call, about a dozen instructions. The slow path (label 3) saves the
/// arguments, lets [`enter`] look the function up and give the thread a
/// TEB, and joins it.
#[unsafe(naked)]
unsafe extern "C" fn forward() {
    core::arch::naked_asm!(
        "lea r11, [rip + {targets}]",
        "mov r11, [r11 + rax * 8]",
        "test r11, r11",
        "jz 3f",
        teb_or_slow!(),
        "2:",
        "push rbp",
        "mov rbp, rsp",
        "sub rsp, 0x60",
        "mov [rsp + 0x20], r8",
        "mov [rsp + 0x28], r9",
        "mov rax, [rbp + 0x10]",
        "mov [rsp + 0x30], rax",
        "mov rax, [rbp + 0x18]",
        "mov [rsp + 0x38], rax",
        "mov rax, [rbp + 0x20]",
        "mov [rsp + 0x40], rax",
        "mov rax, [rbp + 0x28]",
        "mov [rsp + 0x48], rax",
        "mov rax, [rbp + 0x30]",
        "mov [rsp + 0x50], rax",
        "mov rax, [rbp + 0x38]",
        "mov [rsp + 0x58], rax",
        "mov r9, rcx",
        "mov r8, rdx",
        "mov rdx, rsi",
        "mov rcx, rdi",
        "call r11",
        "leave",
        "ret",
        "3:",
        "push rbp",
        "mov rbp, rsp",
        "push rdi",
        "push rsi",
        "push rdx",
        "push rcx",
        "push r8",
        "push r9",
        "sub rsp, 0x50",
        "movups [rsp], xmm0",
        "movups [rsp + 0x10], xmm1",
        "movups [rsp + 0x20], xmm2",
        "movups [rsp + 0x30], xmm3",
        "mov edi, eax",
        "call {enter}",
        "mov r11, rax",
        "movups xmm0, [rsp]",
        "movups xmm1, [rsp + 0x10]",
        "movups xmm2, [rsp + 0x20]",
        "movups xmm3, [rsp + 0x30]",
        "add rsp, 0x50",
        "pop r9",
        "pop r8",
        "pop rcx",
        "pop rdx",
        "pop rsi",
        "pop rdi",
        "pop rbp",
        "jmp 2b",
        targets = sym TARGETS,
        enter = sym enter,
    );
}

/// The address of forwarded function `index`, the calling thread given a
/// TEB first if it has none.
extern "C" fn enter(index: u32) -> usize {
    ensure_teb();
    target(index as usize)
}

/// Forwarded function `index`'s address in mac-loader-native, looked up
/// once.
fn target(index: usize) -> usize {
    let slot = &TARGETS[index];
    match slot.load(Ordering::Relaxed) {
        0 => {
            let name = FORWARDED[index];
            let target = mac_loader_native::kernel32::resolve(name).unwrap_or_else(|| {
                tracing::error!("mac-loader-win32: mac-loader-native has no {name}");
                unknown as *const () as usize
            });
            slot.store(target, Ordering::Relaxed);
            target
        }
        target => target,
    }
}

/// In place of a forwarded function mac-loader-native lost: fails.
extern "win64" fn unknown() -> usize {
    mac_loader_native::teb::set_last_error(ERROR_CALL_NOT_IMPLEMENTED);
    0
}

/// From a stand-in's symbol: logs the first call, sets
/// `ERROR_CALL_NOT_IMPLEMENTED` and returns the function's failure.
extern "C" fn missing(index: u32) -> usize {
    ensure_teb();
    let (name, ret) = STAND_INS[index as usize];
    if !WARNED[index as usize].swap(true, Ordering::Relaxed) {
        tracing::warn!("mac-loader-win32: {name} is not there in the native macOS build (returns {ret:#x})");
    }
    mac_loader_native::teb::set_last_error(ERROR_CALL_NOT_IMPLEMENTED);
    ret
}

thread_local! {
    /// The TEB given to a thread of Mac-Loader's own, freed as it ends.
    static OWN_TEB: RefCell<Option<mac_loader_native::teb::Teb>> = const { RefCell::new(None) };
    /// Set while the thread is being given one (it may call back in).
    static ATTACHING: Cell<bool> = const { Cell::new(false) };
}

/// Gives the calling thread a TEB if it has none, as every thread has on
/// Windows: title code Mac-Loader's threads call reads it at `gs`.
pub fn ensure_teb() {
    if mac_loader_native::teb::current() != 0 || ATTACHING.with(Cell::get) {
        return;
    }
    ATTACHING.with(|a| a.set(true));
    // SAFETY: the TEB is kept in a thread local, dropped (and uninstalled)
    // as the thread ends.
    match unsafe { mac_loader_native::teb::attach() } {
        Ok(teb) => {
            let _ = OWN_TEB.try_with(|own| *own.borrow_mut() = Some(teb));
        }
        Err(e) => tracing::error!("mac-loader-win32: no TEB for a thread of mac-loader's: {e}"),
    }
    ATTACHING.with(|a| a.set(false));
}

/// Sets the process up for Mac-Loader's code: the PEB, a TEB for the
/// calling thread, and every forwarded function looked up (so calls take
/// the fast path). Call first thing in `main`.
pub fn init() {
    let processors = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
    let info = mac_loader_native::teb::ProcessInfo { image_base: 0, processors, heap: 0 };
    if let Err(e) = mac_loader_native::teb::init_process(info) {
        tracing::error!("mac-loader-win32: no PEB: {e}");
    }
    ensure_teb();
    // Every function looked up now, so that calls take the fast path.
    for index in 0..FORWARDED.len() {
        target(index);
    }
}

// --- written here ------------------------------------------------------------

/// `GetCurrentProcess()`: the only process these reach.
const CURRENT_PROCESS: usize = usize::MAX;

/// `ReadProcessMemory` of our own process: copies without faulting, false
/// if a page of the range is not readable.
///
/// # Safety
/// `buffer` holds `size` writable bytes; `read` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ReadProcessMemory(
    process: *mut c_void,
    base: *const c_void,
    buffer: *mut c_void,
    size: usize,
    read: *mut usize,
) -> i32 {
    let done = if process as usize == CURRENT_PROCESS { copy(base as usize, buffer as usize, size, false) } else { 0 };
    if !read.is_null() {
        // SAFETY: the caller's.
        unsafe { read.write(done) };
    }
    i32::from(done == size)
}

/// `NtWriteVirtualMemory` of our own process: writes without faulting and
/// without changing a protection; negative if a page of the range is not
/// writable.
///
/// # Safety
/// `buffer` holds `size` readable bytes; `written` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn NtWriteVirtualMemory(
    process: *mut c_void,
    base: *mut c_void,
    buffer: *const c_void,
    size: usize,
    written: *mut usize,
) -> i32 {
    /// Windows' answer for a page of the range that is not writable.
    const STATUS_ACCESS_VIOLATION: u32 = 0xC000_0005;
    let done = if process as usize == CURRENT_PROCESS { copy(buffer as usize, base as usize, size, true) } else { 0 };
    if !written.is_null() {
        // SAFETY: the caller's.
        unsafe { written.write(done) };
    }
    if done == size { 0 } else { STATUS_ACCESS_VIOLATION as i32 }
}

/// Copies `len` bytes from `from` to `to` in our own process through the
/// kernel, which fails a page that is not there (or, `remote_is_to`, not
/// writable at `to`; else not readable at `from`) instead of faulting.
/// Returns the bytes copied.
#[cfg(target_os = "linux")]
fn copy(from: usize, to: usize, len: usize, remote_is_to: bool) -> usize {
    if len == 0 {
        return 0;
    }
    let local = libc::iovec { iov_base: (if remote_is_to { from } else { to }) as *mut c_void, iov_len: len };
    let remote = libc::iovec { iov_base: (if remote_is_to { to } else { from }) as *mut c_void, iov_len: len };
    // SAFETY: both ranges are the caller's; the kernel checks the remote one.
    let n = unsafe {
        if remote_is_to {
            libc::process_vm_writev(libc::getpid(), &local, 1, &remote, 1, 0)
        } else {
            libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0)
        }
    };
    n.max(0) as usize
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    static mach_task_self_: u32;
    fn mach_vm_read_overwrite(task: u32, address: u64, size: u64, data: u64, outsize: *mut u64) -> i32;
    fn mach_vm_write(task: u32, address: u64, data: usize, count: u32) -> i32;
}

#[cfg(target_os = "macos")]
fn copy(from: usize, to: usize, len: usize, remote_is_to: bool) -> usize {
    if len == 0 {
        return 0;
    }
    // SAFETY: both ranges are the caller's; the kernel checks them and
    // fails instead of faulting.
    unsafe {
        let task = mach_task_self_;
        if remote_is_to {
            let Ok(count) = u32::try_from(len) else { return 0 };
            if mach_vm_write(task, to as u64, from, count) == 0 { len } else { 0 }
        } else {
            let mut out = 0u64;
            if mach_vm_read_overwrite(task, from as u64, len as u64, to as u64, &mut out) == 0 { out as usize } else { 0 }
        }
    }
}

/// For `mac_loader_core::os::io::FromRawHandle`: a descriptor for a Windows file
/// handle, which is closed; -1 if it is no open file.
#[unsafe(no_mangle)]
pub extern "C" fn mac_loader_handle_into_fd(handle: *mut c_void) -> i32 {
    mac_loader_native::kernel32::handle_into_fd(handle as usize)
}

/// For `mac_loader_core::os::io::AsRawHandle`: a new Windows file handle for a
/// duplicate of `fd`; null if none.
#[unsafe(no_mangle)]
pub extern "C" fn mac_loader_fd_to_handle(fd: i32) -> *mut c_void {
    mac_loader_native::kernel32::fd_to_handle(fd) as *mut c_void
}

// --- D3D12 Memory Allocator ----------------------------------------------------
//
// mac-loader-gpu builds its C++ shim over D3D12MA (`mac_loader_d3d12ma_*`) on Windows
// only. Placeholders until the native build has a GPU backend: no
// allocator (`E_NOTIMPL`), so mac-loader-gpu keeps to committed resources.

/// # Safety
/// Never touches its arguments.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mac_loader_d3d12ma_create(_: *mut c_void, _: *mut c_void, _: u64, _: *mut *mut c_void) -> i32 {
    E_NOTIMPL as i32
}

/// # Safety
/// Never touches its arguments.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn mac_loader_d3d12ma_texture(
    _: *mut c_void,
    _: *mut c_void,
    _: *const c_void,
    _: i32,
    _: i32,
    _: *mut *mut c_void,
    _: *mut u64,
    _: *mut u32,
    _: *mut u64,
) -> i32 {
    E_NOTIMPL as i32
}

/// # Safety
/// `a` and `b` are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mac_loader_d3d12ma_bytes(_: *mut c_void, a: *mut u64, b: *mut u64) {
    // SAFETY: the caller's.
    unsafe { zero(a, b) }
}

/// # Safety
/// `a` and `b` are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mac_loader_d3d12ma_blocks(_: *mut c_void, a: *mut u64, b: *mut u64) {
    // SAFETY: the caller's.
    unsafe { zero(a, b) }
}

/// Writes 0 through each pointer that is not null.
///
/// # Safety
/// Each is null or writable.
unsafe fn zero(a: *mut u64, b: *mut u64) {
    for p in [a, b] {
        if !p.is_null() {
            // SAFETY: the caller's.
            unsafe { p.write(0) };
        }
    }
}

#[cfg(test)]
mod tests;
