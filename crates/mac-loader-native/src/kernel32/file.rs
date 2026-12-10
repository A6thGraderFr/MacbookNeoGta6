//! Files, directories and the console: `CreateFile`, `ReadFile` and
//! `WriteFile` (an `OVERLAPPED` offset included), sizes and positions,
//! attributes and times, `FindFirstFile`, directories, paths, and the
//! console functions, over the host's file descriptors.
//!
//! Paths go through the same mapping as the C runtime's
//! ([`crate::crt::set_path_mapper`]); paths given back to the title use
//! `\`, which the mapping turns back. I/O is synchronous: an overlapped
//! read or write completes before it returns, and says so in its
//! `OVERLAPPED` (and its event), and tells the file's completion port or
//! thread-pool I/O object (`CreateIoCompletionPort`, `CreateThreadpoolIo`)
//! the way Windows does when an operation finishes at once; `ReadFileEx`
//! and `WriteFileEx` queue their routine as an APC.

use std::ffi::c_char;
use std::fs::Metadata;
use std::mem::ManuallyDrop;
use std::os::fd::FromRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use super::system::filetime_of;
use super::{INVALID_HANDLE_VALUE, Object, Table, error, fail, new_handle, object, out_a, out_w, text_a, text_w};
use crate::crt::{exports, host_path};

/// An open file (or directory, or console stream).
pub(crate) struct FileObject {
    fd: i32,
    /// Closed with the object (the standard streams are not).
    owned: bool,
    /// The path it was opened by, as the title gave it.
    path: String,
    /// `FILE_FLAG_DELETE_ON_CLOSE`.
    delete_on_close: Option<PathBuf>,
    /// Who hears of its finished overlapped operations.
    completion: Mutex<Option<Completion>>,
    /// `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS`.
    skip_on_success: AtomicBool,
}

impl FileObject {
    fn new(fd: i32, owned: bool, path: String, delete_on_close: Option<PathBuf>) -> FileObject {
        FileObject {
            fd,
            owned,
            path,
            delete_on_close,
            completion: Mutex::new(None),
            skip_on_success: AtomicBool::new(false),
        }
    }
}

/// Where a file's finished overlapped operations go.
pub(crate) enum Completion {
    /// A completion port, with the key the file was bound with.
    Port(Arc<Object>, usize),
    /// A thread-pool I/O object.
    Pool(Arc<super::pool::PoolIo>),
}

/// Binds `file` to `completion`; false if it is not a file or is bound.
pub(crate) fn bind_completion(file: &Object, completion: Completion) -> bool {
    let Object::File(f) = file else { return false };
    let mut c = f.completion.lock().unwrap_or_else(|e| e.into_inner());
    if c.is_some() {
        return false;
    }
    *c = Some(completion);
    true
}

