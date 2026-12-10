//! The Windows API a program's own code calls, without Windows: the
//! `kernel32.dll`/`kernelbase.dll` functions (and their `api-ms-win-core-*`
//! API sets, and the `Rtl*` ones `ntdll.dll` exports), over this crate's
//! layers: memory over [`crate::vm`], threads over [`crate::teb`],
//! exceptions over [`crate::exception`], the process state shared with
//! [`crate::crt`] (command line, environment, paths).
//!
//! What is here: virtual memory, heaps, threads (with `ExitThread`), TLS
//! and FLS, critical sections, SRW locks, condition variables, one-time
//! initialisation, `WaitOnAddress`, interlocked lists, events, semaphores,
//! mutexes and the waits on them, time and clocks, system information,
//! files, directories and the console, modules (`GetModuleHandle`,
//! `GetProcAddress`), code-page conversion, errors, and the exception API.
//! Every function is an `extern "win64"` one with Windows' own structures
//! and error codes (`GetLastError`).
//!
//! [`bind`] resolves an import, like [`crate::crt::bind`] does for the C
//! runtime; [`crate::bind`] tries both.

// The functions keep the names the program imports them by.
#![allow(non_snake_case)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mac_loader_pe::ImportSymbol;

mod file;
mod mapping;
mod memory;
mod module;
mod object;
mod park;
mod pool;
mod port;
mod resource;
mod sync;
mod system;
mod text;
mod thread;
mod timer;

pub(crate) use memory::process_heap;
pub use module::{add_dll_directory, bind_dll};
pub(crate) use module::{attach_dlls, detach_dlls, register_dll_tls};
pub(crate) use thread::{create_thread, exit_thread, run_guarded};

type Table = HashMap<&'static str, usize>;

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = Table::new();
        file::exports(&mut t);
        mapping::exports(&mut t);
        memory::exports(&mut t);
        module::exports(&mut t);
        object::exports(&mut t);
        pool::exports(&mut t);
        port::exports(&mut t);
        resource::exports(&mut t);
        sync::exports(&mut t);
        system::exports(&mut t);
        text::exports(&mut t);
        thread::exports(&mut t);
        timer::exports(&mut t);
        t
    })
}

/// Whether imports from `dll` are the Windows API's (this module's).
pub fn is_system_dll(dll: &str) -> bool {
    let dll = dll.to_ascii_lowercase();
    let dll = dll.strip_suffix(".dll").unwrap_or(&dll);
    matches!(dll, "kernel32" | "kernelbase" | "ntdll") || dll.starts_with("api-ms-win-core-")
}

/// The address of the function `name`, whichever DLL it is imported from.
pub fn resolve(name: &str) -> Option<usize> {
    table().get(name).copied()
}

/// Binds an import: `Some` for a Windows API function this module has.
pub fn bind(dll: &str, symbol: &ImportSymbol) -> Option<usize> {
    match symbol {
        ImportSymbol::Name { name, .. } if is_system_dll(dll) => resolve(name),
        _ => None,
    }
}

/// Every function name this module provides, sorted.
pub fn names() -> Vec<&'static str> {
    let mut names: Vec<_> = table().keys().copied().collect();
    names.sort_unstable();
    names
}

// --- errors -------------------------------------------------------------------

