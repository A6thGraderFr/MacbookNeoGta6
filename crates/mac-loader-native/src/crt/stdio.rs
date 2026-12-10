//! Files: `FILE` streams, the low-level `_open`/`_read` layer, `stat`,
//! directories and `_findfirst`.
//!
//! A title's `FILE*` is a [`File`] of ours holding the host's stream. Text
//! mode (Windows' default unless the mode says `b`) turns `\r\n` into `\n`
//! when reading; writes are left as they are. File descriptors are the
//! host's. Paths go through the path mapper ([`set_path_mapper`]), which
//! Mac-Loader sets to put the title's drives (`G:\`, `T:\`, ...) where they live
//! on the Mac; by default it only turns `\` into `/`.

use std::ffi::{CString, c_char, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

use super::errno::{EBADF, EINVAL, ENOENT, ERANGE};
use super::string::{heap_copy, narrow, units, wide};
use super::{Table, exports, invalid_parameter, set_errno, set_errno_from_host};

// --- paths ------------------------------------------------------------------

/// Turns a title's path into the host's.
pub type PathMapper = fn(&str) -> PathBuf;

fn default_mapper(path: &str) -> PathBuf {
    PathBuf::from(path.replace('\\', "/"))
}

static MAPPER: RwLock<PathMapper> = RwLock::new(default_mapper);

/// Sets how the title's paths become the host's (for every file function
/// here). By default `\` becomes `/` and nothing else changes.
pub fn set_path_mapper(mapper: PathMapper) {
    *MAPPER.write().unwrap_or_else(|e| e.into_inner()) = mapper;
}

pub(crate) fn host_path(path: &str) -> PathBuf {
    let mapper = *MAPPER.read().unwrap_or_else(|e| e.into_inner());
    mapper(path)
}

fn c_path(path: &str) -> Option<CString> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(host_path(path).as_os_str().as_bytes()).ok()
}

/// A title's narrow path as a host C path; `None` (and `EINVAL`) if null.
unsafe fn narrow_path(path: *const c_char) -> Option<CString> {
    if path.is_null() {
        invalid_parameter("path");
        set_errno(EINVAL);
        return None;
    }
    // SAFETY: the title's string.
    c_path(&unsafe { narrow(path) })
}

unsafe fn wide_path(path: *const u16) -> Option<CString> {
    if path.is_null() {
        invalid_parameter("path");
        set_errno(EINVAL);
        return None;
    }
    // SAFETY: the title's string.
    c_path(&unsafe { wide(path) })
}

// --- streams ----------------------------------------------------------------

const MAGIC: u64 = 0x454c_4946_7072_616c; // "Mac-LoaderFILE"

/// A title's `FILE`.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct File {
    magic: u64,
    stream: *mut libc::FILE,
    text: bool,
}

unsafe extern "C" {
    fn flockfile(f: *mut libc::FILE);
    fn funlockfile(f: *mut libc::FILE);
}

/// The host stream behind a title's `FILE*`; `None` (and `EINVAL`) if it
/// is not one of ours.
unsafe fn stream_of<'a>(file: *mut c_void) -> Option<&'a mut File> {
    // SAFETY: a pointer the title got from us, checked by its mark.
    let f = unsafe { file.cast::<File>().as_mut() };
    match f {
        Some(f) if f.magic == MAGIC && !f.stream.is_null() => Some(f),
        _ => {
            invalid_parameter("FILE");
            set_errno(EINVAL);
            None
        }
    }
}

fn new_file(stream: *mut libc::FILE, text: bool) -> *mut c_void {
    Box::into_raw(Box::new(File { magic: MAGIC, stream, text })).cast()
}

/// `stdin`, `stdout`, `stderr`.
fn std_streams() -> &'static [usize; 3] {
    static STREAMS: OnceLock<[usize; 3]> = OnceLock::new();
    STREAMS.get_or_init(|| {
        let open = |fd: i32, mode: &std::ffi::CStr, buffering: i32| {
            // SAFETY: the process's own descriptors; the stream lives forever.
            let s = unsafe { libc::fdopen(fd, mode.as_ptr()) };
            if !s.is_null() && buffering >= 0 {
                // SAFETY: a fresh stream.
                unsafe { libc::setvbuf(s, std::ptr::null_mut(), buffering, 0) };
            }
            new_file(s, true) as usize
        };
        [open(0, c"r", -1), open(1, c"w", libc::_IOLBF), open(2, c"w", libc::_IONBF)]
    })
}

/// Writes to a title's stream (for `printf`).
pub(crate) unsafe fn write_stream(file: *mut c_void, bytes: &[u8]) -> bool {
    // SAFETY: the title's stream.
    match unsafe { stream_of(file) } {
        Some(f) => unsafe { libc::fwrite(bytes.as_ptr().cast(), 1, bytes.len(), f.stream) == bytes.len() },
        None => false,
    }
}

/// Writes to the title's `stderr`.
pub(crate) fn write_stderr(bytes: &[u8]) {
    // SAFETY: our own stream.
    unsafe { write_stream(std_streams()[2] as *mut c_void, bytes) };
}

/// Flushes every stream (at exit).
pub(crate) fn flush_all() {
    // SAFETY: flushes the host's streams.
    unsafe { libc::fflush(std::ptr::null_mut()) };
}

unsafe extern "win64" fn __acrt_iob_func(index: u32) -> *mut c_void {
    std_streams().get(index as usize).map_or(std::ptr::null_mut(), |&f| f as *mut c_void)
}

/// A Windows `fopen` mode as a host one, whether it is text, and whether
/// the file goes when closed (`D`).
fn parse_mode(mode: &str) -> Option<(CString, bool, bool)> {
    let mode = mode.split(',').next().unwrap_or("").trim_start();
    let mut chars = mode.chars();
    let base = chars.next().filter(|c| matches!(c, 'r' | 'w' | 'a'))?;
    let (mut plus, mut binary, mut exclusive, mut temporary) = (false, false, false, false);
    for c in chars {
        match c {
            '+' => plus = true,
            'b' => binary = true,
            't' => binary = false,
            'x' => exclusive = true,
            'D' => temporary = true,
            'c' | 'n' | 'N' | 'S' | 'R' | 'T' | ' ' => {}
            _ => return None,
        }
    }
    let mut host = String::from(base);
    if plus {
        host.push('+');
    }
    if exclusive {
        host.push('x');
    }
    Some((CString::new(host).ok()?, !binary, temporary))
}

fn open_stream(path: Option<CString>, mode: &str) -> *mut c_void {
    let Some(path) = path else { return std::ptr::null_mut() };
    let Some((host_mode, text, temporary)) = parse_mode(mode) else {
        invalid_parameter("fopen");
        set_errno(EINVAL);
        return std::ptr::null_mut();
    };
    // SAFETY: C strings of ours.
    let s = unsafe { libc::fopen(path.as_ptr(), host_mode.as_ptr()) };
    if s.is_null() {
        set_errno_from_host();
        return std::ptr::null_mut();
    }
    if temporary {
        // SAFETY: as above; the open stream keeps the file until closed.
        unsafe { libc::unlink(path.as_ptr()) };
    }
    new_file(s, text)
}

unsafe extern "win64" fn fopen(path: *const c_char, mode: *const c_char) -> *mut c_void {
    if mode.is_null() {
        invalid_parameter("fopen");
        set_errno(EINVAL);
        return std::ptr::null_mut();
    }
    // SAFETY: the title's strings.
    unsafe { open_stream(narrow_path(path), &narrow(mode)) }
}

unsafe extern "win64" fn _wfopen(path: *const u16, mode: *const u16) -> *mut c_void {
    if mode.is_null() {
        invalid_parameter("_wfopen");
        set_errno(EINVAL);
        return std::ptr::null_mut();
    }
    // SAFETY: the title's strings.
    unsafe { open_stream(wide_path(path), &wide(mode)) }
}