impl Drop for FileObject {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: our own descriptor.
            unsafe { libc::close(self.fd) };
        }
        if let Some(path) = &self.delete_on_close {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The open file behind `handle`; sets `ERROR_INVALID_HANDLE` if none.
fn file(handle: usize) -> Option<Arc<Object>> {
    match object(handle) {
        Some(o) if matches!(&*o, Object::File(_)) => Some(o),
        _ => fail(error::INVALID_HANDLE, None),
    }
}

pub(crate) fn fd_of(o: &Object) -> i32 {
    match o {
        Object::File(f) => f.fd,
        _ => -1,
    }
}

/// A new handle for a duplicate of `fd`, named by the path the host gives
/// for it; 0 if `fd` cannot be duplicated.
pub(crate) fn handle_for_fd(fd: i32) -> usize {
    // SAFETY: duplicates the caller's descriptor; the copy is the handle's.
    let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    if copy < 0 {
        return 0;
    }
    new_handle(Arc::new(Object::File(FileObject::new(copy, true, fd_path(copy), None))))
}

/// The path of the file open as `fd`, empty if the host does not say.
#[cfg(target_os = "macos")]
fn fd_path(fd: i32) -> String {
    let mut buf = [0u8; libc::PATH_MAX as usize];
    // SAFETY: `F_GETPATH` writes at most `PATH_MAX` bytes, NUL-terminated.
    if unsafe { libc::fcntl(fd, libc::F_GETPATH, buf.as_mut_ptr()) } != 0 {
        return String::new();
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

/// The path of the file open as `fd`, empty if the host does not say.
#[cfg(not(target_os = "macos"))]
fn fd_path(fd: i32) -> String {
    std::fs::read_link(format!("/proc/self/fd/{fd}")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The size of the file open as `fd`.
pub(crate) fn file_size(fd: i32) -> Option<u64> {
    metadata(fd).ok().map(|m| m.len())
}

/// What the host says about an open descriptor.
fn metadata(fd: i32) -> std::io::Result<Metadata> {
    // SAFETY: borrows the descriptor, never closing it.
    let file = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
    file.metadata()
}

// --- the standard handles ------------------------------------------------------------

/// `GetStdHandle`'s values for stdin, stdout and stderr.
const STD_HANDLES: [usize; 3] = [0x10, 0x14, 0x18];
static STD_OVERRIDE: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

pub(crate) fn is_std_handle(handle: usize) -> bool {
    STD_HANDLES.contains(&handle)
}

pub(crate) fn std_object(handle: usize) -> Option<Arc<Object>> {
    static OBJECTS: OnceLock<[Arc<Object>; 3]> = OnceLock::new();
    let i = STD_HANDLES.iter().position(|&h| h == handle)?;
    let objects = OBJECTS.get_or_init(|| {
        [0, 1, 2].map(|fd| {
            let path = ["CONIN$", "CONOUT$", "CONERR$"][fd as usize].to_string();
            Arc::new(Object::File(FileObject::new(fd, false, path, None)))
        })
    });
    Some(objects[i].clone())
}

/// Which standard stream `n` (`STD_INPUT_HANDLE` -10 and the rest) is.
fn std_index(n: u32) -> Option<usize> {
    match n as i32 {
        -10 => Some(0),
        -11 => Some(1),
        -12 => Some(2),
        _ => None,
    }
}

unsafe extern "win64" fn GetStdHandle(n: u32) -> usize {
    match std_index(n) {
        Some(i) => match STD_OVERRIDE[i].load(Ordering::Relaxed) {
            0 => STD_HANDLES[i],
            h => h,
        },
        None => fail(error::INVALID_HANDLE, INVALID_HANDLE_VALUE),
    }
}

unsafe extern "win64" fn SetStdHandle(n: u32, handle: usize) -> i32 {
    match std_index(n) {
        Some(i) => {
            STD_OVERRIDE[i].store(handle, Ordering::Relaxed);
            1
        }
        None => fail(error::INVALID_HANDLE, 0),
    }
}

// --- CreateFile -----------------------------------------------------------------------

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
const FILE_READ_DATA: u32 = 0x1;
const FILE_WRITE_DATA: u32 = 0x2;
const FILE_APPEND_DATA: u32 = 0x4;
const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
const CREATE_NEW: u32 = 1;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const OPEN_ALWAYS: u32 = 4;
const TRUNCATE_EXISTING: u32 = 5;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;

/// The error for a path the host could not open: a missing directory on
/// the way is `ERROR_PATH_NOT_FOUND`, as Windows tells them apart.
fn open_error(host: &Path) -> u32 {
    let e = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
    if e == libc::ENOENT && host.parent().is_some_and(|p| !p.as_os_str().is_empty() && !p.exists()) {
        return error::PATH_NOT_FOUND;
    }
    super::error_from_host(e)
}

fn c_path(host: &Path) -> Option<std::ffi::CString> {
    std::ffi::CString::new(host.as_os_str().as_bytes()).ok()
}

fn create_file(name: Option<String>, access: u32, disposition: u32, flags: u32) -> usize {
    let Some(name) = name else {
        return fail(error::PATH_NOT_FOUND, INVALID_HANDLE_VALUE);
    };
    let host = match name.to_ascii_uppercase().as_str() {
        "CONIN$" => PathBuf::from("/dev/stdin"),
        "CONOUT$" => PathBuf::from("/dev/stdout"),
        "NUL" | "\\\\.\\NUL" => PathBuf::from("/dev/null"),
        _ => host_path(&name),
    };
    let read = access & (GENERIC_READ | GENERIC_ALL | FILE_READ_DATA) != 0;
    let write =
        access & (GENERIC_WRITE | GENERIC_ALL | FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_ATTRIBUTES) != 0;
    let mut mode = match (read, write) {
        (_, false) => libc::O_RDONLY,
        (false, true) => libc::O_WRONLY,
        (true, true) => libc::O_RDWR,
    };
    if access & FILE_APPEND_DATA != 0 && access & (FILE_WRITE_DATA | GENERIC_WRITE | GENERIC_ALL) == 0 {
        mode |= libc::O_APPEND;
    }
    mode |= match disposition {
        CREATE_NEW => libc::O_CREAT | libc::O_EXCL,
        CREATE_ALWAYS => libc::O_CREAT | libc::O_TRUNC,
        OPEN_EXISTING => 0,
        OPEN_ALWAYS => libc::O_CREAT,
        TRUNCATE_EXISTING => libc::O_TRUNC,
        _ => return fail(error::INVALID_PARAMETER, INVALID_HANDLE_VALUE),
    };
    if host.is_dir() {
        // Only with backup semantics, and only to read it.
        if flags & FILE_FLAG_BACKUP_SEMANTICS == 0 || disposition == CREATE_NEW {
            return fail(error::ACCESS_DENIED, INVALID_HANDLE_VALUE);
        }
        mode = libc::O_RDONLY | libc::O_DIRECTORY;
    } else if mode & libc::O_TRUNC != 0 && mode & (libc::O_WRONLY | libc::O_RDWR) == 0 {
        // Truncating needs write access on POSIX; Windows asks for it too.
        mode = (mode & !libc::O_ACCMODE) | libc::O_WRONLY;
    }
    let existed = host.exists();
    let Some(path) = c_path(&host) else {
        return fail(error::INVALID_NAME, INVALID_HANDLE_VALUE);
    };
    // SAFETY: a NUL-terminated path.
    let fd = unsafe { libc::open(path.as_ptr(), mode | libc::O_CLOEXEC, 0o666) };
    if fd < 0 {
        let e = open_error(&host);
        // CREATE_NEW on an existing file is ERROR_FILE_EXISTS.
        let e = if e == error::ALREADY_EXISTS { error::FILE_EXISTS } else { e };
        return fail(e, INVALID_HANDLE_VALUE);
    }
    let delete_on_close = (flags & FILE_FLAG_DELETE_ON_CLOSE != 0).then(|| host.clone());
    let handle = new_handle(Arc::new(Object::File(FileObject::new(fd, true, name, delete_on_close))));
    let opened_existing = existed && matches!(disposition, CREATE_ALWAYS | OPEN_ALWAYS);
    super::set_error(if opened_existing { error::ALREADY_EXISTS } else { error::SUCCESS });
    handle
}

unsafe extern "win64" fn CreateFileW(
    name: *const u16,
    access: u32,
    _share: u32,
    _security: usize,
    disposition: u32,
    flags: u32,
    _template: usize,
) -> usize {
    // SAFETY: the title's string.
    create_file(unsafe { text_w(name) }, access, disposition, flags)
}

unsafe extern "win64" fn CreateFileA(
    name: *const c_char,
    access: u32,
    _share: u32,
    _security: usize,
    disposition: u32,
    flags: u32,
    _template: usize,
) -> usize {
    // SAFETY: as above.
    create_file(unsafe { text_a(name) }, access, disposition, flags)
}

/// `CREATEFILE2_EXTENDED_PARAMETERS`: size, attributes, flags, ...
#[repr(C)]
struct CreateFile2Parameters {
    size: u32,
    attributes: u32,
    flags: u32,
}

unsafe extern "win64" fn CreateFile2(
    name: *const u16,
    access: u32,
    _share: u32,
    disposition: u32,
    parameters: *const CreateFile2Parameters,
) -> usize {
    // SAFETY: the caller's parameters, if any.
    let flags = if parameters.is_null() { 0 } else { unsafe { (*parameters).flags } };
    // SAFETY: the title's string.
    create_file(unsafe { text_w(name) }, access, disposition, flags)
}

// --- reading and writing --------------------------------------------------------------

/// `OVERLAPPED`.
#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: usize,
}

const STATUS_END_OF_FILE: usize = 0xC000_0011;

/// Completes an overlapped operation: its status and count, its event,
/// and, if it succeeded, the file's completion port or pool I/O object.
unsafe fn complete(file: &Object, overlapped: *mut Overlapped, status: usize, count: usize) {
    // SAFETY: the caller's OVERLAPPED.
    let ov = unsafe { &mut *overlapped };
    ov.internal = status;
    ov.internal_high = count;
    // The low bit asks that no completion port be told.
    let quiet = ov.event & 1 != 0;
    let event = ov.event & !1;
    if event != 0
        && let Some(o) = object(event)
        && let Object::Event(e) = &*o
    {
        super::object::set_event(e, true);
    }
    // An operation that fails at once tells no one: its caller hears.
    let Object::File(f) = file else { return };
    if status != 0 || quiet || f.skip_on_success.load(Ordering::Relaxed) {
        return;
    }
    match &*f.completion.lock().unwrap_or_else(|e| e.into_inner()) {
        Some(Completion::Port(port, key)) => {
            if let Object::Port(p) = &**port {
                let overlapped = overlapped as usize;
                p.post(super::port::Packet { bytes: count as u32, key: *key, overlapped, status: 0, error: 0 });
            }
        }
        Some(Completion::Pool(io)) => super::pool::io_completed(io, overlapped as usize, 0, count),
        None => {}
    }
}

/// Runs a read or write until it is done or fails (EINTR retried).
fn transfer(mut f: impl FnMut() -> isize) -> Result<usize, u32> {
    loop {
        let n = f();
        if n >= 0 {
            return Ok(n as usize);
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            return Err(super::set_error_from_host());
        }
    }
}

unsafe extern "win64" fn ReadFile(
    handle: usize,
    buf: *mut u8,
    count: u32,
    read: *mut u32,
    overlapped: *mut Overlapped,
) -> i32 {
    let Some(o) = file(handle) else { return 0 };
    let fd = fd_of(&o);
    if is_std_handle(handle) && fd == 0 {
        crate::crt::flush_all();
    }
    let result = if overlapped.is_null() {
        // SAFETY: the caller's buffer of `count` bytes.
        transfer(|| unsafe { libc::read(fd, buf.cast(), count as usize) })
    } else {
        // SAFETY: the caller's OVERLAPPED, and buffer.
        let offset = unsafe { u64::from((*overlapped).offset) | u64::from((*overlapped).offset_high) << 32 };
        transfer(|| unsafe { libc::pread(fd, buf.cast(), count as usize, offset as libc::off_t) })
    };
    match result {
        Ok(n) => {
            if !read.is_null() {
                // SAFETY: the caller's out parameter.
                unsafe { *read = n as u32 };
            }
            if !overlapped.is_null() {
                // An overlapped read at the end is a failure, as on Windows.
                let eof = n == 0 && count > 0;
                // SAFETY: the caller's OVERLAPPED.
                unsafe { complete(&o, overlapped, if eof { STATUS_END_OF_FILE } else { 0 }, n) };
                if eof {
                    return fail(error::HANDLE_EOF, 0);
                }
            }
            1
        }
        Err(_) => {
            if !read.is_null() {
                // SAFETY: as above.
                unsafe { *read = 0 };
            }
            0
        }
    }
}

unsafe extern "win64" fn WriteFile(
    handle: usize,
    buf: *const u8,
    count: u32,
    written: *mut u32,
    overlapped: *mut Overlapped,
) -> i32 {
    let Some(o) = file(handle) else { return 0 };
    let fd = fd_of(&o);
    if fd == 1 || fd == 2 {
        // What the C runtime buffered goes first.
        crate::crt::flush_all();
    }
    let result = if overlapped.is_null() {
        // SAFETY: the caller's buffer of `count` bytes.
        transfer(|| unsafe { libc::write(fd, buf.cast(), count as usize) })
    } else {
        // SAFETY: the caller's OVERLAPPED, and buffer. Offset all ones
        // means the end of the file.
        let (low, high) = unsafe { ((*overlapped).offset, (*overlapped).offset_high) };
        if low == u32::MAX && high == u32::MAX {
            // SAFETY: as above.
            transfer(|| unsafe {
                libc::lseek(fd, 0, libc::SEEK_END);
                libc::write(fd, buf.cast(), count as usize)
            })
        } else {
            let offset = u64::from(low) | u64::from(high) << 32;
            // SAFETY: as above.
            transfer(|| unsafe { libc::pwrite(fd, buf.cast(), count as usize, offset as libc::off_t) })
        }
    };
    match result {
        Ok(n) => {
            if !written.is_null() {
                // SAFETY: the caller's out parameter.
                unsafe { *written = n as u32 };
            }
            if !overlapped.is_null() {
                // SAFETY: the caller's OVERLAPPED.
                unsafe { complete(&o, overlapped, 0, n) };
            }
            1
        }
        Err(_) => 0,
    }
}

/// `LPOVERLAPPED_COMPLETION_ROUTINE`.
type IoRoutine = unsafe extern "win64" fn(u32, u32, usize);

/// Queues `routine(error, bytes, overlapped)` for the calling thread's next
/// alertable wait, as `ReadFileEx` and `WriteFileEx` do; fills in the
/// `OVERLAPPED` (but not its event, which those leave to the title).
fn queue_routine(routine: usize, overlapped: *mut Overlapped, status: usize, error: u32, bytes: usize) {
    // SAFETY: the caller's OVERLAPPED.
    unsafe {
        (*overlapped).internal = status;
        (*overlapped).internal_high = bytes;
    }
    let overlapped = overlapped as usize;
    let state = super::thread::current_state();
    super::object::queue_apc(
        &state,
        Box::new(move || {
            // SAFETY: the title's completion routine.
            let f: IoRoutine = unsafe { std::mem::transmute(routine) };
            // SAFETY: called as the title asked, with its OVERLAPPED.
            unsafe { f(error, bytes as u32, overlapped) };
        }),
    );
}

unsafe extern "win64" fn ReadFileEx(
    handle: usize,
    buf: *mut u8,
    count: u32,
    overlapped: *mut Overlapped,
    routine: usize,
) -> i32 {
    let Some(o) = file(handle) else { return 0 };
    if overlapped.is_null() || routine == 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let fd = fd_of(&o);
    // SAFETY: the caller's OVERLAPPED.
    let offset = unsafe { u64::from((*overlapped).offset) | u64::from((*overlapped).offset_high) << 32 };
    // SAFETY: the caller's buffer of `count` bytes.
    match transfer(|| unsafe { libc::pread(fd, buf.cast(), count as usize, offset as libc::off_t) }) {
        Ok(n) => {
            // A read at the end is pending, and its routine hears of the end.
            let eof = n == 0 && count > 0;
            let (status, e) = if eof { (STATUS_END_OF_FILE, error::HANDLE_EOF) } else { (0, 0) };
            queue_routine(routine, overlapped, status, e, n);
            1
        }
        Err(_) => 0,
    }
}

unsafe extern "win64" fn WriteFileEx(
    handle: usize,
    buf: *const u8,
    count: u32,
    overlapped: *mut Overlapped,
    routine: usize,
) -> i32 {
    let Some(o) = file(handle) else { return 0 };
    if overlapped.is_null() || routine == 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let fd = fd_of(&o);
    // SAFETY: the caller's OVERLAPPED.
    let (low, high) = unsafe { ((*overlapped).offset, (*overlapped).offset_high) };
    let result = if low == u32::MAX && high == u32::MAX {
        // SAFETY: the caller's buffer of `count` bytes.
        transfer(|| unsafe {
            libc::lseek(fd, 0, libc::SEEK_END);
            libc::write(fd, buf.cast(), count as usize)
        })
    } else {
        let offset = u64::from(low) | u64::from(high) << 32;
        // SAFETY: as above.
        transfer(|| unsafe { libc::pwrite(fd, buf.cast(), count as usize, offset as libc::off_t) })
    };
    match result {
        Ok(n) => {
            queue_routine(routine, overlapped, 0, 0, n);
            1
        }
        Err(_) => 0,
    }
}

const FILE_SKIP_COMPLETION_PORT_ON_SUCCESS: u8 = 1;
const FILE_SKIP_SET_EVENT_ON_HANDLE: u8 = 2;

unsafe extern "win64" fn SetFileCompletionNotificationModes(handle: usize, flags: u8) -> i32 {
    let Some(o) = file(handle) else { return 0 };
    if flags & !(FILE_SKIP_COMPLETION_PORT_ON_SUCCESS | FILE_SKIP_SET_EVENT_ON_HANDLE) != 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    if let Object::File(f) = &*o {
        f.skip_on_success.store(flags & FILE_SKIP_COMPLETION_PORT_ON_SUCCESS != 0, Ordering::Relaxed);
    }
    1
}

unsafe extern "win64" fn GetOverlappedResult(
    _handle: usize,
    overlapped: *mut Overlapped,
    count: *mut u32,
    _wait: i32,
) -> i32 {
    // SAFETY: an OVERLAPPED a read or write here completed.
    let (status, n) = unsafe { ((*overlapped).internal, (*overlapped).internal_high) };
    if !count.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *count = n as u32 };
    }
    match status {
        0 => 1,
        STATUS_END_OF_FILE => fail(error::HANDLE_EOF, 0),
        _ => fail(error::GEN_FAILURE, 0),
    }
}

unsafe extern "win64" fn GetOverlappedResultEx(
    handle: usize,
    overlapped: *mut Overlapped,
    count: *mut u32,
    _ms: u32,
    _alertable: i32,
) -> i32 {
    // SAFETY: as above.
    unsafe { GetOverlappedResult(handle, overlapped, count, 1) }
}

/// Nothing is ever pending: `ERROR_NOT_FOUND`.
unsafe extern "win64" fn CancelIo(_handle: usize) -> i32 {
    fail(1168, 0)
}

unsafe extern "win64" fn CancelIoEx(_handle: usize, _overlapped: usize) -> i32 {
    fail(1168, 0)
}

// --- size and position ----------------------------------------------------------------

const FILE_BEGIN: u32 = 0;
const FILE_CURRENT: u32 = 1;
const FILE_END: u32 = 2;

fn seek(handle: usize, distance: i64, method: u32) -> Option<u64> {
    let o = file(handle)?;
    let whence = match method {
        FILE_BEGIN => libc::SEEK_SET,
        FILE_CURRENT => libc::SEEK_CUR,
        FILE_END => libc::SEEK_END,
        _ => return fail(error::INVALID_PARAMETER, None),
    };
    // SAFETY: an open descriptor.
    let at = unsafe { libc::lseek(fd_of(&o), distance as libc::off_t, whence) };
    if at < 0 {
        let e = std::io::Error::last_os_error().raw_os_error();
        return fail(
            if e == Some(libc::EINVAL) { error::NEGATIVE_SEEK } else { super::error_from_host(e.unwrap_or(0)) },
            None,
        );
    }
    Some(at as u64)
}

unsafe extern "win64" fn SetFilePointer(handle: usize, low: i32, high: *mut i32, method: u32) -> u32 {
    // Without `high` the distance is a signed 32-bit one.
    // SAFETY: the caller's in/out parameter.
    let distance =
        if high.is_null() { i64::from(low) } else { i64::from(unsafe { *high }) << 32 | i64::from(low as u32) };
    match seek(handle, distance, method) {
        Some(at) => {
            if !high.is_null() {
                // SAFETY: as above.
                unsafe { *high = (at >> 32) as i32 };
            }
            super::set_error(error::SUCCESS);
            at as u32
        }
        None => u32::MAX, // INVALID_SET_FILE_POINTER
    }
}

unsafe extern "win64" fn SetFilePointerEx(handle: usize, distance: i64, new: *mut i64, method: u32) -> i32 {
    match seek(handle, distance, method) {
        Some(at) => {
            if !new.is_null() {
                // SAFETY: the caller's out parameter.
                unsafe { *new = at as i64 };
            }
            1
        }
        None => 0,
    }
}

fn size_of(handle: usize) -> Option<u64> {
    let o = file(handle)?;
    match metadata(fd_of(&o)) {
        Ok(m) => Some(m.len()),
        Err(e) => fail(super::error_from_host(e.raw_os_error().unwrap_or(0)), None),
    }
}

unsafe extern "win64" fn GetFileSize(handle: usize, high: *mut u32) -> u32 {
    let Some(size) = size_of(handle) else {
        return u32::MAX;
    };
    if !high.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *high = (size >> 32) as u32 };
    }
    super::set_error(error::SUCCESS);
    size as u32
}