/// Win32 error codes (`GetLastError`).
pub mod error {
    pub const SUCCESS: u32 = 0;
    pub const INVALID_FUNCTION: u32 = 1;
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const PATH_NOT_FOUND: u32 = 3;
    pub const TOO_MANY_OPEN_FILES: u32 = 4;
    pub const ACCESS_DENIED: u32 = 5;
    pub const INVALID_HANDLE: u32 = 6;
    pub const NOT_ENOUGH_MEMORY: u32 = 8;
    pub const OUTOFMEMORY: u32 = 14;
    pub const NOT_SAME_DEVICE: u32 = 17;
    pub const NO_MORE_FILES: u32 = 18;
    pub const WRITE_PROTECT: u32 = 19;
    pub const BAD_LENGTH: u32 = 24;
    pub const GEN_FAILURE: u32 = 31;
    pub const SHARING_VIOLATION: u32 = 32;
    pub const HANDLE_EOF: u32 = 38;
    pub const NOT_SUPPORTED: u32 = 50;
    pub const FILE_EXISTS: u32 = 80;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const BROKEN_PIPE: u32 = 109;
    pub const DISK_FULL: u32 = 112;
    pub const INSUFFICIENT_BUFFER: u32 = 122;
    pub const INVALID_NAME: u32 = 123;
    pub const MOD_NOT_FOUND: u32 = 126;
    pub const PROC_NOT_FOUND: u32 = 127;
    pub const NEGATIVE_SEEK: u32 = 131;
    pub const DIR_NOT_EMPTY: u32 = 145;
    pub const BUSY: u32 = 170;
    pub const ALREADY_EXISTS: u32 = 183;
    pub const ENVVAR_NOT_FOUND: u32 = 203;
    pub const FILENAME_EXCED_RANGE: u32 = 206;
    pub const MORE_DATA: u32 = 234;
    pub const WAIT_TIMEOUT: u32 = 258;
    pub const NO_MORE_ITEMS: u32 = 259;
    pub const DIRECTORY: u32 = 267;
    pub const NOT_OWNER: u32 = 288;
    pub const TOO_MANY_POSTS: u32 = 298;
    pub const INVALID_ADDRESS: u32 = 487;
    pub const ABANDONED_WAIT_0: u32 = 735;
    pub const IO_PENDING: u32 = 997;
    pub const NOACCESS: u32 = 998;
    pub const INVALID_FLAGS: u32 = 1004;
    pub const NO_UNICODE_TRANSLATION: u32 = 1113;
    pub const DLL_INIT_FAILED: u32 = 1114;
    pub const MAPPED_ALIGNMENT: u32 = 1132;
    pub const TIMEOUT: u32 = 1460;
    pub const RESOURCE_DATA_NOT_FOUND: u32 = 1812;
    pub const RESOURCE_TYPE_NOT_FOUND: u32 = 1813;
    pub const RESOURCE_NAME_NOT_FOUND: u32 = 1814;
    pub const RESOURCE_LANG_NOT_FOUND: u32 = 1815;
}

/// The Win32 error for a host `errno`.
pub fn error_from_host(e: i32) -> u32 {
    match e {
        0 => error::SUCCESS,
        libc::ENOENT => error::FILE_NOT_FOUND,
        libc::ENOTDIR => error::PATH_NOT_FOUND,
        libc::EMFILE | libc::ENFILE => error::TOO_MANY_OPEN_FILES,
        libc::EACCES | libc::EPERM | libc::EISDIR => error::ACCESS_DENIED,
        libc::EBADF => error::INVALID_HANDLE,
        libc::ENOMEM => error::NOT_ENOUGH_MEMORY,
        libc::EXDEV => error::NOT_SAME_DEVICE,
        libc::EROFS => error::WRITE_PROTECT,
        libc::EEXIST => error::ALREADY_EXISTS,
        libc::EINVAL => error::INVALID_PARAMETER,
        libc::EPIPE => error::BROKEN_PIPE,
        libc::ENOSPC => error::DISK_FULL,
        libc::ENOTEMPTY => error::DIR_NOT_EMPTY,
        libc::EBUSY => error::BUSY,
        libc::ENAMETOOLONG => error::FILENAME_EXCED_RANGE,
        libc::ETIMEDOUT => error::TIMEOUT,
        _ => error::GEN_FAILURE,
    }
}

/// Sets the calling thread's last error.
pub(crate) fn set_error(code: u32) {
    crate::teb::set_last_error(code);
}

/// Sets the last error from the host's `errno`, after a libc call failed;
/// returns it.
pub(crate) fn set_error_from_host() -> u32 {
    let e = error_from_host(std::io::Error::last_os_error().raw_os_error().unwrap_or(0));
    set_error(e);
    e
}

/// Fails a call: sets the last error and gives back `value`.
pub(crate) fn fail<T>(code: u32, value: T) -> T {
    set_error(code);
    value
}

// --- strings out ----------------------------------------------------------------

/// Copies `text` out the way most Windows functions do: with its NUL if
/// `len` units hold both, returning the length without it; otherwise
/// nothing, returning the size needed with the NUL.
pub(crate) fn out_w(text: &str, buf: *mut u16, len: u32) -> u32 {
    let units: Vec<u16> = text.encode_utf16().collect();
    if buf.is_null() || units.len() >= len as usize {
        return units.len() as u32 + 1;
    }
    // SAFETY: the caller's buffer of `len` units, which holds them.
    unsafe {
        std::ptr::copy_nonoverlapping(units.as_ptr(), buf, units.len());
        *buf.add(units.len()) = 0;
    }
    units.len() as u32
}