unsafe extern "win64" fn fopen_s(out: *mut *mut c_void, path: *const c_char, mode: *const c_char) -> i32 {
    if out.is_null() {
        invalid_parameter("fopen_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's out parameter and strings.
    unsafe {
        *out = fopen(path, mode);
        if (*out).is_null() { super::get_errno() } else { 0 }
    }
}

unsafe extern "win64" fn _wfopen_s(out: *mut *mut c_void, path: *const u16, mode: *const u16) -> i32 {
    if out.is_null() {
        invalid_parameter("_wfopen_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's out parameter and strings.
    unsafe {
        *out = _wfopen(path, mode);
        if (*out).is_null() { super::get_errno() } else { 0 }
    }
}

unsafe extern "win64" fn _fsopen(path: *const c_char, mode: *const c_char, _share: i32) -> *mut c_void {
    // SAFETY: as `fopen` (sharing modes have no host meaning).
    unsafe { fopen(path, mode) }
}

unsafe extern "win64" fn _wfsopen(path: *const u16, mode: *const u16, _share: i32) -> *mut c_void {
    // SAFETY: as `_wfopen`.
    unsafe { _wfopen(path, mode) }
}

unsafe fn reopen(path: Option<CString>, mode: &str, file: *mut c_void) -> *mut c_void {
    // SAFETY: the title's stream.
    let Some(f) = (unsafe { stream_of(file) }) else { return std::ptr::null_mut() };
    let Some(path) = path else { return std::ptr::null_mut() };
    let Some((host_mode, text, _)) = parse_mode(mode) else {
        invalid_parameter("freopen");
        set_errno(EINVAL);
        return std::ptr::null_mut();
    };
    // SAFETY: the title's stream and C strings of ours.
    let s = unsafe { libc::freopen(path.as_ptr(), host_mode.as_ptr(), f.stream) };
    if s.is_null() {
        f.stream = std::ptr::null_mut();
        set_errno_from_host();
        return std::ptr::null_mut();
    }
    f.stream = s;
    f.text = text;
    file
}

unsafe extern "win64" fn freopen(path: *const c_char, mode: *const c_char, file: *mut c_void) -> *mut c_void {
    // SAFETY: the title's strings and stream.
    unsafe { reopen(narrow_path(path), &narrow(mode), file) }
}

unsafe extern "win64" fn _wfreopen(path: *const u16, mode: *const u16, file: *mut c_void) -> *mut c_void {
    // SAFETY: the title's strings and stream.
    unsafe { reopen(wide_path(path), &wide(mode), file) }
}

unsafe extern "win64" fn freopen_s(out: *mut *mut c_void, path: *const c_char, mode: *const c_char, file: *mut c_void) -> i32 {
    // SAFETY: the title's out parameter, strings and stream.
    unsafe {
        let r = freopen(path, mode, file);
        if !out.is_null() {
            *out = r;
        }
        if r.is_null() { super::get_errno() } else { 0 }
    }
}

unsafe extern "win64" fn _wfreopen_s(out: *mut *mut c_void, path: *const u16, mode: *const u16, file: *mut c_void) -> i32 {
    // SAFETY: the title's out parameter, strings and stream.
    unsafe {
        let r = _wfreopen(path, mode, file);
        if !out.is_null() {
            *out = r;
        }
        if r.is_null() { super::get_errno() } else { 0 }
    }
}

unsafe extern "win64" fn _fdopen(fd: i32, mode: *const c_char) -> *mut c_void {
    // SAFETY: the title's string.
    let Some((host_mode, text, _)) = parse_mode(&unsafe { narrow(mode) }) else {
        invalid_parameter("_fdopen");
        set_errno(EINVAL);
        return std::ptr::null_mut();
    };
    // SAFETY: the title's descriptor.
    let s = unsafe { libc::fdopen(fd, host_mode.as_ptr()) };
    if s.is_null() {
        set_errno_from_host();
        return std::ptr::null_mut();
    }
    new_file(s, text)
}

unsafe extern "win64" fn _wfdopen(fd: i32, mode: *const u16) -> *mut c_void {
    // SAFETY: the title's string.
    let mode = CString::new(unsafe { wide(mode) }).unwrap_or_default();
    // SAFETY: as `_fdopen`.
    unsafe { _fdopen(fd, mode.as_ptr()) }
}

unsafe extern "win64" fn fclose(file: *mut c_void) -> i32 {
    // SAFETY: the title's stream.
    let Some(f) = (unsafe { stream_of(file) }) else { return -1 };
    // SAFETY: the host stream, closed once.
    let r = unsafe { libc::fclose(f.stream) };
    f.stream = std::ptr::null_mut();
    if !std_streams().contains(&(file as usize)) {
        // SAFETY: made by `new_file`; the title gives it up here.
        drop(unsafe { Box::from_raw(file.cast::<File>()) });
    }
    if r != 0 {
        set_errno_from_host();
        return -1;
    }
    0
}

unsafe extern "win64" fn _fcloseall() -> i32 {
    0
}

/// Reads one byte, turning `\r\n` into `\n` in text mode.
unsafe fn get_byte(f: &mut File) -> i32 {
    // SAFETY: the title's stream.
    unsafe {
        let c = libc::fgetc(f.stream);
        if f.text && c == i32::from(b'\r') {
            let next = libc::fgetc(f.stream);
            if next == i32::from(b'\n') {
                return next;
            }
            if next != libc::EOF {
                libc::ungetc(next, f.stream);
            }
        }
        c
    }
}

unsafe extern "win64" fn fread(buf: *mut c_void, size: usize, count: usize, file: *mut c_void) -> usize {
    // SAFETY: the title's stream.
    let Some(f) = (unsafe { stream_of(file) }) else { return 0 };
    if size == 0 || count == 0 {
        return 0;
    }
    if !f.text {
        // SAFETY: the title's buffer of `size * count` bytes.
        return unsafe { libc::fread(buf, size, count, f.stream) };
    }
    let Some(total) = size.checked_mul(count) else {
        set_errno(EINVAL);
        return 0;
    };
    let out = buf.cast::<u8>();
    let mut n = 0;
    while n < total {
        // SAFETY: the title's stream.
        let c = unsafe { get_byte(f) };
        if c == libc::EOF {
            break;
        }
        // SAFETY: inside the title's buffer.
        unsafe { *out.add(n) = c as u8 };
        n += 1;
    }
    n / size
}

unsafe extern "win64" fn fwrite(buf: *const c_void, size: usize, count: usize, file: *mut c_void) -> usize {
    // SAFETY: the title's stream and buffer.
    match unsafe { stream_of(file) } {
        Some(f) => unsafe { libc::fwrite(buf, size, count, f.stream) },
        None => 0,
    }
}

unsafe extern "win64" fn fgetc(file: *mut c_void) -> i32 {
    // SAFETY: the title's stream.
    match unsafe { stream_of(file) } {
        Some(f) => unsafe { get_byte(f) },
        None => libc::EOF,
    }
}

unsafe extern "win64" fn fputc(c: i32, file: *mut c_void) -> i32 {
    // SAFETY: the title's stream.
    match unsafe { stream_of(file) } {
        Some(f) => unsafe { libc::fputc(c, f.stream) },
        None => libc::EOF,
    }
}

unsafe extern "win64" fn ungetc(c: i32, file: *mut c_void) -> i32 {
    // SAFETY: the title's stream.
    match unsafe { stream_of(file) } {
        Some(f) => unsafe { libc::ungetc(c, f.stream) },
        None => libc::EOF,
    }
}

unsafe extern "win64" fn fgets(buf: *mut c_char, n: i32, file: *mut c_void) -> *mut c_char {
    // SAFETY: the title's stream.
    let Some(f) = (unsafe { stream_of(file) }) else { return std::ptr::null_mut() };
    if buf.is_null() || n <= 0 {
        invalid_parameter("fgets");
        set_errno(EINVAL);
        return std::ptr::null_mut();
    }
    let mut i = 0;
    while i + 1 < n as usize {
        // SAFETY: the title's stream.
        let c = unsafe { get_byte(f) };
        if c == libc::EOF {
            break;
        }
        // SAFETY: inside the title's buffer of `n` bytes.
        unsafe { *buf.add(i) = c as c_char };
        i += 1;
        if c == i32::from(b'\n') {
            break;
        }
    }
    if i == 0 && n > 1 {
        return std::ptr::null_mut();
    }
    // SAFETY: as above.
    unsafe { *buf.add(i) = 0 };
    buf
}

unsafe extern "win64" fn fputs(s: *const c_char, file: *mut c_void) -> i32 {
    // SAFETY: the title's string and stream.
    unsafe {
        let bytes = units(s.cast::<u8>());
        if write_stream(file, bytes) { 0 } else { libc::EOF }
    }
}

/// Reads one UTF-8 character as UTF-16 (for the wide stream functions);
/// characters past the BMP give their high surrogate and keep the low one.
unsafe fn get_wide(f: &mut File) -> u32 {
    const WEOF: u32 = 0xffff;
    // SAFETY: the title's stream.
    unsafe {
        let c0 = get_byte(f);
        if c0 == libc::EOF {
            return WEOF;
        }
        let mut bytes = vec![c0 as u8];
        let need = match c0 as u8 {
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf7 => 4,
            _ => 1,
        };
        while bytes.len() < need {
            let c = libc::fgetc(f.stream);
            if c == libc::EOF {
                break;
            }
            bytes.push(c as u8);
        }
        match super::string::decode_utf8(&bytes) {
            Some((c, _)) if c < 0x10000 => c,
            Some((c, _)) => {
                // Hand back the high surrogate now; the low one is lost (rare).
                0xd800 + ((c - 0x10000) >> 10)
            }
            None => u32::from(bytes[0]),
        }
    }
}

unsafe extern "win64" fn fgetwc(file: *mut c_void) -> u16 {
    // SAFETY: the title's stream.
    match unsafe { stream_of(file) } {
        Some(f) => unsafe { get_wide(f) as u16 },
        None => 0xffff,
    }
}

unsafe extern "win64" fn fputwc(c: u16, file: *mut c_void) -> u16 {
    let mut out = Vec::new();
    super::string::encode_utf8(u32::from(c), &mut out);
    // SAFETY: the title's stream.
    if unsafe { write_stream(file, &out) } { c } else { 0xffff }
}

unsafe extern "win64" fn ungetwc(c: u16, file: *mut c_void) -> u16 {
    let mut out = Vec::new();
    super::string::encode_utf8(u32::from(c), &mut out);
    // SAFETY: the title's stream.
    let Some(f) = (unsafe { stream_of(file) }) else { return 0xffff };
    for &b in out.iter().rev() {
        // SAFETY: as above.
        if unsafe { libc::ungetc(i32::from(b), f.stream) } == libc::EOF {
            return 0xffff;
        }
    }
    c
}

unsafe extern "win64" fn fgetws(buf: *mut u16, n: i32, file: *mut c_void) -> *mut u16 {
    // SAFETY: the title's stream.
    let Some(f) = (unsafe { stream_of(file) }) else { return std::ptr::null_mut() };
    if buf.is_null() || n <= 0 {
        invalid_parameter("fgetws");
        set_errno(EINVAL);
        return std::ptr::null_mut();
    }
    let mut i = 0;
    while i + 1 < n as usize {
        // SAFETY: the title's stream.
        let c = unsafe { get_wide(f) };
        if c == 0xffff {
            break;
        }
        // SAFETY: inside the title's buffer of `n` units.
        unsafe { *buf.add(i) = c as u16 };
        i += 1;
        if c == u32::from(b'\n') {
            break;
        }
    }
    if i == 0 && n > 1 {
        return std::ptr::null_mut();
    }
    // SAFETY: as above.
    unsafe { *buf.add(i) = 0 };
    buf
}

unsafe extern "win64" fn fputws(s: *const u16, file: *mut c_void) -> i32 {
    // SAFETY: the title's string and stream.
    unsafe {
        let bytes = super::string::utf16_to_utf8(units(s));
        if write_stream(file, &bytes) { 0 } else { libc::EOF }
    }
}

unsafe extern "win64" fn puts(s: *const c_char) -> i32 {
    let out = std_streams()[1] as *mut c_void;
    // SAFETY: the title's string; our stream.
    unsafe {
        let mut bytes = units(s.cast::<u8>()).to_vec();
        bytes.push(b'\n');
        if write_stream(out, &bytes) { 0 } else { libc::EOF }
    }
}

unsafe extern "win64" fn _putws(s: *const u16) -> i32 {
    let out = std_streams()[1] as *mut c_void;
    // SAFETY: the title's string; our stream.
    unsafe {
        let mut bytes = super::string::utf16_to_utf8(units(s));
        bytes.push(b'\n');
        if write_stream(out, &bytes) { 0 } else { libc::EOF }
    }
}

unsafe extern "win64" fn putchar(c: i32) -> i32 {
    // SAFETY: our stream.
    unsafe { fputc(c, std_streams()[1] as *mut c_void) }
}

unsafe extern "win64" fn putwchar(c: u16) -> u16 {
    // SAFETY: our stream.
    unsafe { fputwc(c, std_streams()[1] as *mut c_void) }
}

unsafe extern "win64" fn getchar() -> i32 {
    // SAFETY: our stream.
    unsafe { fgetc(std_streams()[0] as *mut c_void) }
}

unsafe extern "win64" fn getwchar() -> u16 {
    // SAFETY: our stream.
    unsafe { fgetwc(std_streams()[0] as *mut c_void) }
}

const SEEK: [i32; 3] = [libc::SEEK_SET, libc::SEEK_CUR, libc::SEEK_END];

unsafe extern "win64" fn _fseeki64(file: *mut c_void, offset: i64, origin: i32) -> i32 {
    // SAFETY: the title's stream.
    let Some(f) = (unsafe { stream_of(file) }) else { return -1 };
    let Some(&whence) = SEEK.get(origin as usize) else {
        invalid_parameter("fseek");
        set_errno(EINVAL);
        return -1;
    };
    // SAFETY: as above.
    if unsafe { libc::fseeko(f.stream, offset, whence) } != 0 {
        set_errno_from_host();
        return -1;
    }
    0
}

unsafe extern "win64" fn fseek(file: *mut c_void, offset: i32, origin: i32) -> i32 {
    // SAFETY: as `_fseeki64` (`long` is 32 bits).
    unsafe { _fseeki64(file, i64::from(offset), origin) }
}

unsafe extern "win64" fn _ftelli64(file: *mut c_void) -> i64 {
    // SAFETY: the title's stream.
    let Some(f) = (unsafe { stream_of(file) }) else { return -1 };
    // SAFETY: as above.
    let r = unsafe { libc::ftello(f.stream) };
    if r < 0 {
        set_errno_from_host();
    }
    r
}

unsafe extern "win64" fn ftell(file: *mut c_void) -> i32 {
    // SAFETY: as `_ftelli64`.
    let r = unsafe { _ftelli64(file) };
    if r > i64::from(i32::MAX) {
        set_errno(EINVAL);
        return -1;
    }
    r as i32
}

unsafe extern "win64" fn rewind(file: *mut c_void) {
    // SAFETY: the title's stream.
    if let Some(f) = unsafe { stream_of(file) } {
        // SAFETY: as above.
        unsafe { libc::rewind(f.stream) };
    }
}

unsafe extern "win64" fn fgetpos(file: *mut c_void, pos: *mut i64) -> i32 {
    // SAFETY: the title's stream and out parameter (`fpos_t` is 64 bits).
    unsafe {
        let r = _ftelli64(file);
        if r < 0 || pos.is_null() {
            return -1;
        }
        *pos = r;
    }
    0
}

unsafe extern "win64" fn fsetpos(file: *mut c_void, pos: *const i64) -> i32 {
    if pos.is_null() {
        invalid_parameter("fsetpos");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's stream and position.
    unsafe { _fseeki64(file, *pos, 0) }
}

unsafe extern "win64" fn feof(file: *mut c_void) -> i32 {
    // SAFETY: the title's stream.
    match unsafe { stream_of(file) } {
        Some(f) => i32::from(unsafe { libc::feof(f.stream) } != 0) * 0x10,
        None => 0,
    }
}

unsafe extern "win64" fn ferror(file: *mut c_void) -> i32 {
    // SAFETY: the title's stream.
    match unsafe { stream_of(file) } {
        Some(f) => i32::from(unsafe { libc::ferror(f.stream) } != 0) * 0x20,
        None => 0,
    }
}

unsafe extern "win64" fn clearerr(file: *mut c_void) {
    // SAFETY: the title's stream.
    if let Some(f) = unsafe { stream_of(file) } {
        // SAFETY: as above.
        unsafe { libc::clearerr(f.stream) };
    }
}

unsafe extern "win64" fn clearerr_s(file: *mut c_void) -> i32 {
    // SAFETY: as `clearerr`.
    unsafe { clearerr(file) };
    0
}

unsafe extern "win64" fn fflush(file: *mut c_void) -> i32 {
    if file.is_null() {
        flush_all();
        return 0;
    }
    // SAFETY: the title's stream.
    match unsafe { stream_of(file) } {
        Some(f) => unsafe { libc::fflush(f.stream) },
        None => libc::EOF,
    }
}

unsafe extern "win64" fn _flushall() -> i32 {
    flush_all();
    0
}

unsafe extern "win64" fn setvbuf(file: *mut c_void, buf: *mut c_char, mode: i32, size: usize) -> i32 {
    // SAFETY: the title's stream.
    let Some(f) = (unsafe { stream_of(file) }) else { return -1 };
    let mode = match mode {
        0x0000 | 0x0040 => libc::_IOFBF, // _IOFBF; Windows' _IOLBF buffers fully too
        0x0004 => libc::_IONBF,
        _ => {
            invalid_parameter("setvbuf");
            set_errno(EINVAL);
            return -1;
        }
    };
    // SAFETY: the title's stream and buffer.
    unsafe { libc::setvbuf(f.stream, buf, mode, size) }
}

unsafe extern "win64" fn setbuf(file: *mut c_void, buf: *mut c_char) {
    // SAFETY: as `setvbuf` (BUFSIZ is 512 on Windows).
    unsafe { setvbuf(file, buf, if buf.is_null() { 4 } else { 0 }, 512) };
}

unsafe extern "win64" fn _fileno(file: *mut c_void) -> i32 {
    // SAFETY: the title's stream.
    match unsafe { stream_of(file) } {
        Some(f) => unsafe { libc::fileno(f.stream) },
        None => -1,
    }
}

unsafe extern "win64" fn _lock_file(file: *mut c_void) {
    // SAFETY: the title's stream.
    if let Some(f) = unsafe { stream_of(file) } {
        // SAFETY: as above.
        unsafe { flockfile(f.stream) };
    }
}

unsafe extern "win64" fn _unlock_file(file: *mut c_void) {
    // SAFETY: the title's stream.
    if let Some(f) = unsafe { stream_of(file) } {
        // SAFETY: as above.
        unsafe { funlockfile(f.stream) };
    }
}

unsafe extern "win64" fn tmpfile() -> *mut c_void {
    // SAFETY: a fresh host stream.
    let s = unsafe { libc::tmpfile() };
    if s.is_null() {
        set_errno_from_host();
        return std::ptr::null_mut();
    }
    new_file(s, false)
}

unsafe extern "win64" fn tmpfile_s(out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        invalid_parameter("tmpfile_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's out parameter.
    unsafe {
        *out = tmpfile();
        if (*out).is_null() { super::get_errno() } else { 0 }
    }
}

unsafe extern "win64" fn _getmaxstdio() -> i32 {
    8192
}

unsafe extern "win64" fn _setmaxstdio(n: i32) -> i32 {
    n
}

// --- descriptors --------------------------------------------------------------

/// `_O_*` flags.
mod oflag {
    pub const WRONLY: i32 = 0x1;
    pub const RDWR: i32 = 0x2;
    pub const APPEND: i32 = 0x8;
    pub const CREAT: i32 = 0x100;
    pub const TRUNC: i32 = 0x200;
    pub const EXCL: i32 = 0x400;
    pub const TEMPORARY: i32 = 0x40;
    pub const TEXT: i32 = 0x4000;
    pub const BINARY: i32 = 0x8000;
}

fn open_fd(path: Option<CString>, flags: i32, pmode: i32) -> i32 {
    let Some(path) = path else { return -1 };
    let mut host = match flags & 3 {
        oflag::WRONLY => libc::O_WRONLY,
        oflag::RDWR => libc::O_RDWR,
        _ => libc::O_RDONLY,
    } | libc::O_CLOEXEC;
    if flags & oflag::APPEND != 0 {
        host |= libc::O_APPEND;
    }
    if flags & oflag::CREAT != 0 {
        host |= libc::O_CREAT;
    }
    if flags & oflag::TRUNC != 0 {
        host |= libc::O_TRUNC;
    }
    if flags & oflag::EXCL != 0 {
        host |= libc::O_EXCL;
    }
    // _S_IWRITE (0x80) allows writing; without it the file is read-only.
    let mode: libc::mode_t = if pmode & 0x80 != 0 { 0o666 } else { 0o444 };
    // SAFETY: a C string of ours.
    let fd = unsafe { libc::open(path.as_ptr(), host, libc::c_uint::from(mode)) };
    if fd < 0 {
        set_errno_from_host();
        return -1;
    }
    if flags & oflag::TEMPORARY != 0 {
        // SAFETY: as above; the descriptor keeps the file until closed.
        unsafe { libc::unlink(path.as_ptr()) };
    }
    fd
}

unsafe extern "win64" fn _open(path: *const c_char, flags: i32, pmode: i32) -> i32 {
    // SAFETY: the title's string.
    open_fd(unsafe { narrow_path(path) }, flags, pmode)
}

unsafe extern "win64" fn _wopen(path: *const u16, flags: i32, pmode: i32) -> i32 {
    // SAFETY: the title's string.
    open_fd(unsafe { wide_path(path) }, flags, pmode)
}

unsafe extern "win64" fn _sopen(path: *const c_char, flags: i32, _share: i32, pmode: i32) -> i32 {
    // SAFETY: the title's string.
    open_fd(unsafe { narrow_path(path) }, flags, pmode)
}

unsafe extern "win64" fn _wsopen(path: *const u16, flags: i32, _share: i32, pmode: i32) -> i32 {
    // SAFETY: the title's string.
    open_fd(unsafe { wide_path(path) }, flags, pmode)
}

unsafe extern "win64" fn _sopen_s(fd: *mut i32, path: *const c_char, flags: i32, _share: i32, pmode: i32) -> i32 {
    if fd.is_null() {
        invalid_parameter("_sopen_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's out parameter and string.
    unsafe {
        *fd = open_fd(narrow_path(path), flags, pmode);
        if *fd < 0 { super::get_errno() } else { 0 }
    }
}

unsafe extern "win64" fn _wsopen_s(fd: *mut i32, path: *const u16, flags: i32, _share: i32, pmode: i32) -> i32 {
    if fd.is_null() {
        invalid_parameter("_wsopen_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's out parameter and string.
    unsafe {
        *fd = open_fd(wide_path(path), flags, pmode);
        if *fd < 0 { super::get_errno() } else { 0 }
    }
}

unsafe extern "win64" fn _close(fd: i32) -> i32 {
    // SAFETY: the title's descriptor.
    if unsafe { libc::close(fd) } != 0 {
        set_errno_from_host();
        return -1;
    }
    0
}

unsafe extern "win64" fn _read(fd: i32, buf: *mut c_void, count: u32) -> i32 {
    // SAFETY: the title's descriptor and buffer.
    let r = unsafe { libc::read(fd, buf, count.min(i32::MAX as u32) as usize) };
    if r < 0 {
        set_errno_from_host();
        return -1;
    }
    r as i32
}

unsafe extern "win64" fn _write(fd: i32, buf: *const c_void, count: u32) -> i32 {
    // SAFETY: the title's descriptor and buffer.
    let r = unsafe { libc::write(fd, buf, count.min(i32::MAX as u32) as usize) };
    if r < 0 {
        set_errno_from_host();
        return -1;
    }
    r as i32
}

unsafe extern "win64" fn _lseeki64(fd: i32, offset: i64, origin: i32) -> i64 {
    let Some(&whence) = SEEK.get(origin as usize) else {
        invalid_parameter("_lseek");
        set_errno(EINVAL);
        return -1;
    };
    // SAFETY: the title's descriptor.
    let r = unsafe { libc::lseek(fd, offset, whence) };
    if r < 0 {
        set_errno_from_host();
    }
    r
}

unsafe extern "win64" fn _lseek(fd: i32, offset: i32, origin: i32) -> i32 {
    // SAFETY: as `_lseeki64`.
    let r = unsafe { _lseeki64(fd, i64::from(offset), origin) };
    if r > i64::from(i32::MAX) {
        set_errno(EINVAL);
        return -1;
    }
    r as i32
}

unsafe extern "win64" fn _telli64(fd: i32) -> i64 {
    // SAFETY: as `_lseeki64`.
    unsafe { _lseeki64(fd, 0, 1) }
}

unsafe extern "win64" fn _tell(fd: i32) -> i32 {
    // SAFETY: as `_lseek`.
    unsafe { _lseek(fd, 0, 1) }
}

unsafe extern "win64" fn _filelengthi64(fd: i32) -> i64 {
    // SAFETY: a zeroed stat filled by the host.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: the title's descriptor.
    if unsafe { libc::fstat(fd, &mut st) } != 0 {
        set_errno_from_host();
        return -1;
    }
    st.st_size
}

unsafe extern "win64" fn _filelength(fd: i32) -> i32 {
    // SAFETY: as `_filelengthi64`.
    unsafe { _filelengthi64(fd) }.min(i64::from(i32::MAX)) as i32
}

unsafe extern "win64" fn _eof(fd: i32) -> i32 {
    // SAFETY: as above.
    unsafe {
        let here = _telli64(fd);
        let len = _filelengthi64(fd);
        if here < 0 || len < 0 { -1 } else { i32::from(here >= len) }
    }
}

unsafe extern "win64" fn _chsize_s(fd: i32, size: i64) -> i32 {
    // SAFETY: the title's descriptor.
    if unsafe { libc::ftruncate(fd, size) } != 0 {
        return set_errno_from_host();
    }
    0
}

unsafe extern "win64" fn _chsize(fd: i32, size: i32) -> i32 {
    // SAFETY: as `_chsize_s`.
    if unsafe { _chsize_s(fd, i64::from(size)) } != 0 { -1 } else { 0 }
}

unsafe extern "win64" fn _commit(fd: i32) -> i32 {
    // SAFETY: the title's descriptor.
    if unsafe { libc::fsync(fd) } != 0 {
        set_errno_from_host();
        return -1;
    }
    0
}

unsafe extern "win64" fn _dup(fd: i32) -> i32 {
    // SAFETY: the title's descriptor.
    let r = unsafe { libc::dup(fd) };
    if r < 0 {
        set_errno_from_host();
    }
    r
}

unsafe extern "win64" fn _dup2(fd: i32, to: i32) -> i32 {
    // SAFETY: the title's descriptors.
    if unsafe { libc::dup2(fd, to) } < 0 {
        set_errno_from_host();
        return -1;
    }
    0
}

unsafe extern "win64" fn _isatty(fd: i32) -> i32 {
    // SAFETY: the title's descriptor.
    i32::from(unsafe { libc::isatty(fd) } == 1) * 0x40
}

unsafe extern "win64" fn _setmode(fd: i32, mode: i32) -> i32 {
    if fd < 0 || mode & (oflag::TEXT | oflag::BINARY | 0x40000 | 0x20000 | 0x10000) == 0 {
        set_errno(if fd < 0 { EBADF } else { EINVAL });
        return -1;
    }
    oflag::BINARY // descriptors carry no text mode here
}

fn access_mode(mode: i32) -> i32 {
    match mode & 6 {
        2 => libc::W_OK,
        4 => libc::R_OK,
        6 => libc::R_OK | libc::W_OK,
        _ => libc::F_OK,
    }
}

fn access_path(path: Option<CString>, mode: i32) -> i32 {
    let Some(path) = path else { return -1 };
    // SAFETY: a C string of ours.
    if unsafe { libc::access(path.as_ptr(), access_mode(mode)) } != 0 {
        set_errno_from_host();
        return -1;
    }
    0
}

unsafe extern "win64" fn _access(path: *const c_char, mode: i32) -> i32 {
    // SAFETY: the title's string.
    access_path(unsafe { narrow_path(path) }, mode)
}

unsafe extern "win64" fn _waccess(path: *const u16, mode: i32) -> i32 {
    // SAFETY: the title's string.
    access_path(unsafe { wide_path(path) }, mode)
}

unsafe extern "win64" fn _access_s(path: *const c_char, mode: i32) -> i32 {
    // SAFETY: the title's string.
    if access_path(unsafe { narrow_path(path) }, mode) == 0 { 0 } else { super::get_errno() }
}

unsafe extern "win64" fn _waccess_s(path: *const u16, mode: i32) -> i32 {
    // SAFETY: the title's string.
    if access_path(unsafe { wide_path(path) }, mode) == 0 { 0 } else { super::get_errno() }
}

unsafe extern "win64" fn _umask(mode: i32) -> i32 {
    mode & 0x180
}

// --- stat ---------------------------------------------------------------------

/// `struct _stat64`.
#[repr(C)]
struct Stat64 {
    dev: u32,
    ino: u16,
    mode: u16,
    nlink: i16,
    uid: i16,
    gid: i16,
    rdev: u32,
    size: i64,
    atime: i64,
    mtime: i64,
    ctime: i64,
}

/// `struct _stat64i32`: a 32-bit size.
#[repr(C)]
struct Stat64i32 {
    dev: u32,
    ino: u16,
    mode: u16,
    nlink: i16,
    uid: i16,
    gid: i16,
    rdev: u32,
    size: i32,
    atime: i64,
    mtime: i64,
    ctime: i64,
}

const _: () = assert!(std::mem::size_of::<Stat64>() == 56 && std::mem::size_of::<Stat64i32>() == 48);

/// Windows' `st_mode` for a host one: type bits, and the owner's
/// permissions repeated for group and others.
fn windows_mode(st: &libc::stat) -> u16 {
    let kind = match st.st_mode & libc::S_IFMT {
        libc::S_IFDIR => 0x4000,
        libc::S_IFCHR => 0x2000,
        libc::S_IFIFO => 0x1000,
        _ => 0x8000,
    };
    let mut perm = 0x100; // _S_IREAD
    if st.st_mode & libc::S_IWUSR != 0 {
        perm |= 0x80;
    }
    if st.st_mode & libc::S_IXUSR != 0 || kind == 0x4000 {
        perm |= 0x40;
    }
    kind | perm | (perm >> 3) | (perm >> 6)
}

fn to_stat64(st: &libc::stat) -> Stat64 {
    Stat64 {
        dev: 2,
        ino: 0,
        mode: windows_mode(st),
        nlink: 1,
        uid: 0,
        gid: 0,
        rdev: 2,
        size: st.st_size,
        atime: st.st_atime,
        mtime: st.st_mtime,
        ctime: st.st_ctime,
    }
}

fn host_stat(path: Option<CString>) -> Option<libc::stat> {
    let path = path?;
    // SAFETY: a zeroed stat the host fills; a C string of ours.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::stat(path.as_ptr(), &mut st) } != 0 {
        set_errno_from_host();
        return None;
    }
    Some(st)
}

fn host_fstat(fd: i32) -> Option<libc::stat> {
    // SAFETY: as above.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut st) } != 0 {
        set_errno_from_host();
        return None;
    }
    Some(st)
}

unsafe fn put_stat64(st: Option<libc::stat>, out: *mut Stat64) -> i32 {
    match st {
        Some(st) if !out.is_null() => {
            // SAFETY: the title's struct.
            unsafe { out.write_unaligned(to_stat64(&st)) };
            0
        }
        Some(_) => {
            set_errno(EINVAL);
            -1
        }
        None => -1,
    }
}

unsafe fn put_stat64i32(st: Option<libc::stat>, out: *mut Stat64i32) -> i32 {
    match st {
        Some(st) if !out.is_null() => {
            let s = to_stat64(&st);
            let narrow = Stat64i32 {
                dev: s.dev,
                ino: s.ino,
                mode: s.mode,
                nlink: s.nlink,
                uid: s.uid,
                gid: s.gid,
                rdev: s.rdev,
                size: s.size.min(i64::from(i32::MAX)) as i32,
                atime: s.atime,
                mtime: s.mtime,
                ctime: s.ctime,
            };
            // SAFETY: the title's struct.
            unsafe { out.write_unaligned(narrow) };
            0
        }
        Some(_) => {
            set_errno(EINVAL);
            -1
        }
        None => -1,
    }
}

unsafe extern "win64" fn _stat64(path: *const c_char, out: *mut Stat64) -> i32 {
    // SAFETY: the title's string and struct.
    unsafe { put_stat64(host_stat(narrow_path(path)), out) }
}

unsafe extern "win64" fn _wstat64(path: *const u16, out: *mut Stat64) -> i32 {
    // SAFETY: the title's string and struct.
    unsafe { put_stat64(host_stat(wide_path(path)), out) }
}

unsafe extern "win64" fn _fstat64(fd: i32, out: *mut Stat64) -> i32 {
    // SAFETY: the title's struct.
    unsafe { put_stat64(host_fstat(fd), out) }
}

unsafe extern "win64" fn _stat64i32(path: *const c_char, out: *mut Stat64i32) -> i32 {
    // SAFETY: the title's string and struct.
    unsafe { put_stat64i32(host_stat(narrow_path(path)), out) }
}

unsafe extern "win64" fn _wstat64i32(path: *const u16, out: *mut Stat64i32) -> i32 {
    // SAFETY: the title's string and struct.
    unsafe { put_stat64i32(host_stat(wide_path(path)), out) }
}

unsafe extern "win64" fn _fstat64i32(fd: i32, out: *mut Stat64i32) -> i32 {
    // SAFETY: the title's struct.
    unsafe { put_stat64i32(host_fstat(fd), out) }
}

// --- the file system ------------------------------------------------------------

fn path_call(path: Option<CString>, f: impl FnOnce(*const c_char) -> i32) -> i32 {
    let Some(path) = path else { return -1 };
    if f(path.as_ptr()) != 0 {
        set_errno_from_host();
        return -1;
    }
    0
}

unsafe extern "win64" fn _mkdir(path: *const c_char) -> i32 {
    // SAFETY: the title's string; a C string of ours.
    path_call(unsafe { narrow_path(path) }, |p| unsafe { libc::mkdir(p, 0o777) })
}

unsafe extern "win64" fn _wmkdir(path: *const u16) -> i32 {
    // SAFETY: as above.
    path_call(unsafe { wide_path(path) }, |p| unsafe { libc::mkdir(p, 0o777) })
}

unsafe extern "win64" fn _rmdir(path: *const c_char) -> i32 {
    // SAFETY: as above.
    path_call(unsafe { narrow_path(path) }, |p| unsafe { libc::rmdir(p) })
}

unsafe extern "win64" fn _wrmdir(path: *const u16) -> i32 {
    // SAFETY: as above.
    path_call(unsafe { wide_path(path) }, |p| unsafe { libc::rmdir(p) })
}

unsafe extern "win64" fn remove(path: *const c_char) -> i32 {
    // SAFETY: as above (Windows' remove takes files only).
    path_call(unsafe { narrow_path(path) }, |p| unsafe { libc::unlink(p) })
}

unsafe extern "win64" fn _wremove(path: *const u16) -> i32 {
    // SAFETY: as above.
    path_call(unsafe { wide_path(path) }, |p| unsafe { libc::unlink(p) })
}

unsafe extern "win64" fn rename(from: *const c_char, to: *const c_char) -> i32 {
    // SAFETY: the title's strings.
    let (from, to) = unsafe { (narrow_path(from), narrow_path(to)) };
    let Some(to) = to else { return -1 };
    // SAFETY: C strings of ours.
    path_call(from, |p| unsafe { libc::rename(p, to.as_ptr()) })
}

unsafe extern "win64" fn _wrename(from: *const u16, to: *const u16) -> i32 {
    // SAFETY: the title's strings.
    let (from, to) = unsafe { (wide_path(from), wide_path(to)) };
    let Some(to) = to else { return -1 };
    // SAFETY: C strings of ours.
    path_call(from, |p| unsafe { libc::rename(p, to.as_ptr()) })
}

/// `_chmod`: `_S_IWRITE` (0x80) makes the file writable; without it,
/// read-only.
fn chmod_path(path: Option<CString>, mode: i32) -> i32 {
    let Some(st) = host_stat(path.clone()) else { return -1 };
    let mut m = st.st_mode & 0o7777;
    if mode & 0x80 != 0 {
        m |= libc::S_IWUSR;
    } else {
        m &= !(libc::S_IWUSR | libc::S_IWGRP | libc::S_IWOTH);
    }
    // SAFETY: a C string of ours.
    path_call(path, |p| unsafe { libc::chmod(p, m) })
}

unsafe extern "win64" fn _chmod(path: *const c_char, mode: i32) -> i32 {
    // SAFETY: the title's string.
    chmod_path(unsafe { narrow_path(path) }, mode)
}

unsafe extern "win64" fn _wchmod(path: *const u16, mode: i32) -> i32 {
    // SAFETY: the title's string.
    chmod_path(unsafe { wide_path(path) }, mode)
}

/// `struct __utimbuf64`.
#[repr(C)]
struct Utimbuf64 {
    actime: i64,
    modtime: i64,
}

fn utime_path(path: Option<CString>, times: *const Utimbuf64) -> i32 {
    let tv = if times.is_null() {
        None
    } else {
        // SAFETY: the title's struct.
        let t = unsafe { times.read_unaligned() };
        Some([
            libc::timeval { tv_sec: t.actime as libc::time_t, tv_usec: 0 },
            libc::timeval { tv_sec: t.modtime as libc::time_t, tv_usec: 0 },
        ])
    };
    let ptr = tv.as_ref().map_or(std::ptr::null(), |t| t.as_ptr());
    // SAFETY: a C string of ours and the times, if any.
    path_call(path, |p| unsafe { libc::utimes(p, ptr) })
}

unsafe extern "win64" fn _utime64(path: *const c_char, times: *const Utimbuf64) -> i32 {
    // SAFETY: the title's string.
    utime_path(unsafe { narrow_path(path) }, times)
}

unsafe extern "win64" fn _wutime64(path: *const u16, times: *const Utimbuf64) -> i32 {
    // SAFETY: the title's string.
    utime_path(unsafe { wide_path(path) }, times)
}

/// Copies `s` into a title's buffer of `size` units, or a fresh heap block
/// when `buf` is null.
unsafe fn give<T: super::string::Unit>(s: &[T], buf: *mut T, size: usize) -> *mut T {
    if buf.is_null() {
        return heap_copy(s);
    }
    if s.len() >= size {
        set_errno(ERANGE);
        return std::ptr::null_mut();
    }
    // SAFETY: the title's buffer holds `s` and its NUL.
    unsafe {
        std::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len());
        *buf.add(s.len()) = T::ZERO;
    }
    buf
}

unsafe extern "win64" fn _getcwd(buf: *mut c_char, size: i32) -> *mut c_char {
    match std::env::current_dir() {
        // SAFETY: the title's buffer.
        Ok(dir) => unsafe { give(dir.to_string_lossy().as_bytes(), buf.cast::<u8>(), size.max(0) as usize).cast() },
        Err(e) => {
            set_errno(super::errno_from_host(e.raw_os_error().unwrap_or(0)));
            std::ptr::null_mut()
        }
    }
}

unsafe extern "win64" fn _wgetcwd(buf: *mut u16, size: i32) -> *mut u16 {
    match std::env::current_dir() {
        Ok(dir) => {
            let w: Vec<u16> = dir.to_string_lossy().encode_utf16().collect();
            // SAFETY: the title's buffer.
            unsafe { give(&w, buf, size.max(0) as usize) }
        }
        Err(e) => {
            set_errno(super::errno_from_host(e.raw_os_error().unwrap_or(0)));
            std::ptr::null_mut()
        }
    }
}

unsafe extern "win64" fn _chdir(path: *const c_char) -> i32 {
    // SAFETY: the title's string; a C string of ours.
    path_call(unsafe { narrow_path(path) }, |p| unsafe { libc::chdir(p) })
}

unsafe extern "win64" fn _wchdir(path: *const u16) -> i32 {
    // SAFETY: as above.
    path_call(unsafe { wide_path(path) }, |p| unsafe { libc::chdir(p) })
}

/// `_fullpath`: an absolute path, `.` and `..` resolved, without touching
/// the disk; in the title's form (with `\`) unless it was a host path.
fn full_path(rel: &str) -> String {
    let windows = rel.contains('\\') || rel.as_bytes().get(1) == Some(&b':');
    let sep = if windows { '\\' } else { '/' };
    let mut base: Vec<String> = Vec::new();
    let rest = if rel.starts_with(['/', '\\']) || rel.as_bytes().get(1) == Some(&b':') {
        rel.to_string()
    } else {
        let cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        format!("{cwd}{sep}{rel}")
    };
    let (prefix, path) = match rest.as_bytes().get(1) {
        Some(b':') => (rest[..2].to_string(), rest[2..].to_string()),
        _ => (String::new(), rest),
    };
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                base.pop();
            }
            p => base.push(p.to_string()),
        }
    }
    format!("{prefix}{sep}{}", base.join(&sep.to_string()))
}

unsafe extern "win64" fn _fullpath(abs: *mut c_char, rel: *const c_char, max: usize) -> *mut c_char {
    let rel = if rel.is_null() || unsafe { *rel } == 0 { ".".to_string() } else { unsafe { narrow(rel) } };
    let full = full_path(&rel);
    // SAFETY: the title's buffer.
    unsafe { give(full.as_bytes(), abs.cast::<u8>(), max).cast() }
}

unsafe extern "win64" fn _wfullpath(abs: *mut u16, rel: *const u16, max: usize) -> *mut u16 {
    let rel = if rel.is_null() || unsafe { *rel } == 0 { ".".to_string() } else { unsafe { wide(rel) } };
    let full: Vec<u16> = full_path(&rel).encode_utf16().collect();
    // SAFETY: the title's buffer.
    unsafe { give(&full, abs, max) }
}

/// `_splitpath`: drive, directory, name and extension of a path.
fn split_path<T: super::string::Unit>(path: &[T]) -> [&[T]; 4] {
    let is = |c: T, b: u8| c.to_u32() == u32::from(b);
    let drive_len = if path.len() >= 2 && is(path[1], b':') { 2 } else { 0 };
    let rest = &path[drive_len..];
    let dir_len = rest.iter().rposition(|&c| is(c, b'\\') || is(c, b'/')).map_or(0, |i| i + 1);
    let file = &rest[dir_len..];
    let ext_at = file.iter().rposition(|&c| is(c, b'.')).unwrap_or(file.len());
    [&path[..drive_len], &rest[..dir_len], &file[..ext_at], &file[ext_at..]]
}

unsafe fn split_into<T: super::string::Unit>(path: *const T, out: [(*mut T, usize); 4], checked: bool) -> i32 {
    if path.is_null() {
        invalid_parameter("_splitpath");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's string.
    let parts = split_path(unsafe { units(path) });
    if checked && parts.iter().zip(&out).any(|(p, &(buf, size))| !buf.is_null() && p.len() >= size) {
        for &(buf, size) in &out {
            if !buf.is_null() && size > 0 {
                // SAFETY: the title's buffers.
                unsafe { *buf = T::ZERO };
            }
        }
        invalid_parameter("_splitpath_s");
        set_errno(ERANGE);
        return ERANGE;
    }
    for (part, &(buf, _)) in parts.iter().zip(&out) {
        if !buf.is_null() {
            // SAFETY: the title's buffers (checked when sizes are given).
            unsafe {
                std::ptr::copy_nonoverlapping(part.as_ptr(), buf, part.len());
                *buf.add(part.len()) = T::ZERO;
            }
        }
    }
    0
}

unsafe extern "win64" fn _splitpath(path: *const c_char, drive: *mut c_char, dir: *mut c_char, name: *mut c_char, ext: *mut c_char) {
    let out = [drive, dir, name, ext].map(|p| (p.cast::<u8>(), usize::MAX));
    // SAFETY: the title's buffers, which the unchecked form trusts.
    unsafe { split_into(path.cast::<u8>(), out, false) };
}

unsafe extern "win64" fn _wsplitpath(path: *const u16, drive: *mut u16, dir: *mut u16, name: *mut u16, ext: *mut u16) {
    let out = [drive, dir, name, ext].map(|p| (p, usize::MAX));
    // SAFETY: as above.
    unsafe { split_into(path, out, false) };
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn _splitpath_s(
    path: *const c_char,
    drive: *mut c_char,
    drive_size: usize,
    dir: *mut c_char,
    dir_size: usize,
    name: *mut c_char,
    name_size: usize,
    ext: *mut c_char,
    ext_size: usize,
) -> i32 {
    let out = [(drive, drive_size), (dir, dir_size), (name, name_size), (ext, ext_size)].map(|(p, s)| (p.cast::<u8>(), s));
    // SAFETY: the title's buffers and their sizes.
    unsafe { split_into(path.cast::<u8>(), out, true) }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn _wsplitpath_s(
    path: *const u16,
    drive: *mut u16,
    drive_size: usize,
    dir: *mut u16,
    dir_size: usize,
    name: *mut u16,
    name_size: usize,
    ext: *mut u16,
    ext_size: usize,
) -> i32 {
    let out = [(drive, drive_size), (dir, dir_size), (name, name_size), (ext, ext_size)];
    // SAFETY: the title's buffers and their sizes.
    unsafe { split_into(path, out, true) }
}

/// `_makepath`: drive, directory, name and extension joined.
unsafe fn make_path<T: super::string::Unit>(parts: [*const T; 4]) -> Vec<T> {
    let slash = T::from_u32(u32::from(b'\\'));
    let mut out = Vec::new();
    for (i, &p) in parts.iter().enumerate() {
        if p.is_null() {
            continue;
        }
        // SAFETY: the title's strings.
        let s = unsafe { units(p) };
        if s.is_empty() {
            continue;
        }
        match i {
            0 => {
                out.push(s[0]);
                out.push(T::from_u32(u32::from(b':')));
            }
            1 => {
                out.extend_from_slice(s);
                let last = s[s.len() - 1].to_u32();
                if last != u32::from(b'\\') && last != u32::from(b'/') {
                    out.push(slash);
                }
            }
            3 => {
                if s[0].to_u32() != u32::from(b'.') {
                    out.push(T::from_u32(u32::from(b'.')));
                }
                out.extend_from_slice(s);
            }
            _ => out.extend_from_slice(s),
        }
    }
    out
}

unsafe extern "win64" fn _makepath_s(
    path: *mut c_char,
    size: usize,
    drive: *const c_char,
    dir: *const c_char,
    name: *const c_char,
    ext: *const c_char,
) -> i32 {
    // SAFETY: the title's strings and buffer.
    unsafe {
        let p = make_path([drive, dir, name, ext].map(|s| s.cast::<u8>()));
        if path.is_null() || p.len() >= size {
            invalid_parameter("_makepath_s");
            set_errno(if path.is_null() { EINVAL } else { ERANGE });
            return if path.is_null() { EINVAL } else { ERANGE };
        }
        give(&p, path.cast::<u8>(), size);
    }
    0
}

unsafe extern "win64" fn _wmakepath_s(
    path: *mut u16,
    size: usize,
    drive: *const u16,
    dir: *const u16,
    name: *const u16,
    ext: *const u16,
) -> i32 {
    // SAFETY: the title's strings and buffer.
    unsafe {
        let p = make_path([drive, dir, name, ext]);
        if path.is_null() || p.len() >= size {
            invalid_parameter("_wmakepath_s");
            set_errno(if path.is_null() { EINVAL } else { ERANGE });
            return if path.is_null() { EINVAL } else { ERANGE };
        }
        give(&p, path, size);
    }
    0
}

unsafe extern "win64" fn _makepath(path: *mut c_char, drive: *const c_char, dir: *const c_char, name: *const c_char, ext: *const c_char) {
    // SAFETY: as `_makepath_s`, with a buffer the title says is big enough.
    unsafe { _makepath_s(path, 260, drive, dir, name, ext) };
}

unsafe extern "win64" fn _wmakepath(path: *mut u16, drive: *const u16, dir: *const u16, name: *const u16, ext: *const u16) {
    // SAFETY: as `_wmakepath_s`.
    unsafe { _wmakepath_s(path, 260, drive, dir, name, ext) };
}

// --- _findfirst -------------------------------------------------------------------

/// One directory entry found.
#[derive(Debug, Clone)]
struct Found {
    name: String,
    attrib: u32,
    created: i64,
    accessed: i64,
    written: i64,
    size: i64,
}

#[derive(Debug)]
struct Search {
    entries: Vec<Found>,
    next: usize,
}

fn searches() -> &'static Mutex<std::collections::HashMap<isize, Search>> {
    static S: OnceLock<Mutex<std::collections::HashMap<isize, Search>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

static NEXT_SEARCH: AtomicIsize = AtomicIsize::new(1);

/// Windows wildcards (`*`, `?`), case-insensitively; `*.*` matches all.
fn wildcard(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n, mut star, mut mark) = (0, 0, None, 0);
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p].to_lowercase().eq(name[n].to_lowercase())) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            mark = n;
            p += 1;
        } else if let Some(s) = star {
            p = s + 1;
            mark += 1;
            n = mark;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

fn search(spec: &str) -> Option<Vec<Found>> {
    let cut = spec.rfind(['\\', '/']).map_or(0, |i| i + 1);
    let (dir, pattern) = spec.split_at(cut);
    let pattern = if pattern == "*.*" || pattern.is_empty() { "*" } else { pattern };
    let pattern: Vec<char> = pattern.chars().collect();
    let dir = if dir.is_empty() { PathBuf::from(".") } else { host_path(dir) };
    let read = match std::fs::read_dir(&dir) {
        Ok(r) => r,
        Err(e) => {
            set_errno(super::errno_from_host(e.raw_os_error().unwrap_or(libc::ENOENT)));
            return None;
        }
    };
    let entry = |name: String, meta: Option<std::fs::Metadata>| {
        use std::os::unix::fs::MetadataExt;
        let (attrib, size, written, accessed) = match &meta {
            Some(m) => {
                let mut a = if m.is_dir() { 0x10 } else { 0x20 }; // _A_SUBDIR / _A_ARCH
                if m.permissions().readonly() {
                    a |= 0x01;
                }
                if name.starts_with('.') && name != "." && name != ".." {
                    a |= 0x02; // hidden, as on the Mac
                }
                (a, if m.is_dir() { 0 } else { m.len() as i64 }, m.mtime(), m.atime())
            }
            None => (0, 0, 0, 0),
        };
        Found { name, attrib, created: written, accessed, written, size }
    };
    let mut entries = vec![
        entry(".".into(), std::fs::metadata(&dir).ok()),
        entry("..".into(), std::fs::metadata(dir.join("..")).ok()),
    ];
    for e in read.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        entries.push(entry(name, e.metadata().ok()));
    }
    entries.retain(|f| wildcard(&pattern, &f.name.chars().collect::<Vec<_>>()));
    if entries.is_empty() {
        set_errno(ENOENT);
        return None;
    }
    Some(entries)
}

/// The `_finddata*_t` layouts, by field offsets: (size, name, 32-bit size, wide).
#[derive(Clone, Copy)]
struct FindLayout {
    name_at: usize,
    size_32: bool,
    wide: bool,
}

const FIND64: FindLayout = FindLayout { name_at: 40, size_32: false, wide: false };
const FIND64I32: FindLayout = FindLayout { name_at: 36, size_32: true, wide: false };
const WFIND64: FindLayout = FindLayout { name_at: 40, size_32: false, wide: true };
const WFIND64I32: FindLayout = FindLayout { name_at: 36, size_32: true, wide: true };

unsafe fn put_found(f: &Found, out: *mut u8, layout: FindLayout) {
    // SAFETY: the title's `_finddata*_t`.
    unsafe {
        out.cast::<u32>().write_unaligned(f.attrib);
        out.add(8).cast::<i64>().write_unaligned(f.created);
        out.add(16).cast::<i64>().write_unaligned(f.accessed);
        out.add(24).cast::<i64>().write_unaligned(f.written);
        if layout.size_32 {
            out.add(32).cast::<u32>().write_unaligned(f.size.min(i64::from(u32::MAX)) as u32);
        } else {
            out.add(32).cast::<i64>().write_unaligned(f.size);
        }
        let name = out.add(layout.name_at);
        if layout.wide {
            let w: Vec<u16> = f.name.encode_utf16().take(259).collect();
            std::ptr::copy_nonoverlapping(w.as_ptr(), name.cast::<u16>(), w.len());
            name.cast::<u16>().add(w.len()).write_unaligned(0);
        } else {
            let b = f.name.as_bytes();
            let n = b.len().min(259);
            std::ptr::copy_nonoverlapping(b.as_ptr(), name, n);
            *name.add(n) = 0;
        }
    }
}

unsafe fn find_first(spec: Option<String>, out: *mut u8, layout: FindLayout) -> isize {
    let Some(spec) = spec else {
        invalid_parameter("_findfirst");
        set_errno(EINVAL);
        return -1;
    };
    if out.is_null() {
        invalid_parameter("_findfirst");
        set_errno(EINVAL);
        return -1;
    }
    let Some(entries) = search(&spec) else { return -1 };
    // SAFETY: the title's struct.
    unsafe { put_found(&entries[0], out, layout) };
    let handle = NEXT_SEARCH.fetch_add(1, Ordering::Relaxed);
    searches().lock().unwrap_or_else(|e| e.into_inner()).insert(handle, Search { entries, next: 1 });
    handle
}

unsafe fn find_next(handle: isize, out: *mut u8, layout: FindLayout) -> i32 {
    let mut all = searches().lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = all.get_mut(&handle) else {
        set_errno(EINVAL);
        return -1;
    };
    match s.entries.get(s.next) {
        Some(f) if !out.is_null() => {
            // SAFETY: the title's struct.
            unsafe { put_found(f, out, layout) };
            s.next += 1;
            0
        }
        _ => {
            set_errno(ENOENT);
            -1
        }
    }
}

unsafe extern "win64" fn _findfirst64(spec: *const c_char, out: *mut u8) -> isize {
    // SAFETY: the title's string and struct.
    unsafe { find_first((!spec.is_null()).then(|| narrow(spec)), out, FIND64) }
}

unsafe extern "win64" fn _findfirst64i32(spec: *const c_char, out: *mut u8) -> isize {
    // SAFETY: the title's string and struct.
    unsafe { find_first((!spec.is_null()).then(|| narrow(spec)), out, FIND64I32) }
}

unsafe extern "win64" fn _wfindfirst64(spec: *const u16, out: *mut u8) -> isize {
    // SAFETY: the title's string and struct.
    unsafe { find_first((!spec.is_null()).then(|| wide(spec)), out, WFIND64) }
}

unsafe extern "win64" fn _wfindfirst64i32(spec: *const u16, out: *mut u8) -> isize {
    // SAFETY: the title's string and struct.
    unsafe { find_first((!spec.is_null()).then(|| wide(spec)), out, WFIND64I32) }
}

unsafe extern "win64" fn _findnext64(handle: isize, out: *mut u8) -> i32 {
    // SAFETY: the title's struct.
    unsafe { find_next(handle, out, FIND64) }
}

unsafe extern "win64" fn _findnext64i32(handle: isize, out: *mut u8) -> i32 {
    // SAFETY: the title's struct.
    unsafe { find_next(handle, out, FIND64I32) }
}

unsafe extern "win64" fn _wfindnext64(handle: isize, out: *mut u8) -> i32 {
    // SAFETY: the title's struct.
    unsafe { find_next(handle, out, WFIND64) }
}

unsafe extern "win64" fn _wfindnext64i32(handle: isize, out: *mut u8) -> i32 {
    // SAFETY: the title's struct.
    unsafe { find_next(handle, out, WFIND64I32) }
}

unsafe extern "win64" fn _findclose(handle: isize) -> i32 {
    if searches().lock().unwrap_or_else(|e| e.into_inner()).remove(&handle).is_some() {
        0
    } else {
        set_errno(EINVAL);
        -1
    }
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: __acrt_iob_func, fopen, _wfopen, fopen_s, _wfopen_s, _fsopen, _wfsopen, freopen, _wfreopen, freopen_s,
        _wfreopen_s, _fdopen, _wfdopen, fclose, _fcloseall, fread, fwrite, fgetc, fputc, ungetc, fgets, fputs, fgetwc,
        fputwc, ungetwc, fgetws, fputws, puts, _putws, putchar, putwchar, getchar, getwchar, fseek, _fseeki64, ftell,
        _ftelli64, rewind, fgetpos, fsetpos, feof, ferror, clearerr, clearerr_s, fflush, _flushall, setvbuf, setbuf,
        _fileno, _lock_file, _unlock_file, tmpfile, tmpfile_s, _getmaxstdio, _setmaxstdio);
    exports!(t: _open, _wopen, _sopen, _wsopen, _sopen_s, _wsopen_s, _close, _read, _write, _lseek, _lseeki64, _tell,
        _telli64, _filelength, _filelengthi64, _eof, _chsize, _chsize_s, _commit, _dup, _dup2, _isatty, _setmode,
        _access, _waccess, _access_s, _waccess_s, _umask);
    exports!(t: _stat64, _wstat64, _fstat64, _stat64i32, _wstat64i32, _fstat64i32, _mkdir, _wmkdir, _rmdir, _wrmdir,
        remove, _wremove, rename, _wrename, _chmod, _wchmod, _utime64, _wutime64, _getcwd, _wgetcwd, _chdir, _wchdir,
        _fullpath, _wfullpath, _splitpath, _wsplitpath, _splitpath_s, _wsplitpath_s, _makepath, _wmakepath,
        _makepath_s, _wmakepath_s, _findfirst64, _findfirst64i32, _wfindfirst64, _wfindfirst64i32, _findnext64,
        _findnext64i32, _wfindnext64, _wfindnext64i32, _findclose);
    let aliases: &[(&'static str, &'static str)] = &[
        ("getc", "fgetc"),
        ("putc", "fputc"),
        ("getwc", "fgetwc"),
        ("putwc", "fputwc"),
        ("_fgetchar", "getchar"),
        ("_fputchar", "putchar"),
        ("_fgetwchar", "getwchar"),
        ("_fputwchar", "putwchar"),
        ("_fgetc_nolock", "fgetc"),
        ("_fputc_nolock", "fputc"),
        ("_getc_nolock", "fgetc"),
        ("_putc_nolock", "fputc"),
        ("_ungetc_nolock", "ungetc"),
        ("_fgetwc_nolock", "fgetwc"),
        ("_fputwc_nolock", "fputwc"),
        ("_ungetwc_nolock", "ungetwc"),
        ("_fread_nolock", "fread"),
        ("_fread_nolock_s", "fread"),
        ("_fwrite_nolock", "fwrite"),
        ("_fseek_nolock", "fseek"),
        ("_fseeki64_nolock", "_fseeki64"),
        ("_ftell_nolock", "ftell"),
        ("_ftelli64_nolock", "_ftelli64"),
        ("_fflush_nolock", "fflush"),
        ("_fclose_nolock", "fclose"),
        ("_unlink", "remove"),
        ("_wunlink", "_wremove"),
        ("_findfirst", "_findfirst64i32"),
        ("_findnext", "_findnext64i32"),
        ("_wfindfirst", "_wfindfirst64i32"),
        ("_wfindnext", "_wfindnext64i32"),
    ];
    for &(alias, name) in aliases {
        let at = t[name];
        t.insert(alias, at);
    }
}