unsafe extern "win64" fn GetFileSizeEx(handle: usize, size: *mut i64) -> i32 {
    let Some(s) = size_of(handle) else { return 0 };
    // SAFETY: the caller's out parameter.
    unsafe { *size = s as i64 };
    1
}

unsafe extern "win64" fn SetEndOfFile(handle: usize) -> i32 {
    let Some(o) = file(handle) else { return 0 };
    let fd = fd_of(&o);
    // SAFETY: an open descriptor.
    let ok = unsafe {
        let at = libc::lseek(fd, 0, libc::SEEK_CUR);
        at >= 0 && libc::ftruncate(fd, at) == 0
    };
    if ok { 1 } else { fail(super::set_error_from_host(), 0) }
}

unsafe extern "win64" fn FlushFileBuffers(handle: usize) -> i32 {
    let Some(o) = file(handle) else { return 0 };
    let fd = fd_of(&o);
    if fd <= 2 {
        crate::crt::flush_all();
        return 1;
    }
    // SAFETY: an open descriptor.
    unsafe { libc::fsync(fd) };
    1
}

const FILE_TYPE_UNKNOWN: u32 = 0;
const FILE_TYPE_DISK: u32 = 1;
const FILE_TYPE_CHAR: u32 = 2;
const FILE_TYPE_PIPE: u32 = 3;