/// [`out_w`] for narrow (UTF-8) strings.
pub(crate) fn out_a(text: &str, buf: *mut std::ffi::c_char, len: u32) -> u32 {
    let bytes = text.as_bytes();
    if buf.is_null() || bytes.len() >= len as usize {
        return bytes.len() as u32 + 1;
    }
    // SAFETY: as above.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf.cast::<u8>(), bytes.len());
        *buf.add(bytes.len()) = 0;
    }
    bytes.len() as u32
}

/// A title's wide string, `None` if null.
pub(crate) unsafe fn text_w(s: *const u16) -> Option<String> {
    // SAFETY: the title's string.
    (!s.is_null()).then(|| unsafe { crate::crt::wide(s) })
}

/// A title's narrow string, `None` if null.
pub(crate) unsafe fn text_a(s: *const std::ffi::c_char) -> Option<String> {
    // SAFETY: the title's string.
    (!s.is_null()).then(|| unsafe { crate::crt::narrow(s) })
}

// --- handles ------------------------------------------------------------------

/// What a handle refers to.
pub(crate) enum Object {
    Event(object::Event),
    Semaphore(object::Semaphore),
    Mutex(object::Mutant),
    Thread(Arc<thread::ThreadState>),
    File(file::FileObject),
    Search(Mutex<file::Search>),
    Heap(memory::Heap),
    Timer(timer::Timer),
    Port(port::Port),
    Mapping(mapping::Mapping),
    /// A real handle to this process (`DuplicateHandle` of the pseudo one).
    Process,
}

/// `INVALID_HANDLE_VALUE`, also `GetCurrentProcess()`.
pub const INVALID_HANDLE_VALUE: usize = usize::MAX;
/// `GetCurrentProcess()`.
pub const CURRENT_PROCESS: usize = usize::MAX;
/// `GetCurrentThread()`.
pub const CURRENT_THREAD: usize = usize::MAX - 1;

fn handles() -> MutexGuard<'static, HashMap<usize, Arc<Object>>> {
    static HANDLES: OnceLock<Mutex<HashMap<usize, Arc<Object>>>> = OnceLock::new();
    HANDLES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

static NEXT_HANDLE: AtomicUsize = AtomicUsize::new(0x1000);

/// A new handle to `object`.
pub(crate) fn new_handle(object: Arc<Object>) -> usize {
    if let Object::Port(p) = &*object {
        p.handle_opened();
    }
    let handle = NEXT_HANDLE.fetch_add(4, Ordering::Relaxed);
    handles().insert(handle, object);
    handle
}

/// The object behind `handle` (`CURRENT_THREAD` is the calling thread's).
pub(crate) fn object(handle: usize) -> Option<Arc<Object>> {
    if handle == CURRENT_THREAD {
        return thread::current_object();
    }
    if let Some(std) = file::std_object(handle) {
        return Some(std);
    }
    handles().get(&handle).cloned()
}

/// A descriptor of the caller's own (a duplicate) for the open file behind
/// `handle`, which is closed; -1 if `handle` is no open file. For Mac-Loader's
/// own code, whose `File::from_raw_handle` wants a descriptor off Windows.
pub fn handle_into_fd(handle: usize) -> i32 {
    let fd = object(handle).map_or(-1, |o| file::fd_of(&o));
    if fd < 0 {
        return -1;
    }
    // SAFETY: duplicates a descriptor of ours; the copy is the caller's.
    let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    close_handle(handle);
    copy
}

/// A new file handle for a duplicate of `fd` (the caller keeps `fd`); 0 if
/// it cannot be duplicated.
pub fn fd_to_handle(fd: i32) -> usize {
    file::handle_for_fd(fd)
}

/// Closes `handle`; false if it was none.
pub(crate) fn close_handle(handle: usize) -> bool {
    if file::is_std_handle(handle) || handle == CURRENT_PROCESS || handle == CURRENT_THREAD {
        return true;
    }
    let removed = handles().remove(&handle);
    if let Some(Object::Port(p)) = removed.as_deref() {
        p.handle_closed();
    }
    removed.is_some()
}

#[cfg(test)]
mod tests;