unsafe extern "win64" fn GetFileType(handle: usize) -> u32 {
    use std::os::unix::fs::FileTypeExt;
    let Some(o) = file(handle) else {
        return FILE_TYPE_UNKNOWN;
    };
    match metadata(fd_of(&o)).map(|m| m.file_type()) {
        Ok(t) if t.is_char_device() => FILE_TYPE_CHAR,
        Ok(t) if t.is_fifo() || t.is_socket() => FILE_TYPE_PIPE,
        Ok(_) => FILE_TYPE_DISK,
        Err(_) => {
            super::set_error(error::SUCCESS);
            FILE_TYPE_UNKNOWN
        }
    }
}

// --- attributes and times ---------------------------------------------------------------

const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;

/// What Windows reports about a file: attributes, times, size.
#[derive(Clone, Copy)]
struct Info {
    attributes: u32,
    created: u64,
    accessed: u64,
    written: u64,
    size: u64,
}

fn time(t: std::io::Result<SystemTime>) -> u64 {
    t.map(filetime_of).unwrap_or(0)
}

fn info(m: &Metadata) -> Info {
    let mut attributes = if m.is_dir() { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_ARCHIVE };
    if m.permissions().readonly() {
        attributes |= FILE_ATTRIBUTE_READONLY;
    }
    let written = time(m.modified());
    Info {
        attributes,
        created: m.created().map(filetime_of).unwrap_or(written),
        accessed: time(m.accessed()),
        written,
        size: if m.is_dir() { 0 } else { m.len() },
    }
}

/// What the host says about a title's path, or the Windows error.
fn path_info(name: Option<String>) -> Result<Info, u32> {
    let name = name.ok_or(error::PATH_NOT_FOUND)?;
    let host = host_path(&name);
    match std::fs::metadata(&host) {
        Ok(m) => Ok(info(&m)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(if host.parent().is_some_and(|p| !p.as_os_str().is_empty() && !p.exists()) {
                error::PATH_NOT_FOUND
            } else {
                error::FILE_NOT_FOUND
            })
        }
        Err(e) => Err(super::error_from_host(e.raw_os_error().unwrap_or(0))),
    }
}

unsafe extern "win64" fn GetFileAttributesW(name: *const u16) -> u32 {
    // SAFETY: the title's string.
    path_info(unsafe { text_w(name) }).map_or_else(|e| fail(e, INVALID_FILE_ATTRIBUTES), |i| i.attributes)
}

unsafe extern "win64" fn GetFileAttributesA(name: *const c_char) -> u32 {
    // SAFETY: as above.
    path_info(unsafe { text_a(name) }).map_or_else(|e| fail(e, INVALID_FILE_ATTRIBUTES), |i| i.attributes)
}

/// `WIN32_FILE_ATTRIBUTE_DATA` (36 bytes, 4-byte aligned).
unsafe fn write_attribute_data(out: *mut u8, i: &Info) {
    // SAFETY: the caller's 36 bytes.
    unsafe {
        out.cast::<u32>().write_unaligned(i.attributes);
        out.add(4).cast::<u64>().write_unaligned(i.created);
        out.add(12).cast::<u64>().write_unaligned(i.accessed);
        out.add(20).cast::<u64>().write_unaligned(i.written);
        out.add(28).cast::<u32>().write_unaligned((i.size >> 32) as u32);
        out.add(32).cast::<u32>().write_unaligned(i.size as u32);
    }
}

unsafe extern "win64" fn GetFileAttributesExW(name: *const u16, _level: u32, out: *mut u8) -> i32 {
    // SAFETY: the title's string and structure.
    match path_info(unsafe { text_w(name) }) {
        Ok(i) => {
            unsafe { write_attribute_data(out, &i) };
            1
        }
        Err(e) => fail(e, 0),
    }
}

unsafe extern "win64" fn GetFileAttributesExA(name: *const c_char, _level: u32, out: *mut u8) -> i32 {
    // SAFETY: as above.
    match path_info(unsafe { text_a(name) }) {
        Ok(i) => {
            unsafe { write_attribute_data(out, &i) };
            1
        }
        Err(e) => fail(e, 0),
    }
}

fn set_attributes(name: Option<String>, attributes: u32) -> i32 {
    let Some(name) = name else {
        return fail(error::PATH_NOT_FOUND, 0);
    };
    let host = host_path(&name);
    match std::fs::metadata(&host) {
        Ok(m) => {
            let mut p = m.permissions();
            p.set_readonly(attributes & FILE_ATTRIBUTE_READONLY != 0);
            match std::fs::set_permissions(&host, p) {
                Ok(()) => 1,
                Err(e) => fail(super::error_from_host(e.raw_os_error().unwrap_or(0)), 0),
            }
        }
        Err(_) => fail(error::FILE_NOT_FOUND, 0),
    }
}

unsafe extern "win64" fn SetFileAttributesW(name: *const u16, attributes: u32) -> i32 {
    // SAFETY: the title's string.
    set_attributes(unsafe { text_w(name) }, attributes)
}

unsafe extern "win64" fn SetFileAttributesA(name: *const c_char, attributes: u32) -> i32 {
    // SAFETY: as above.
    set_attributes(unsafe { text_a(name) }, attributes)
}

fn handle_info(handle: usize) -> Option<Info> {
    let o = file(handle)?;
    match metadata(fd_of(&o)) {
        Ok(m) => Some(info(&m)),
        Err(e) => fail(super::error_from_host(e.raw_os_error().unwrap_or(0)), None),
    }
}

/// `BY_HANDLE_FILE_INFORMATION` (52 bytes).
unsafe extern "win64" fn GetFileInformationByHandle(handle: usize, out: *mut u8) -> i32 {
    use std::os::unix::fs::MetadataExt;
    let Some(i) = handle_info(handle) else {
        return 0;
    };
    let Some(m) = file(handle).and_then(|o| metadata(fd_of(&o)).ok()) else {
        return 0;
    };
    // SAFETY: the caller's 52 bytes.
    unsafe {
        write_attribute_data(out, &i);
        // The volume serial sits before the size in this one.
        out.add(28).cast::<u32>().write_unaligned(m.dev() as u32);
        out.add(32).cast::<u32>().write_unaligned((i.size >> 32) as u32);
        out.add(36).cast::<u32>().write_unaligned(i.size as u32);
        out.add(40).cast::<u32>().write_unaligned(m.nlink() as u32);
        out.add(44).cast::<u32>().write_unaligned((m.ino() >> 32) as u32);
        out.add(48).cast::<u32>().write_unaligned(m.ino() as u32);
    }
    1
}

const FILE_BASIC_INFO: u32 = 0;
const FILE_STANDARD_INFO: u32 = 1;
const FILE_NAME_INFO: u32 = 2;

unsafe extern "win64" fn GetFileInformationByHandleEx(handle: usize, class: u32, out: *mut u8, size: u32) -> i32 {
    let Some(i) = handle_info(handle) else {
        return 0;
    };
    let needed = match class {
        FILE_BASIC_INFO => 40,
        FILE_STANDARD_INFO => 24,
        FILE_NAME_INFO => 8,
        _ => return fail(error::INVALID_PARAMETER, 0),
    };
    if size < needed {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    // SAFETY: the caller's buffer of `size` bytes, checked above.
    unsafe {
        match class {
            FILE_BASIC_INFO => {
                out.cast::<u64>().write_unaligned(i.created);
                out.add(8).cast::<u64>().write_unaligned(i.accessed);
                out.add(16).cast::<u64>().write_unaligned(i.written);
                out.add(24).cast::<u64>().write_unaligned(i.written);
                out.add(32).cast::<u32>().write_unaligned(i.attributes);
                out.add(36).cast::<u32>().write_unaligned(0);
            }
            FILE_STANDARD_INFO => {
                out.cast::<u64>().write_unaligned(i.size.next_multiple_of(4096));
                out.add(8).cast::<u64>().write_unaligned(i.size);
                out.add(16).cast::<u32>().write_unaligned(1);
                out.add(20).write(0);
                out.add(21).write(u8::from(i.attributes & FILE_ATTRIBUTE_DIRECTORY != 0));
                out.add(22).cast::<u16>().write_unaligned(0);
            }
            _ => {
                let Some(o) = file(handle) else { return 0 };
                let Object::File(f) = &*o else { return 0 };
                let name: Vec<u16> = f.path.encode_utf16().collect();
                let bytes = name.len() * 2;
                out.cast::<u32>().write_unaligned(bytes as u32);
                if 4 + bytes > size as usize {
                    return fail(error::MORE_DATA, 0);
                }
                std::ptr::copy_nonoverlapping(name.as_ptr().cast::<u8>(), out.add(4), bytes);
            }
        }
    }
    1
}

unsafe extern "win64" fn GetFileTime(handle: usize, created: *mut u64, accessed: *mut u64, written: *mut u64) -> i32 {
    let Some(i) = handle_info(handle) else {
        return 0;
    };
    // SAFETY: the caller's out parameters, if any.
    unsafe {
        for (out, value) in [(created, i.created), (accessed, i.accessed), (written, i.written)] {
            if !out.is_null() {
                out.write_unaligned(value);
            }
        }
    }
    1
}

unsafe extern "win64" fn SetFileTime(
    handle: usize,
    _created: *const u64,
    accessed: *const u64,
    written: *const u64,
) -> i32 {
    let Some(o) = file(handle) else { return 0 };
    let spec = |t: *const u64| {
        if t.is_null() {
            return libc::timespec { tv_sec: 0, tv_nsec: libc::UTIME_OMIT };
        }
        // SAFETY: the caller's FILETIME.
        let t = unsafe { t.read_unaligned() };
        let unix = t.saturating_sub(super::system::FILETIME_UNIX_EPOCH);
        libc::timespec { tv_sec: (unix / 10_000_000) as libc::time_t, tv_nsec: ((unix % 10_000_000) * 100) as _ }
    };
    let times = [spec(accessed), spec(written)];
    // SAFETY: an open descriptor and two times.
    if unsafe { libc::futimens(fd_of(&o), times.as_ptr()) } == 0 { 1 } else { fail(super::set_error_from_host(), 0) }
}

unsafe extern "win64" fn GetFinalPathNameByHandleW(handle: usize, buf: *mut u16, len: u32, _flags: u32) -> u32 {
    let Some(o) = file(handle) else { return 0 };
    let Object::File(f) = &*o else { return 0 };
    out_w(&full_path(&f.path), buf, len)
}

// --- directories and names ----------------------------------------------------------------

/// Runs a host call on a title's path; 1, or 0 with the error.
fn on_path(name: Option<String>, f: impl FnOnce(&Path) -> std::io::Result<()>) -> i32 {
    let Some(name) = name else {
        return fail(error::PATH_NOT_FOUND, 0);
    };
    let host = host_path(&name);
    match f(&host) {
        Ok(()) => 1,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let missing_dir = host.parent().is_some_and(|p| !p.as_os_str().is_empty() && !p.exists());
            fail(if missing_dir { error::PATH_NOT_FOUND } else { error::FILE_NOT_FOUND }, 0)
        }
        Err(e) => fail(super::error_from_host(e.raw_os_error().unwrap_or(0)), 0),
    }
}

unsafe extern "win64" fn DeleteFileW(name: *const u16) -> i32 {
    // SAFETY: the title's string.
    on_path(unsafe { text_w(name) }, |p| std::fs::remove_file(p))
}

unsafe extern "win64" fn DeleteFileA(name: *const c_char) -> i32 {
    // SAFETY: as above.
    on_path(unsafe { text_a(name) }, |p| std::fs::remove_file(p))
}

unsafe extern "win64" fn CreateDirectoryW(name: *const u16, _security: usize) -> i32 {
    // SAFETY: as above.
    on_path(unsafe { text_w(name) }, |p| std::fs::create_dir(p))
}

unsafe extern "win64" fn CreateDirectoryA(name: *const c_char, _security: usize) -> i32 {
    // SAFETY: as above.
    on_path(unsafe { text_a(name) }, |p| std::fs::create_dir(p))
}

unsafe extern "win64" fn RemoveDirectoryW(name: *const u16) -> i32 {
    // SAFETY: as above.
    on_path(unsafe { text_w(name) }, |p| std::fs::remove_dir(p))
}

unsafe extern "win64" fn RemoveDirectoryA(name: *const c_char) -> i32 {
    // SAFETY: as above.
    on_path(unsafe { text_a(name) }, |p| std::fs::remove_dir(p))
}

const MOVEFILE_REPLACE_EXISTING: u32 = 1;

fn move_file(from: Option<String>, to: Option<String>, flags: u32) -> i32 {
    let Some(to) = to else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    let target = host_path(&to);
    if flags & MOVEFILE_REPLACE_EXISTING == 0 && target.exists() {
        return fail(error::ALREADY_EXISTS, 0);
    }
    on_path(from, |p| std::fs::rename(p, &target))
}

unsafe extern "win64" fn MoveFileW(from: *const u16, to: *const u16) -> i32 {
    // SAFETY: the title's strings.
    unsafe { move_file(text_w(from), text_w(to), 0) }
}

unsafe extern "win64" fn MoveFileA(from: *const c_char, to: *const c_char) -> i32 {
    // SAFETY: as above.
    unsafe { move_file(text_a(from), text_a(to), 0) }
}

unsafe extern "win64" fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32 {
    // SAFETY: as above.
    unsafe { move_file(text_w(from), text_w(to), flags) }
}

unsafe extern "win64" fn MoveFileExA(from: *const c_char, to: *const c_char, flags: u32) -> i32 {
    // SAFETY: as above.
    unsafe { move_file(text_a(from), text_a(to), flags) }
}

fn copy_file(from: Option<String>, to: Option<String>, fail_if_exists: bool) -> i32 {
    let Some(to) = to else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    let target = host_path(&to);
    if fail_if_exists && target.exists() {
        return fail(error::FILE_EXISTS, 0);
    }
    on_path(from, |p| std::fs::copy(p, &target).map(drop))
}

unsafe extern "win64" fn CopyFileW(from: *const u16, to: *const u16, fail_if_exists: i32) -> i32 {
    // SAFETY: the title's strings.
    unsafe { copy_file(text_w(from), text_w(to), fail_if_exists != 0) }
}

unsafe extern "win64" fn CopyFileA(from: *const c_char, to: *const c_char, fail_if_exists: i32) -> i32 {
    // SAFETY: as above.
    unsafe { copy_file(text_a(from), text_a(to), fail_if_exists != 0) }
}

/// The host's current directory, as the title sees paths (with `\`).
fn current_dir() -> String {
    std::env::current_dir().map(|p| p.to_string_lossy().replace('/', "\\")).unwrap_or_else(|_| "\\".into())
}

unsafe extern "win64" fn GetCurrentDirectoryW(len: u32, buf: *mut u16) -> u32 {
    out_w(&current_dir(), buf, len)
}

unsafe extern "win64" fn GetCurrentDirectoryA(len: u32, buf: *mut c_char) -> u32 {
    out_a(&current_dir(), buf, len)
}

unsafe extern "win64" fn SetCurrentDirectoryW(name: *const u16) -> i32 {
    // SAFETY: the title's string.
    on_path(unsafe { text_w(name) }, |p| std::env::set_current_dir(p))
}

unsafe extern "win64" fn SetCurrentDirectoryA(name: *const c_char) -> i32 {
    // SAFETY: as above.
    on_path(unsafe { text_a(name) }, |p| std::env::set_current_dir(p))
}

/// A title's path made absolute and tidied (`.` and `..` gone, `\`
/// separators), as `GetFullPathName` gives it.
pub(crate) fn full_path(name: &str) -> String {
    let name = name.replace('/', "\\");
    let name = name.strip_prefix("\\\\?\\").unwrap_or(&name);
    let drive = name.len() >= 2 && name.as_bytes()[1] == b':';
    let absolute = name.starts_with('\\') || drive;
    let joined = if absolute { name.to_string() } else { format!("{}\\{name}", current_dir()) };
    let (prefix, rest) =
        if joined.len() >= 2 && joined.as_bytes()[1] == b':' { joined.split_at(2) } else { ("", joined.as_str()) };
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    let trailing = rest.ends_with('\\') && !parts.is_empty();
    format!("{prefix}\\{}{}", parts.join("\\"), if trailing { "\\" } else { "" })
}

unsafe extern "win64" fn GetFullPathNameW(name: *const u16, len: u32, buf: *mut u16, file_part: *mut *mut u16) -> u32 {
    // SAFETY: the title's string.
    let Some(name) = (unsafe { text_w(name) }) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    let full = full_path(&name);
    let n = out_w(&full, buf, len);
    if n < len && !file_part.is_null() {
        let last = full.rfind('\\').map_or(0, |i| i + 1);
        let offset = full[..last].encode_utf16().count();
        // SAFETY: the caller's out parameter, into its buffer.
        unsafe { *file_part = if last == full.len() { std::ptr::null_mut() } else { buf.add(offset) } };
    }
    n
}

unsafe extern "win64" fn GetFullPathNameA(
    name: *const c_char,
    len: u32,
    buf: *mut c_char,
    file_part: *mut *mut c_char,
) -> u32 {
    // SAFETY: the title's string.
    let Some(name) = (unsafe { text_a(name) }) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    let full = full_path(&name);
    let n = out_a(&full, buf, len);
    if n < len && !file_part.is_null() {
        let last = full.rfind('\\').map_or(0, |i| i + 1);
        // SAFETY: as above.
        unsafe { *file_part = if last == full.len() { std::ptr::null_mut() } else { buf.add(last) } };
    }
    n
}

/// The host's temporary directory, with the trailing `\` Windows gives.
fn temp_dir() -> String {
    let dir = std::env::temp_dir().to_string_lossy().replace('/', "\\");
    if dir.ends_with('\\') { dir } else { dir + "\\" }
}

unsafe extern "win64" fn GetTempPathW(len: u32, buf: *mut u16) -> u32 {
    out_w(&temp_dir(), buf, len)
}

unsafe extern "win64" fn GetTempPathA(len: u32, buf: *mut c_char) -> u32 {
    out_a(&temp_dir(), buf, len)
}

unsafe extern "win64" fn GetTempPath2W(len: u32, buf: *mut u16) -> u32 {
    out_w(&temp_dir(), buf, len)
}

unsafe extern "win64" fn GetTempFileNameW(dir: *const u16, prefix: *const u16, unique: u32, buf: *mut u16) -> u32 {
    // SAFETY: the title's strings.
    let (Some(dir), prefix) = (unsafe { text_w(dir) }, unsafe { text_w(prefix) }.unwrap_or_default()) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    let prefix: String = prefix.chars().take(3).collect();
    let sep = if dir.ends_with('\\') || dir.ends_with('/') { "" } else { "\\" };
    let mut n =
        if unique != 0 { unique & 0xffff } else { (std::process::id() ^ crate::teb::thread_id() as u32) & 0xffff };
    loop {
        let name = format!("{dir}{sep}{prefix}{n:X}.TMP");
        if unique != 0 {
            out_w(&name, buf, 260);
            return n;
        }
        // Made, so that the name is the caller's.
        if std::fs::OpenOptions::new().write(true).create_new(true).open(host_path(&name)).is_ok() {
            out_w(&name, buf, 260);
            return n;
        }
        if !host_path(&dir).is_dir() {
            return fail(error::DIRECTORY, 0);
        }
        n = (n + 1) & 0xffff;
    }
}

unsafe extern "win64" fn GetLongPathNameW(short: *const u16, buf: *mut u16, len: u32) -> u32 {
    // SAFETY: the title's string.
    let Some(name) = (unsafe { text_w(short) }) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    if !host_path(&name).exists() {
        return fail(error::FILE_NOT_FOUND, 0);
    }
    out_w(&name, buf, len)
}

unsafe extern "win64" fn GetShortPathNameW(long: *const u16, buf: *mut u16, len: u32) -> u32 {
    // SAFETY: as above.
    unsafe { GetLongPathNameW(long, buf, len) }
}

const DRIVE_FIXED: u32 = 3;

unsafe extern "win64" fn GetDriveTypeW(_root: *const u16) -> u32 {
    DRIVE_FIXED
}

unsafe extern "win64" fn GetDriveTypeA(_root: *const c_char) -> u32 {
    DRIVE_FIXED
}

unsafe extern "win64" fn GetLogicalDrives() -> u32 {
    1 << 2 // C:
}

/// (bytes free to the caller, total bytes, bytes free) of the file system
/// holding `name` (the current directory without one).
fn disk_space(name: Option<String>) -> Option<(u64, u64, u64)> {
    let host = name.map_or_else(|| PathBuf::from("."), |n| host_path(&n));
    let path = c_path(&host)?;
    // SAFETY: a NUL-terminated path, a structure to fill.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut s) } != 0 {
        return fail(super::set_error_from_host(), None);
    }
    let unit = s.f_frsize as u64;
    Some((s.f_bavail as u64 * unit, s.f_blocks as u64 * unit, s.f_bfree as u64 * unit))
}

unsafe extern "win64" fn GetDiskFreeSpaceExW(
    name: *const u16,
    available: *mut u64,
    total: *mut u64,
    free: *mut u64,
) -> i32 {
    // SAFETY: the title's string.
    let Some((a, t, f)) = disk_space(unsafe { text_w(name) }) else {
        return 0;
    };
    // SAFETY: the caller's out parameters, if any.
    unsafe {
        for (out, value) in [(available, a), (total, t), (free, f)] {
            if !out.is_null() {
                *out = value;
            }
        }
    }
    1
}

unsafe extern "win64" fn GetDiskFreeSpaceExA(
    name: *const c_char,
    available: *mut u64,
    total: *mut u64,
    free: *mut u64,
) -> i32 {
    // SAFETY: as above.
    let Some((a, t, f)) = disk_space(unsafe { text_a(name) }) else {
        return 0;
    };
    // SAFETY: as above.
    unsafe {
        for (out, value) in [(available, a), (total, t), (free, f)] {
            if !out.is_null() {
                *out = value;
            }
        }
    }
    1
}

unsafe extern "win64" fn GetVolumeInformationW(
    _root: *const u16,
    name: *mut u16,
    name_len: u32,
    serial: *mut u32,
    max_component: *mut u32,
    flags: *mut u32,
    fs_name: *mut u16,
    fs_len: u32,
) -> i32 {
    // SAFETY: the caller's out parameters, if any.
    unsafe {
        if !name.is_null() {
            out_w("mac-loader", name, name_len);
        }
        if !serial.is_null() {
            *serial = 0x1a2b_3c4d;
        }
        if !max_component.is_null() {
            *max_component = 255;
        }
        if !flags.is_null() {
            // FILE_CASE_PRESERVED_NAMES | FILE_UNICODE_ON_DISK
            *flags = 0x2 | 0x4;
        }
        if !fs_name.is_null() {
            out_w("NTFS", fs_name, fs_len);
        }
    }
    1
}

// --- FindFirstFile ----------------------------------------------------------------------

/// A `FindFirstFile` search: what matched, and what is next.
pub(crate) struct Search {
    found: Vec<(String, Info)>,
    next: usize,
}

/// Whether `name` matches `pattern` (`*` and `?`, case folded as Windows'
/// file system folds it).
fn wildcard(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p].to_lowercase().eq(name[n].to_lowercase())) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((sp, sn)) = star {
            p = sp + 1;
            n = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

fn find(pattern: Option<String>) -> Result<Search, u32> {
    let pattern = pattern.ok_or(error::PATH_NOT_FOUND)?;
    let split = pattern.rfind(['\\', '/']);
    let (dir, glob) = match split {
        Some(i) => (&pattern[..=i], &pattern[i + 1..]),
        None => ("", pattern.as_str()),
    };
    if glob.is_empty() {
        return Err(error::FILE_NOT_FOUND);
    }
    // "*.*" is every name, dotted or not.
    let glob: Vec<char> = if glob == "*.*" { vec!['*'] } else { glob.chars().collect() };
    let host = if dir.is_empty() { PathBuf::from(".") } else { host_path(dir) };
    let entries = std::fs::read_dir(&host).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => error::PATH_NOT_FOUND,
        _ => super::error_from_host(e.raw_os_error().unwrap_or(0)),
    })?;
    let mut found = Vec::new();
    // Every directory but a root lists itself and its parent first.
    if host.parent().is_some() {
        for special in [".", ".."] {
            if wildcard(&glob, &special.chars().collect::<Vec<_>>())
                && let Ok(m) = std::fs::metadata(host.join(special))
            {
                found.push((special.to_string(), info(&m)));
            }
        }
    }
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if wildcard(&glob, &name.chars().collect::<Vec<_>>()) {
            // Links are followed, as Windows reports what they point to.
            if let Ok(m) = std::fs::metadata(entry.path()) {
                found.push((name, info(&m)));
            }
        }
    }
    if found.is_empty() {
        return Err(error::FILE_NOT_FOUND);
    }
    Ok(Search { found, next: 0 })
}

/// `WIN32_FIND_DATAW` (592 bytes): attributes, times, size, then the name.
unsafe fn write_find_w(out: *mut u8, name: &str, i: &Info) {
    // SAFETY: the caller's structure.
    unsafe {
        std::ptr::write_bytes(out, 0, 592);
        write_attribute_data(out, i);
        let units: Vec<u16> = name.encode_utf16().take(259).collect();
        std::ptr::copy_nonoverlapping(units.as_ptr().cast::<u8>(), out.add(44), units.len() * 2);
    }
}

/// `WIN32_FIND_DATAA` (320 bytes).
unsafe fn write_find_a(out: *mut u8, name: &str, i: &Info) {
    // SAFETY: as above.
    unsafe {
        std::ptr::write_bytes(out, 0, 320);
        write_attribute_data(out, i);
        let bytes = &name.as_bytes()[..name.len().min(259)];
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out.add(44), bytes.len());
    }
}

/// Starts a search, writing its first match with `write`.
fn find_first(pattern: Option<String>, out: *mut u8, write: unsafe fn(*mut u8, &str, &Info)) -> usize {
    match find(pattern) {
        Ok(mut search) => {
            let (name, i) = &search.found[0];
            // SAFETY: the caller's structure.
            unsafe { write(out, name, i) };
            search.next = 1;
            super::set_error(error::SUCCESS);
            new_handle(Arc::new(Object::Search(Mutex::new(search))))
        }
        Err(e) => fail(e, INVALID_HANDLE_VALUE),
    }
}

fn find_next(handle: usize, out: *mut u8, write: unsafe fn(*mut u8, &str, &Info)) -> i32 {
    let Some(o) = object(handle) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    let Object::Search(search) = &*o else {
        return fail(error::INVALID_HANDLE, 0);
    };
    let mut search = search.lock().unwrap_or_else(|e| e.into_inner());
    let Some((name, i)) = search.found.get(search.next).cloned() else {
        return fail(error::NO_MORE_FILES, 0);
    };
    search.next += 1;
    // SAFETY: the caller's structure.
    unsafe { write(out, &name, &i) };
    1
}

unsafe extern "win64" fn FindFirstFileW(pattern: *const u16, out: *mut u8) -> usize {
    // SAFETY: the title's string.
    find_first(unsafe { text_w(pattern) }, out, write_find_w)
}

unsafe extern "win64" fn FindFirstFileA(pattern: *const c_char, out: *mut u8) -> usize {
    // SAFETY: as above.
    find_first(unsafe { text_a(pattern) }, out, write_find_a)
}

unsafe extern "win64" fn FindFirstFileExW(
    pattern: *const u16,
    _level: u32,
    out: *mut u8,
    _op: u32,
    _filter: usize,
    _flags: u32,
) -> usize {
    // SAFETY: as above.
    find_first(unsafe { text_w(pattern) }, out, write_find_w)
}

unsafe extern "win64" fn FindFirstFileExA(
    pattern: *const c_char,
    _level: u32,
    out: *mut u8,
    _op: u32,
    _filter: usize,
    _flags: u32,
) -> usize {
    // SAFETY: as above.
    find_first(unsafe { text_a(pattern) }, out, write_find_a)
}

unsafe extern "win64" fn FindNextFileW(handle: usize, out: *mut u8) -> i32 {
    find_next(handle, out, write_find_w)
}

unsafe extern "win64" fn FindNextFileA(handle: usize, out: *mut u8) -> i32 {
    find_next(handle, out, write_find_a)
}

unsafe extern "win64" fn FindClose(handle: usize) -> i32 {
    match object(handle).as_deref() {
        Some(Object::Search(_)) => i32::from(super::close_handle(handle)),
        _ => fail(error::INVALID_HANDLE, 0),
    }
}

// --- the console ---------------------------------------------------------------------------

fn console_fd(handle: usize) -> Option<i32> {
    let o = file(handle)?;
    let fd = fd_of(&o);
    // SAFETY: an open descriptor.
    if unsafe { libc::isatty(fd) } == 1 { Some(fd) } else { fail(error::INVALID_HANDLE, None) }
}

/// `GetConsoleMode` fails for a handle that is no console, which is how
/// the C runtime tells a console from a file or pipe.
unsafe extern "win64" fn GetConsoleMode(handle: usize, mode: *mut u32) -> i32 {
    let Some(fd) = console_fd(handle) else {
        return 0;
    };
    // ENABLE_PROCESSED_INPUT | LINE | ECHO for input; PROCESSED_OUTPUT |
    // WRAP_AT_EOL | VIRTUAL_TERMINAL_PROCESSING for output: 7 either way.
    let _ = fd;
    // SAFETY: the caller's out parameter.
    unsafe { *mode = 0x7 };
    1
}

unsafe extern "win64" fn SetConsoleMode(handle: usize, _mode: u32) -> i32 {
    i32::from(console_fd(handle).is_some())
}

fn write_console(handle: usize, bytes: &[u8]) -> bool {
    let Some(o) = file(handle) else { return false };
    crate::crt::flush_all();
    let fd = fd_of(&o);
    let mut done = 0;
    while done < bytes.len() {
        // SAFETY: the rest of our buffer.
        match transfer(|| unsafe { libc::write(fd, bytes[done..].as_ptr().cast(), bytes.len() - done) }) {
            Ok(n) => done += n,
            Err(_) => return false,
        }
    }
    true
}

unsafe extern "win64" fn WriteConsoleW(
    handle: usize,
    text: *const u16,
    count: u32,
    written: *mut u32,
    _reserved: usize,
) -> i32 {
    // SAFETY: the caller's `count` units.
    let units = unsafe { std::slice::from_raw_parts(text, count as usize) };
    if !write_console(handle, &crate::crt::utf16_to_utf8(units)) {
        return 0;
    }
    if !written.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *written = count };
    }
    1
}

unsafe extern "win64" fn WriteConsoleA(
    handle: usize,
    text: *const u8,
    count: u32,
    written: *mut u32,
    _reserved: usize,
) -> i32 {
    // SAFETY: the caller's `count` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(text, count as usize) };
    if !write_console(handle, bytes) {
        return 0;
    }
    if !written.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *written = count };
    }
    1
}

unsafe extern "win64" fn ReadConsoleW(
    handle: usize,
    buf: *mut u16,
    count: u32,
    read: *mut u32,
    _control: usize,
) -> i32 {
    let Some(o) = file(handle) else { return 0 };
    // Enough bytes for `count` units of UTF-8 text.
    let mut bytes = vec![0u8; count as usize];
    // SAFETY: our buffer.
    let Ok(n) = transfer(|| unsafe { libc::read(fd_of(&o), bytes.as_mut_ptr().cast(), bytes.len()) }) else {
        return 0;
    };
    let units: Vec<u16> = String::from_utf8_lossy(&bytes[..n]).encode_utf16().take(count as usize).collect();
    // SAFETY: the caller's buffer of `count` units.
    unsafe {
        std::ptr::copy_nonoverlapping(units.as_ptr(), buf, units.len());
        if !read.is_null() {
            *read = units.len() as u32;
        }
    }
    1
}

unsafe extern "win64" fn ReadConsoleA(handle: usize, buf: *mut u8, count: u32, read: *mut u32, _control: usize) -> i32 {
    // SAFETY: as ReadFile.
    unsafe { ReadFile(handle, buf, count, read, std::ptr::null_mut()) }
}

unsafe extern "win64" fn GetConsoleCP() -> u32 {
    65001
}

unsafe extern "win64" fn SetConsoleCP(_cp: u32) -> i32 {
    1
}

unsafe extern "win64" fn SetConsoleCtrlHandler(_handler: usize, _add: i32) -> i32 {
    1
}

unsafe extern "win64" fn GetConsoleWindow() -> usize {
    0
}

unsafe extern "win64" fn AllocConsole() -> i32 {
    // The process has its terminal (or none): ERROR_ACCESS_DENIED, as for
    // a process that has a console already.
    fail(error::ACCESS_DENIED, 0)
}

unsafe extern "win64" fn FreeConsole() -> i32 {
    1
}

unsafe extern "win64" fn AttachConsole(_process: u32) -> i32 {
    fail(error::ACCESS_DENIED, 0)
}

unsafe extern "win64" fn SetConsoleTitleW(_title: *const u16) -> i32 {
    1
}

unsafe extern "win64" fn SetConsoleTextAttribute(_handle: usize, _attributes: u16) -> i32 {
    1
}

/// `CONSOLE_SCREEN_BUFFER_INFO` (22 bytes): a terminal's size, 80x25 when
/// it does not say.
unsafe extern "win64" fn GetConsoleScreenBufferInfo(handle: usize, out: *mut i16) -> i32 {
    let Some(fd) = console_fd(handle) else {
        return 0;
    };
    // SAFETY: a terminal descriptor, and a structure to fill.
    let (cols, rows) = unsafe {
        let mut w: libc::winsize = std::mem::zeroed();
        if libc::ioctl(fd, libc::TIOCGWINSZ, &mut w) == 0 && w.ws_col > 0 {
            (w.ws_col as i16, w.ws_row as i16)
        } else {
            (80, 25)
        }
    };
    // dwSize, dwCursorPosition, wAttributes, srWindow, dwMaximumWindowSize.
    let words = [cols, rows, 0, 0, 7, 0, 0, cols - 1, rows - 1, cols, rows];
    // SAFETY: the caller's 22 bytes.
    unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), out, words.len()) };
    1
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: GetStdHandle, SetStdHandle, CreateFileW, CreateFileA, CreateFile2, ReadFile, WriteFile, ReadFileEx,
        WriteFileEx, SetFileCompletionNotificationModes, GetOverlappedResult,
        GetOverlappedResultEx, CancelIo, CancelIoEx, SetFilePointer, SetFilePointerEx, GetFileSize, GetFileSizeEx,
        SetEndOfFile, FlushFileBuffers, GetFileType, GetFileAttributesW, GetFileAttributesA, GetFileAttributesExW,
        GetFileAttributesExA, SetFileAttributesW, SetFileAttributesA, GetFileInformationByHandle,
        GetFileInformationByHandleEx, GetFileTime, SetFileTime, GetFinalPathNameByHandleW, DeleteFileW, DeleteFileA,
        CreateDirectoryW, CreateDirectoryA, RemoveDirectoryW, RemoveDirectoryA, MoveFileW, MoveFileA, MoveFileExW,
        MoveFileExA, CopyFileW, CopyFileA, GetCurrentDirectoryW, GetCurrentDirectoryA, SetCurrentDirectoryW,
        SetCurrentDirectoryA, GetFullPathNameW, GetFullPathNameA, GetTempPathW, GetTempPathA, GetTempPath2W,
        GetTempFileNameW, GetLongPathNameW, GetShortPathNameW, GetDriveTypeW, GetDriveTypeA, GetLogicalDrives,
        GetDiskFreeSpaceExW, GetDiskFreeSpaceExA, GetVolumeInformationW, FindFirstFileW, FindFirstFileA,
        FindFirstFileExW, FindFirstFileExA, FindNextFileW, FindNextFileA, FindClose, GetConsoleMode, SetConsoleMode,
        WriteConsoleW, WriteConsoleA, ReadConsoleW, ReadConsoleA, GetConsoleCP, SetConsoleCP, SetConsoleCtrlHandler,
        GetConsoleWindow, AllocConsole, FreeConsole, AttachConsole, SetConsoleTitleW, SetConsoleTextAttribute,
        GetConsoleScreenBufferInfo);
    t.insert("GetConsoleOutputCP", GetConsoleCP as *const () as usize);
    t.insert("SetConsoleOutputCP", SetConsoleCP as *const () as usize);
}
