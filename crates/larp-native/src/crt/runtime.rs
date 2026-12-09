//! The runtime around the title's code: start-up (`_initterm`, `argv`, the
//! environment), exit (`exit`, `atexit`, onexit tables), `errno` and the
//! invalid-parameter handler, floating-point control (`_controlfp_s`,
//! `fenv.h` over MXCSR), `signal`/`raise`, sorting and searching, `rand`,
//! the locale (the C locale, UTF-8), and the C parts of `vcruntime140`
//! (`_purecall`, `std::exception` and `type_info` helpers, `setjmp`,
//! `__C_specific_handler`).

use std::cell::Cell;
use std::ffi::{CString, c_char, c_void};
use std::sync::atomic::{AtomicI32, AtomicPtr, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

use super::errno::{EINVAL, ENOENT, ENOMEM, ERANGE};
use super::string::{heap_copy, narrow, to_wide, units, wide};
use super::{
    INVALID_PARAMETER, THREAD_INVALID_PARAMETER, Table, doserrno_location, errno_location, exports, get_errno,
    invalid_parameter, set_errno,
};
use crate::exception;

// --- argv and the command line ----------------------------------------------

static ARGC: AtomicI32 = AtomicI32::new(0);
static ARGV: AtomicPtr<*mut c_char> = AtomicPtr::new(std::ptr::null_mut());
static WARGV: AtomicPtr<*mut u16> = AtomicPtr::new(std::ptr::null_mut());
static ACMDLN: AtomicPtr<c_char> = AtomicPtr::new(std::ptr::null_mut());
static WCMDLN: AtomicPtr<u16> = AtomicPtr::new(std::ptr::null_mut());
static PGMPTR: AtomicPtr<c_char> = AtomicPtr::new(std::ptr::null_mut());
static WPGMPTR: AtomicPtr<u16> = AtomicPtr::new(std::ptr::null_mut());

fn leak_narrow(s: &str) -> *mut c_char {
    CString::new(s.replace('\0', "")).unwrap_or_default().into_raw()
}

fn leak_wide(s: &str) -> *mut u16 {
    Box::leak(to_wide(s).into_boxed_slice()).as_mut_ptr()
}

fn quote(arg: &str) -> String {
    if arg.is_empty() || arg.contains([' ', '\t', '"']) { format!("\"{}\"", arg.replace('"', "\\\"")) } else { arg.to_string() }
}

/// Sets what the title sees as its command line: `program` (its own path,
/// in the title's form) and its arguments. Without it, the title is
/// `title.exe` with no arguments.
pub fn set_command_line(program: &str, args: &[&str]) {
    let all: Vec<&str> = std::iter::once(program).chain(args.iter().copied()).collect();
    let mut argv: Vec<*mut c_char> = all.iter().map(|a| leak_narrow(a)).collect();
    argv.push(std::ptr::null_mut());
    let mut wargv: Vec<*mut u16> = all.iter().map(|a| leak_wide(a)).collect();
    wargv.push(std::ptr::null_mut());
    let line = all.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ");
    ARGC.store(all.len() as i32, Ordering::Release);
    ARGV.store(Box::leak(argv.into_boxed_slice()).as_mut_ptr(), Ordering::Release);
    WARGV.store(Box::leak(wargv.into_boxed_slice()).as_mut_ptr(), Ordering::Release);
    ACMDLN.store(leak_narrow(&line), Ordering::Release);
    WCMDLN.store(leak_wide(&line), Ordering::Release);
    PGMPTR.store(leak_narrow(program), Ordering::Release);
    WPGMPTR.store(leak_wide(program), Ordering::Release);
}

fn ensure_args() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if ARGV.load(Ordering::Acquire).is_null() {
            set_command_line("title.exe", &[]);
        }
    });
}

unsafe extern "win64" fn __p___argc() -> *mut i32 {
    ensure_args();
    ARGC.as_ptr()
}

unsafe extern "win64" fn __p___argv() -> *mut *mut *mut c_char {
    ensure_args();
    ARGV.as_ptr()
}

unsafe extern "win64" fn __p___wargv() -> *mut *mut *mut u16 {
    ensure_args();
    WARGV.as_ptr()
}

unsafe extern "win64" fn __p__acmdln() -> *mut *mut c_char {
    ensure_args();
    ACMDLN.as_ptr()
}

unsafe extern "win64" fn __p__wcmdln() -> *mut *mut u16 {
    ensure_args();
    WCMDLN.as_ptr()
}

unsafe extern "win64" fn __p__pgmptr() -> *mut *mut c_char {
    ensure_args();
    PGMPTR.as_ptr()
}

unsafe extern "win64" fn __p__wpgmptr() -> *mut *mut u16 {
    ensure_args();
    WPGMPTR.as_ptr()
}

unsafe extern "win64" fn _get_pgmptr(out: *mut *mut c_char) -> i32 {
    ensure_args();
    if out.is_null() {
        return EINVAL;
    }
    // SAFETY: the title's out parameter.
    unsafe { *out = PGMPTR.load(Ordering::Acquire) };
    0
}

unsafe extern "win64" fn _get_wpgmptr(out: *mut *mut u16) -> i32 {
    ensure_args();
    if out.is_null() {
        return EINVAL;
    }
    // SAFETY: the title's out parameter.
    unsafe { *out = WPGMPTR.load(Ordering::Acquire) };
    0
}

/// The command line after the program name (what `WinMain` gets).
fn after_program<T: super::string::Unit>(line: *const T) -> *const T {
    // SAFETY: our own NUL-terminated command line.
    unsafe {
        let mut p = line;
        let quoted = (*p).to_u32() == u32::from(b'"');
        if quoted {
            p = p.add(1);
            while (*p).to_u32() != 0 && (*p).to_u32() != u32::from(b'"') {
                p = p.add(1);
            }
            if (*p).to_u32() != 0 {
                p = p.add(1);
            }
        } else {
            while (*p).to_u32() > u32::from(b' ') {
                p = p.add(1);
            }
        }
        while (*p).to_u32() == u32::from(b' ') || (*p).to_u32() == u32::from(b'\t') {
            p = p.add(1);
        }
        p
    }
}

unsafe extern "win64" fn _get_narrow_winmain_command_line() -> *const c_char {
    ensure_args();
    after_program(ACMDLN.load(Ordering::Acquire).cast::<u8>()).cast()
}

unsafe extern "win64" fn _get_wide_winmain_command_line() -> *const u16 {
    ensure_args();
    after_program(WCMDLN.load(Ordering::Acquire))
}

unsafe extern "win64" fn _configure_narrow_argv(_mode: i32) -> i32 {
    ensure_args();
    0
}

unsafe extern "win64" fn _configure_wide_argv(_mode: i32) -> i32 {
    ensure_args();
    0
}

// --- the environment ----------------------------------------------------------

/// One variable: its name, and its `NAME=value` entries (leaked: pointers
/// the title holds stay valid).
struct Var {
    name: String,
    narrow: *mut c_char,
    wide: *mut u16,
}

// SAFETY: the pointers are leaked, immutable strings.
unsafe impl Send for Var {}

static ENVIRON: AtomicPtr<*mut c_char> = AtomicPtr::new(std::ptr::null_mut());
static WENVIRON: AtomicPtr<*mut u16> = AtomicPtr::new(std::ptr::null_mut());

fn env() -> &'static Mutex<Vec<Var>> {
    static ENV: OnceLock<Mutex<Vec<Var>>> = OnceLock::new();
    ENV.get_or_init(|| {
        let vars: Vec<Var> = std::env::vars_os()
            .map(|(k, v)| {
                let (k, v) = (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned());
                let entry = format!("{k}={v}");
                Var { name: k, narrow: leak_narrow(&entry), wide: leak_wide(&entry) }
            })
            .collect();
        publish_env(&vars);
        Mutex::new(vars)
    })
}

/// Rebuilds `environ`/`_wenviron` (the old arrays are left, as the title
/// may still hold them).
fn publish_env(vars: &[Var]) {
    let mut narrow: Vec<*mut c_char> = vars.iter().map(|v| v.narrow).collect();
    narrow.push(std::ptr::null_mut());
    let mut wide: Vec<*mut u16> = vars.iter().map(|v| v.wide).collect();
    wide.push(std::ptr::null_mut());
    ENVIRON.store(Box::leak(narrow.into_boxed_slice()).as_mut_ptr(), Ordering::Release);
    WENVIRON.store(Box::leak(wide.into_boxed_slice()).as_mut_ptr(), Ordering::Release);
}

/// The value of a variable (names ignore case, as on Windows): pointers
/// into its entries.
fn lookup(name: &str) -> Option<(*mut c_char, *mut u16)> {
    let vars = env().lock().unwrap_or_else(|e| e.into_inner());
    let v = vars.iter().find(|v| v.name.eq_ignore_ascii_case(name))?;
    let skip = v.name.len() + 1;
    let wide_skip = v.name.encode_utf16().count() + 1;
    // SAFETY: inside the entries, past `NAME=`.
    Some(unsafe { (v.narrow.add(skip), v.wide.add(wide_skip)) })
}

/// Sets (or with an empty value, removes) a variable.
fn put(name: &str, value: &str) -> bool {
    if name.is_empty() || name.contains('=') {
        return false;
    }
    let mut vars = env().lock().unwrap_or_else(|e| e.into_inner());
    vars.retain(|v| !v.name.eq_ignore_ascii_case(name));
    if !value.is_empty() {
        let entry = format!("{name}={value}");
        vars.push(Var { name: name.to_string(), narrow: leak_narrow(&entry), wide: leak_wide(&entry) });
    }
    publish_env(&vars);
    true
}

unsafe extern "win64" fn _initialize_narrow_environment() -> i32 {
    env();
    0
}

unsafe extern "win64" fn _initialize_wide_environment() -> i32 {
    env();
    0
}

unsafe extern "win64" fn __p__environ() -> *mut *mut *mut c_char {
    env();
    ENVIRON.as_ptr()
}

unsafe extern "win64" fn __p__wenviron() -> *mut *mut *mut u16 {
    env();
    WENVIRON.as_ptr()
}

unsafe extern "win64" fn _get_initial_narrow_environment() -> *mut *mut c_char {
    env();
    ENVIRON.load(Ordering::Acquire)
}

unsafe extern "win64" fn _get_initial_wide_environment() -> *mut *mut u16 {
    env();
    WENVIRON.load(Ordering::Acquire)
}

unsafe extern "win64" fn getenv(name: *const c_char) -> *mut c_char {
    if name.is_null() {
        invalid_parameter("getenv");
        set_errno(EINVAL);
        return std::ptr::null_mut();
    }
    // SAFETY: the title's string.
    lookup(&unsafe { narrow(name) }).map_or(std::ptr::null_mut(), |(n, _)| n)
}

unsafe extern "win64" fn _wgetenv(name: *const u16) -> *mut u16 {
    if name.is_null() {
        invalid_parameter("_wgetenv");
        set_errno(EINVAL);
        return std::ptr::null_mut();
    }
    // SAFETY: the title's string.
    lookup(&unsafe { wide(name) }).map_or(std::ptr::null_mut(), |(_, w)| w)
}

unsafe fn get_s<T: super::string::Unit>(written: *mut usize, buf: *mut T, size: usize, value: Option<*mut T>) -> i32 {
    if written.is_null() {
        invalid_parameter("getenv_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's out parameter and buffer; our value.
    unsafe {
        let Some(value) = value else {
            *written = 0;
            if !buf.is_null() && size > 0 {
                *buf = T::ZERO;
            }
            return 0;
        };
        let v = units(value);
        *written = v.len() + 1;
        if buf.is_null() || size == 0 {
            return 0;
        }
        if v.len() >= size {
            *buf = T::ZERO;
            set_errno(ERANGE);
            return ERANGE;
        }
        std::ptr::copy_nonoverlapping(v.as_ptr(), buf, v.len());
        *buf.add(v.len()) = T::ZERO;
    }
    0
}

unsafe extern "win64" fn getenv_s(written: *mut usize, buf: *mut c_char, size: usize, name: *const c_char) -> i32 {
    if name.is_null() {
        invalid_parameter("getenv_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's string, out parameter and buffer.
    unsafe {
        let value = lookup(&narrow(name)).map(|(n, _)| n.cast::<u8>());
        get_s(written, buf.cast::<u8>(), size, value)
    }
}

unsafe extern "win64" fn _wgetenv_s(written: *mut usize, buf: *mut u16, size: usize, name: *const u16) -> i32 {
    if name.is_null() {
        invalid_parameter("_wgetenv_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's string, out parameter and buffer.
    unsafe {
        let value = lookup(&wide(name)).map(|(_, w)| w);
        get_s(written, buf, size, value)
    }
}

unsafe extern "win64" fn _dupenv_s(out: *mut *mut c_char, len: *mut usize, name: *const c_char) -> i32 {
    if out.is_null() || name.is_null() {
        invalid_parameter("_dupenv_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's string and out parameters.
    unsafe {
        match lookup(&narrow(name)) {
            Some((n, _)) => {
                let v = units(n.cast::<u8>());
                *out = heap_copy(v).cast();
                if (*out).is_null() {
                    set_errno(ENOMEM);
                    return ENOMEM;
                }
                if !len.is_null() {
                    *len = v.len() + 1;
                }
            }
            None => {
                *out = std::ptr::null_mut();
                if !len.is_null() {
                    *len = 0;
                }
            }
        }
    }
    0
}

unsafe extern "win64" fn _wdupenv_s(out: *mut *mut u16, len: *mut usize, name: *const u16) -> i32 {
    if out.is_null() || name.is_null() {
        invalid_parameter("_wdupenv_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's string and out parameters.
    unsafe {
        match lookup(&wide(name)) {
            Some((_, w)) => {
                let v = units(w);
                *out = heap_copy(v);
                if (*out).is_null() {
                    set_errno(ENOMEM);
                    return ENOMEM;
                }
                if !len.is_null() {
                    *len = v.len() + 1;
                }
            }
            None => {
                *out = std::ptr::null_mut();
                if !len.is_null() {
                    *len = 0;
                }
            }
        }
    }
    0
}

fn put_entry(entry: &str) -> i32 {
    match entry.split_once('=') {
        Some((name, value)) if put(name, value) => 0,
        _ => {
            set_errno(EINVAL);
            -1
        }
    }
}

unsafe extern "win64" fn _putenv(entry: *const c_char) -> i32 {
    if entry.is_null() {
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's string.
    put_entry(&unsafe { narrow(entry) })
}

unsafe extern "win64" fn _wputenv(entry: *const u16) -> i32 {
    if entry.is_null() {
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's string.
    put_entry(&unsafe { wide(entry) })
}

unsafe extern "win64" fn _putenv_s(name: *const c_char, value: *const c_char) -> i32 {
    if name.is_null() || value.is_null() {
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's strings.
    if put(&unsafe { narrow(name) }, &unsafe { narrow(value) }) { 0 } else { EINVAL }
}

unsafe extern "win64" fn _wputenv_s(name: *const u16, value: *const u16) -> i32 {
    if name.is_null() || value.is_null() {
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's strings.
    if put(&unsafe { wide(name) }, &unsafe { wide(value) }) { 0 } else { EINVAL }
}

// --- start-up ----------------------------------------------------------------

type Init = unsafe extern "win64" fn();
type InitE = unsafe extern "win64" fn() -> i32;

unsafe extern "win64" fn _initterm(begin: *const usize, end: *const usize) {
    let mut p = begin;
    while p < end {
        // SAFETY: the title's table of initializers (null entries skipped).
        unsafe {
            if *p != 0 {
                let f: Init = std::mem::transmute(*p);
                f();
            }
            p = p.add(1);
        }
    }
}

unsafe extern "win64" fn _initterm_e(begin: *const usize, end: *const usize) -> i32 {
    let mut p = begin;
    while p < end {
        // SAFETY: as `_initterm`.
        unsafe {
            if *p != 0 {
                let f: InitE = std::mem::transmute(*p);
                let r = f();
                if r != 0 {
                    return r;
                }
            }
            p = p.add(1);
        }
    }
    0
}

static FMODE: AtomicI32 = AtomicI32::new(0x4000); // _O_TEXT
static COMMODE: AtomicI32 = AtomicI32::new(0);
static NEW_MODE: AtomicI32 = AtomicI32::new(0);

unsafe extern "win64" fn _set_app_type(_kind: i32) {}

unsafe extern "win64" fn __setusermatherr(_handler: usize) {}

unsafe extern "win64" fn _set_fmode(mode: i32) -> i32 {
    FMODE.store(mode, Ordering::Relaxed);
    0
}

unsafe extern "win64" fn _get_fmode(out: *mut i32) -> i32 {
    if out.is_null() {
        return EINVAL;
    }
    // SAFETY: the title's out parameter.
    unsafe { *out = FMODE.load(Ordering::Relaxed) };
    0
}

unsafe extern "win64" fn __p__fmode() -> *mut i32 {
    FMODE.as_ptr()
}

unsafe extern "win64" fn __p__commode() -> *mut i32 {
    COMMODE.as_ptr()
}

unsafe extern "win64" fn _set_new_mode(mode: i32) -> i32 {
    NEW_MODE.swap(mode, Ordering::Relaxed)
}

unsafe extern "win64" fn _query_new_mode() -> i32 {
    NEW_MODE.load(Ordering::Relaxed)
}

unsafe extern "win64" fn _configthreadlocale(_kind: i32) -> i32 {
    2 // _DISABLE_PER_THREAD_LOCALE: there is one locale, the C one
}

unsafe extern "win64" fn _set_error_mode(_mode: i32) -> i32 {
    0
}

unsafe extern "win64" fn __telemetry_main_invoke_trigger(_module: usize) {}

unsafe extern "win64" fn __telemetry_main_return_trigger(_module: usize) {}

// --- exit ----------------------------------------------------------------------

/// What `exit` ends with, after the title's handlers.
pub type ExitHandler = fn(i32) -> !;

fn default_exit(code: i32) -> ! {
    std::process::exit(code)
}

static EXIT_HANDLER: RwLock<ExitHandler> = RwLock::new(default_exit);

/// Sets what ends the process when the title calls `exit`, `_exit` or
/// `abort` (after its `atexit` functions, and stdio flushed, for `exit`).
/// By default the host process exits with the code.
pub fn set_exit_handler(handler: ExitHandler) {
    *EXIT_HANDLER.write().unwrap_or_else(|e| e.into_inner()) = handler;
}

fn end(code: i32) -> ! {
    let handler = *EXIT_HANDLER.read().unwrap_or_else(|e| e.into_inner());
    handler(code)
}

// --- what kernel32 shares with the C runtime -----------------------------------

/// `ExitProcess`'s end: stdio flushed (as the C runtime's DLL does when the
/// process detaches), no `atexit` functions, then the exit handler.
pub(crate) fn exit_process(code: i32) -> ! {
    super::stdio::flush_all();
    end(code)
}

/// The command line, narrow and wide (`GetCommandLineA`/`W`).
pub(crate) fn command_line() -> (*const c_char, *const u16) {
    ensure_args();
    (ACMDLN.load(Ordering::Acquire), WCMDLN.load(Ordering::Acquire))
}

/// The program's own path, as the title was told it (`GetModuleFileName`).
pub(crate) fn program() -> String {
    ensure_args();
    // SAFETY: our own NUL-terminated string.
    unsafe { narrow(PGMPTR.load(Ordering::Acquire)) }
}

/// A variable's value (`GetEnvironmentVariable`).
pub(crate) fn env_get(name: &str) -> Option<String> {
    // SAFETY: inside our own entry.
    lookup(name).map(|(n, _)| unsafe { narrow(n) })
}

/// Sets a variable, or removes it with `None` (`SetEnvironmentVariable`).
pub(crate) fn env_set(name: &str, value: Option<&str>) -> bool {
    put(name, value.unwrap_or(""))
}

/// Every variable as `NAME=value` (`GetEnvironmentStrings`).
pub(crate) fn env_all() -> Vec<String> {
    let vars = env().lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: our own entries.
    vars.iter().map(|v| unsafe { narrow(v.narrow) }).collect()
}

fn atexit_list() -> &'static Mutex<Vec<usize>> {
    static L: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    &L
}

fn quick_exit_list() -> &'static Mutex<Vec<usize>> {
    static L: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    &L
}

static TLS_EXIT_CALLBACK: AtomicUsize = AtomicUsize::new(0);

/// Runs a list's functions, last registered first (they may add more).
fn run_list(list: &Mutex<Vec<usize>>) {
    loop {
        let f = list.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let Some(f) = f else { break };
        // SAFETY: a function the title registered.
        unsafe {
            let f: Init = std::mem::transmute(f);
            f();
        }
    }
}

fn run_exit_handlers() {
    let tls = TLS_EXIT_CALLBACK.swap(0, Ordering::AcqRel);
    if tls != 0 {
        // SAFETY: the title's TLS callback: `(module, DLL_PROCESS_DETACH, NULL)`.
        unsafe {
            let f: unsafe extern "win64" fn(usize, u32, usize) = std::mem::transmute(tls);
            f(0, 0, 0);
        }
    }
    run_list(atexit_list());
    super::stdio::flush_all();
}

unsafe extern "win64" fn atexit(f: usize) -> i32 {
    if f == 0 {
        return -1;
    }
    atexit_list().lock().unwrap_or_else(|e| e.into_inner()).push(f);
    0
}

unsafe extern "win64" fn _onexit(f: usize) -> usize {
    // SAFETY: as `atexit`.
    if unsafe { atexit(f) } == 0 { f } else { 0 }
}

unsafe extern "win64" fn at_quick_exit(f: usize) -> i32 {
    if f == 0 {
        return -1;
    }
    quick_exit_list().lock().unwrap_or_else(|e| e.into_inner()).push(f);
    0
}

unsafe extern "win64" fn exit(code: i32) -> ! {
    run_exit_handlers();
    end(code)
}

unsafe extern "win64" fn _exit(code: i32) -> ! {
    end(code)
}

unsafe extern "win64" fn quick_exit(code: i32) -> ! {
    run_list(quick_exit_list());
    end(code)
}

unsafe extern "win64" fn _cexit() {
    run_exit_handlers();
}

unsafe extern "win64" fn _c_exit() {}

unsafe extern "win64" fn _register_thread_local_exe_atexit_callback(f: usize) {
    TLS_EXIT_CALLBACK.store(f, Ordering::Release);
}

/// `_onexit_table_t`: the module's own list (pointers kept plain here).
#[repr(C)]
struct OnexitTable {
    first: *mut usize,
    last: *mut usize,
    end: *mut usize,
}

unsafe extern "win64" fn _initialize_onexit_table(table: *mut OnexitTable) -> i32 {
    if table.is_null() {
        return -1;
    }
    // SAFETY: the title's table.
    unsafe {
        if (*table).first.is_null() {
            *table = OnexitTable { first: std::ptr::null_mut(), last: std::ptr::null_mut(), end: std::ptr::null_mut() };
        }
    }
    0
}

unsafe extern "win64" fn _register_onexit_function(table: *mut OnexitTable, f: usize) -> i32 {
    if table.is_null() {
        return -1;
    }
    // SAFETY: the title's table, its array from this heap.
    unsafe {
        let t = &mut *table;
        if t.last == t.end {
            let len = if t.first.is_null() { 0 } else { t.last.offset_from(t.first) as usize };
            let cap = (len * 2).max(32);
            let grown = libc::realloc(t.first.cast(), cap * 8).cast::<usize>();
            if grown.is_null() {
                return -1;
            }
            t.first = grown;
            t.last = grown.add(len);
            t.end = grown.add(cap);
        }
        *t.last = f;
        t.last = t.last.add(1);
    }
    0
}

unsafe extern "win64" fn _execute_onexit_table(table: *mut OnexitTable) -> i32 {
    if table.is_null() {
        return -1;
    }
    // SAFETY: the title's table; it is emptied before its functions run.
    unsafe {
        let t = std::ptr::replace(table, OnexitTable { first: std::ptr::null_mut(), last: std::ptr::null_mut(), end: std::ptr::null_mut() });
        if t.first.is_null() {
            return 0;
        }
        let mut p = t.last;
        while p > t.first {
            p = p.sub(1);
            if *p != 0 {
                let f: Init = std::mem::transmute(*p);
                f();
            }
        }
        libc::free(t.first.cast());
    }
    0
}

static ABORT_BEHAVIOR: AtomicU32 = AtomicU32::new(0x3);

unsafe extern "win64" fn abort() -> ! {
    // SAFETY: as `raise`; a handler that returns falls through to the end.
    unsafe { raise(SIGABRT) };
    super::stdio::write_stderr(b"\nabort() has been called\n");
    tracing::error!("the title called abort()");
    end(3)
}

unsafe extern "win64" fn _set_abort_behavior(flags: u32, mask: u32) -> u32 {
    let old = ABORT_BEHAVIOR.load(Ordering::Relaxed);
    ABORT_BEHAVIOR.store((old & !mask) | (flags & mask), Ordering::Relaxed);
    old
}

unsafe extern "win64" fn system(command: *const c_char) -> i32 {
    if command.is_null() {
        return 0; // no command processor
    }
    set_errno(ENOENT);
    -1
}

unsafe extern "win64" fn _getpid() -> i32 {
    std::process::id() as i32
}

fn assert_failed(message: &str, file: &str, line: u32) -> ! {
    let text = format!("Assertion failed: {message}, file {file}, line {line}\n");
    super::stdio::write_stderr(text.as_bytes());
    tracing::error!("{}", text.trim_end());
    // SAFETY: as `abort`.
    unsafe { abort() }
}

unsafe extern "win64" fn _assert(message: *const c_char, file: *const c_char, line: u32) -> ! {
    // SAFETY: the title's strings.
    let (m, f) = unsafe { (narrow(message), narrow(file)) };
    assert_failed(&m, &f, line)
}

unsafe extern "win64" fn _wassert(message: *const u16, file: *const u16, line: u32) -> ! {
    // SAFETY: the title's strings.
    let (m, f) = unsafe { (wide(message), wide(file)) };
    assert_failed(&m, &f, line)
}

// --- threads ------------------------------------------------------------------------

/// `_beginthreadex`: `CreateThread` with errno.
unsafe extern "win64" fn _beginthreadex(
    _security: usize,
    stack_size: u32,
    start: usize,
    parameter: usize,
    flags: u32,
    id_out: *mut u32,
) -> usize {
    if start == 0 {
        invalid_parameter("start_address");
        set_errno(EINVAL);
        return 0;
    }
    match crate::kernel32::create_thread(stack_size as usize, start, parameter, flags, false) {
        Some((handle, id)) => {
            if !id_out.is_null() {
                // SAFETY: the caller's out parameter.
                unsafe { *id_out = id };
            }
            handle
        }
        None => {
            set_errno(super::errno::EAGAIN);
            0
        }
    }
}

/// `_beginthread`: its handle closes itself when the thread ends, and
/// failure is -1.
unsafe extern "win64" fn _beginthread(start: usize, stack_size: u32, parameter: usize) -> usize {
    if start == 0 {
        invalid_parameter("start_address");
        set_errno(EINVAL);
        return usize::MAX;
    }
    match crate::kernel32::create_thread(stack_size as usize, start, parameter, 0, true) {
        Some((handle, _)) => handle,
        None => {
            set_errno(super::errno::EAGAIN);
            usize::MAX
        }
    }
}

unsafe extern "win64" fn _endthreadex(code: u32) -> ! {
    crate::kernel32::exit_thread(code)
}

unsafe extern "win64" fn _endthread() -> ! {
    crate::kernel32::exit_thread(0)
}

// --- errno and the invalid-parameter handler ------------------------------------

unsafe extern "win64" fn _errno() -> *mut i32 {
    errno_location()
}

unsafe extern "win64" fn __doserrno() -> *mut u32 {
    doserrno_location()
}

unsafe extern "win64" fn _get_errno(out: *mut i32) -> i32 {
    if out.is_null() {
        return EINVAL;
    }
    // SAFETY: the title's out parameter.
    unsafe { *out = get_errno() };
    0
}

unsafe extern "win64" fn _set_errno(e: i32) -> i32 {
    set_errno(e);
    0
}

unsafe extern "win64" fn _get_doserrno(out: *mut u32) -> i32 {
    if out.is_null() {
        return EINVAL;
    }
    // SAFETY: the title's out parameter; ours.
    unsafe { *out = *doserrno_location() };
    0
}

unsafe extern "win64" fn _set_doserrno(e: u32) -> i32 {
    // SAFETY: this thread's.
    unsafe { *doserrno_location() = e };
    0
}

unsafe extern "win64" fn _set_invalid_parameter_handler(h: usize) -> usize {
    INVALID_PARAMETER.swap(h, Ordering::AcqRel)
}

unsafe extern "win64" fn _get_invalid_parameter_handler() -> usize {
    INVALID_PARAMETER.load(Ordering::Acquire)
}

unsafe extern "win64" fn _set_thread_local_invalid_parameter_handler(h: usize) -> usize {
    THREAD_INVALID_PARAMETER.with(|c| c.replace(h))
}

unsafe extern "win64" fn _get_thread_local_invalid_parameter_handler() -> usize {
    THREAD_INVALID_PARAMETER.with(Cell::get)
}

unsafe extern "win64" fn _invalid_parameter_noinfo() {
    invalid_parameter("the title");
}

unsafe extern "win64" fn _invalid_parameter_noinfo_noreturn() -> ! {
    invalid_parameter("the title");
    tracing::error!("the title reported an invalid parameter it cannot continue past");
    end(0xc000_0417_u32 as i32) // STATUS_INVALID_CRUNTIME_PARAMETER
}

unsafe extern "win64" fn _invalid_parameter(_e: *const u16, _f: *const u16, _file: *const u16, _line: u32, _r: usize) {
    invalid_parameter("the title");
}

unsafe extern "win64" fn _invoke_watson(_e: *const u16, _f: *const u16, _file: *const u16, _line: u32, _r: usize) -> ! {
    tracing::error!("the title invoked Watson (a fatal C runtime error)");
    end(0xc000_0409_u32 as i32) // STATUS_STACK_BUFFER_OVERRUN, as Windows reports it
}

// --- floating point ---------------------------------------------------------------

fn get_mxcsr() -> u32 {
    let mut v: u32 = 0;
    // SAFETY: stores MXCSR in a local.
    unsafe { core::arch::asm!("stmxcsr [{}]", in(reg) &mut v, options(nostack, preserves_flags)) };
    v
}

fn set_mxcsr(v: u32) {
    // SAFETY: loads a valid MXCSR (reserved bits clear).
    unsafe { core::arch::asm!("ldmxcsr [{}]", in(reg) &v, options(nostack, preserves_flags)) };
}

/// `_MCW_*` and `_EM_*`/`_RC_*`/`_DN_*` (the abstract control word).
mod cw {
    pub const EM_INEXACT: u32 = 0x1;
    pub const EM_UNDERFLOW: u32 = 0x2;
    pub const EM_OVERFLOW: u32 = 0x4;
    pub const EM_ZERODIVIDE: u32 = 0x8;
    pub const EM_INVALID: u32 = 0x10;
    pub const EM_DENORMAL: u32 = 0x8_0000;
    pub const MCW_EM: u32 = 0x8_001f;
    pub const MCW_RC: u32 = 0x300;
    pub const MCW_DN: u32 = 0x0300_0000;
}

/// Exception mask bits: (control word, MXCSR mask, MXCSR flag, status word).
const EXCEPTIONS: [(u32, u32, u32, u32); 6] = [
    (cw::EM_INVALID, 0x80, 0x01, 0x10),
    (cw::EM_DENORMAL, 0x100, 0x02, 0x8_0000),
    (cw::EM_ZERODIVIDE, 0x200, 0x04, 0x08),
    (cw::EM_OVERFLOW, 0x400, 0x08, 0x04),
    (cw::EM_UNDERFLOW, 0x800, 0x10, 0x02),
    (cw::EM_INEXACT, 0x1000, 0x20, 0x01),
];

fn control_word(m: u32) -> u32 {
    let mut c = 0;
    for &(bit, mask, _, _) in &EXCEPTIONS {
        if m & mask != 0 {
            c |= bit;
        }
    }
    c |= [0x000, 0x100, 0x200, 0x300][((m >> 13) & 3) as usize];
    c |= match (m & 0x8000 != 0, m & 0x40 != 0) {
        (true, true) => 0x0100_0000,
        (false, true) => 0x0200_0000,
        (true, false) => 0x0300_0000,
        (false, false) => 0,
    };
    c
}

fn mxcsr_for(c: u32, old: u32) -> u32 {
    let mut m = old & 0x3f; // keep the status flags
    for &(bit, mask, _, _) in &EXCEPTIONS {
        if c & bit != 0 {
            m |= mask;
        }
    }
    m |= ((c & cw::MCW_RC) >> 8) << 13;
    m |= match c & cw::MCW_DN {
        0x0100_0000 => 0x8040,
        0x0200_0000 => 0x0040,
        0x0300_0000 => 0x8000,
        _ => 0,
    };
    m
}

fn status_word(m: u32) -> u32 {
    EXCEPTIONS.iter().filter(|e| m & e.2 != 0).fold(0, |s, e| s | e.3)
}

fn flags_for(status: u32) -> u32 {
    EXCEPTIONS.iter().filter(|e| status & e.3 != 0).fold(0, |s, e| s | e.2)
}

fn update_control(new: u32, mask: u32) -> u32 {
    let m = get_mxcsr();
    let old = control_word(m);
    let mask = mask & (cw::MCW_EM | cw::MCW_RC | cw::MCW_DN);
    if mask == 0 {
        return old;
    }
    let c = (old & !mask) | (new & mask);
    set_mxcsr(mxcsr_for(c, m));
    c
}

unsafe extern "win64" fn _control87(new: u32, mask: u32) -> u32 {
    update_control(new, mask)
}

unsafe extern "win64" fn _controlfp(new: u32, mask: u32) -> u32 {
    update_control(new, mask & !cw::EM_DENORMAL)
}

unsafe extern "win64" fn _controlfp_s(current: *mut u32, new: u32, mask: u32) -> i32 {
    let c = update_control(new, mask & !cw::EM_DENORMAL);
    if !current.is_null() {
        // SAFETY: the title's out parameter.
        unsafe { *current = c };
    }
    0
}

unsafe extern "win64" fn _set_controlfp(new: u32, mask: u32) {
    update_control(new, mask & !cw::EM_DENORMAL);
}

unsafe extern "win64" fn __control87_2(new: u32, mask: u32, x87: *mut u32, sse: *mut u32) -> i32 {
    let c = update_control(new, mask);
    // SAFETY: the title's out parameters.
    unsafe {
        if !x87.is_null() {
            *x87 = c;
        }
        if !sse.is_null() {
            *sse = c;
        }
    }
    1
}

unsafe extern "win64" fn _clearfp() -> u32 {
    let m = get_mxcsr();
    set_mxcsr(m & !0x3f);
    status_word(m)
}

unsafe extern "win64" fn _statusfp() -> u32 {
    status_word(get_mxcsr())
}

unsafe extern "win64" fn _statusfp2(x87: *mut u32, sse: *mut u32) {
    let s = status_word(get_mxcsr());
    // SAFETY: the title's out parameters.
    unsafe {
        if !x87.is_null() {
            *x87 = 0;
        }
        if !sse.is_null() {
            *sse = s;
        }
    }
}

unsafe extern "win64" fn _fpreset() {
    set_mxcsr(0x1f80);
}

unsafe extern "win64" fn _set_FMA3_enable(_flag: i32) -> i32 {
    0
}

unsafe extern "win64" fn _get_FMA3_enable() -> i32 {
    0
}

/// `fenv_t`: the abstract control word and status.
#[repr(C)]
#[derive(Clone, Copy)]
struct FenvT {
    ctl: u32,
    stat: u32,
}

/// `FE_DFL_ENV` (`&_Fenv1`): everything masked, rounding to nearest.
static FENV1: FenvT = FenvT { ctl: cw::MCW_EM, stat: 0 };

const FE_ALL_EXCEPT: u32 = 0x1f;

unsafe extern "win64" fn fegetround() -> i32 {
    (control_word(get_mxcsr()) & cw::MCW_RC) as i32
}

unsafe extern "win64" fn fesetround(round: i32) -> i32 {
    if round as u32 & !cw::MCW_RC != 0 {
        return 1;
    }
    update_control(round as u32, cw::MCW_RC);
    0
}

unsafe extern "win64" fn feclearexcept(e: i32) -> i32 {
    let m = get_mxcsr();
    set_mxcsr(m & !flags_for(e as u32 & FE_ALL_EXCEPT));
    0
}

unsafe extern "win64" fn fetestexcept(e: i32) -> i32 {
    (status_word(get_mxcsr()) & e as u32 & FE_ALL_EXCEPT) as i32
}

unsafe extern "win64" fn feraiseexcept(e: i32) -> i32 {
    let m = get_mxcsr();
    set_mxcsr(m | flags_for(e as u32 & FE_ALL_EXCEPT));
    0
}

unsafe extern "win64" fn fegetenv(env: *mut FenvT) -> i32 {
    if env.is_null() {
        return 1;
    }
    let m = get_mxcsr();
    // SAFETY: the title's struct.
    unsafe { *env = FenvT { ctl: control_word(m), stat: status_word(m) } };
    0
}

unsafe extern "win64" fn fesetenv(env: *const FenvT) -> i32 {
    if env.is_null() {
        return 1;
    }
    // SAFETY: the title's struct.
    let e = unsafe { *env };
    set_mxcsr((mxcsr_for(e.ctl, 0) & !0x3f) | flags_for(e.stat));
    0
}

unsafe extern "win64" fn feholdexcept(env: *mut FenvT) -> i32 {
    // SAFETY: as `fegetenv`.
    if unsafe { fegetenv(env) } != 0 {
        return 1;
    }
    let m = get_mxcsr();
    set_mxcsr((m & !0x3f) | 0x1f80);
    0
}

unsafe extern "win64" fn feupdateenv(env: *const FenvT) -> i32 {
    let raised = get_mxcsr() & 0x3f;
    // SAFETY: as `fesetenv`.
    if unsafe { fesetenv(env) } != 0 {
        return 1;
    }
    set_mxcsr(get_mxcsr() | raised);
    0
}

unsafe extern "win64" fn fegetexceptflag(flag: *mut u32, e: i32) -> i32 {
    if flag.is_null() {
        return 1;
    }
    // SAFETY: the title's out parameter.
    unsafe { *flag = status_word(get_mxcsr()) & e as u32 & FE_ALL_EXCEPT };
    0
}

unsafe extern "win64" fn fesetexceptflag(flag: *const u32, e: i32) -> i32 {
    if flag.is_null() {
        return 1;
    }
    let e = e as u32 & FE_ALL_EXCEPT;
    let m = get_mxcsr() & !flags_for(e);
    // SAFETY: the title's flags.
    set_mxcsr(m | flags_for(unsafe { *flag } & e));
    0
}

// --- signals ----------------------------------------------------------------------

const SIGINT: i32 = 2;
const SIGILL: i32 = 4;
const SIGABRT_COMPAT: i32 = 6;
const SIGFPE: i32 = 8;
const SIGSEGV: i32 = 11;
const SIGTERM: i32 = 15;
const SIGBREAK: i32 = 21;
const SIGABRT: i32 = 22;

const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;
const SIG_ERR: usize = usize::MAX;

static HANDLERS: [AtomicUsize; 23] = [const { AtomicUsize::new(SIG_DFL) }; 23];

fn slot(sig: i32) -> Option<&'static AtomicUsize> {
    let sig = if sig == SIGABRT_COMPAT { SIGABRT } else { sig };
    matches!(sig, SIGINT | SIGILL | SIGFPE | SIGSEGV | SIGTERM | SIGBREAK | SIGABRT).then(|| &HANDLERS[sig as usize])
}

unsafe extern "win64" fn signal(sig: i32, handler: usize) -> usize {
    match slot(sig) {
        Some(s) => s.swap(handler, Ordering::AcqRel),
        None => {
            set_errno(EINVAL);
            SIG_ERR
        }
    }
}

unsafe extern "win64" fn raise(sig: i32) -> i32 {
    let Some(s) = slot(sig) else {
        set_errno(EINVAL);
        return -1;
    };
    match s.load(Ordering::Acquire) {
        SIG_IGN => 0,
        SIG_DFL => {
            if sig != SIGABRT && sig != SIGABRT_COMPAT {
                end(3);
            }
            0
        }
        h => {
            // Windows puts the default back before calling the handler
            // (except for SIGFPE's).
            if sig != SIGFPE {
                s.store(SIG_DFL, Ordering::Release);
            }
            // SAFETY: a handler the title set.
            unsafe {
                let f: unsafe extern "win64" fn(i32) = std::mem::transmute(h);
                f(sig);
            }
            0
        }
    }
}

/// `_seh_filter_exe`: the start-up code's exception filter. An exception
/// the title asked `signal` for is delivered there.
unsafe extern "win64" fn _seh_filter_exe(code: u32, _pointers: *mut c_void) -> i32 {
    let sig = match code {
        exception::STATUS_ACCESS_VIOLATION => SIGSEGV,
        exception::STATUS_ILLEGAL_INSTRUCTION | exception::STATUS_PRIVILEGED_INSTRUCTION => SIGILL,
        exception::STATUS_FLOAT_DENORMAL_OPERAND
        | exception::STATUS_FLOAT_DIVIDE_BY_ZERO
        | exception::STATUS_FLOAT_INEXACT_RESULT
        | exception::STATUS_FLOAT_INVALID_OPERATION
        | exception::STATUS_FLOAT_OVERFLOW
        | exception::STATUS_FLOAT_UNDERFLOW => SIGFPE,
        _ => return exception::EXCEPTION_CONTINUE_SEARCH,
    };
    match HANDLERS[sig as usize].load(Ordering::Acquire) {
        SIG_DFL => exception::EXCEPTION_CONTINUE_SEARCH,
        SIG_IGN => exception::EXCEPTION_CONTINUE_EXECUTION,
        _ => {
            // SAFETY: as `raise`.
            unsafe { raise(sig) };
            exception::EXCEPTION_CONTINUE_EXECUTION
        }
    }
}

// --- sorting and searching ----------------------------------------------------------

type Compare = unsafe extern "win64" fn(*const c_void, *const c_void) -> i32;
type CompareS = unsafe extern "win64" fn(*mut c_void, *const c_void, *const c_void) -> i32;

/// Sorts `n` elements of `size` bytes with `less_or_equal(a, b)` (a stable
/// merge sort of indices: never fails, whatever the comparator does).
unsafe fn sort(base: *mut u8, n: usize, size: usize, cmp: &dyn Fn(*const u8, *const u8) -> i32) {
    if n < 2 || size == 0 {
        return;
    }
    let mut idx: Vec<usize> = (0..n).collect();
    let mut tmp = vec![0usize; n];
    let mut width = 1;
    while width < n {
        let mut lo = 0;
        while lo < n {
            let mid = (lo + width).min(n);
            let hi = (lo + 2 * width).min(n);
            let (mut i, mut j, mut k) = (lo, mid, lo);
            while i < mid && j < hi {
                // SAFETY: both indices are elements of the array.
                let take_left = unsafe { cmp(base.add(idx[i] * size), base.add(idx[j] * size)) } <= 0;
                if take_left {
                    tmp[k] = idx[i];
                    i += 1;
                } else {
                    tmp[k] = idx[j];
                    j += 1;
                }
                k += 1;
            }
            tmp[k..k + mid - i].copy_from_slice(&idx[i..mid]);
            k += mid - i;
            tmp[k..k + hi - j].copy_from_slice(&idx[j..hi]);
            lo = hi;
        }
        std::mem::swap(&mut idx, &mut tmp);
        width *= 2;
    }
    let mut sorted = vec![0u8; n * size];
    for (dst, &src) in idx.iter().enumerate() {
        // SAFETY: element `src` of the array into slot `dst` of the copy.
        unsafe { std::ptr::copy_nonoverlapping(base.add(src * size), sorted.as_mut_ptr().add(dst * size), size) };
    }
    // SAFETY: the array is `n * size` bytes.
    unsafe { std::ptr::copy_nonoverlapping(sorted.as_ptr(), base, n * size) };
}

unsafe extern "win64" fn qsort(base: *mut c_void, n: usize, size: usize, cmp: Compare) {
    // SAFETY: the title's array and comparator.
    unsafe { sort(base.cast(), n, size, &|a, b| cmp(a.cast(), b.cast())) }
}

unsafe extern "win64" fn qsort_s(base: *mut c_void, n: usize, size: usize, cmp: CompareS, context: *mut c_void) {
    // SAFETY: the title's array, comparator and context.
    unsafe { sort(base.cast(), n, size, &|a, b| cmp(context, a.cast(), b.cast())) }
}

unsafe fn search(key: *const c_void, base: *const c_void, n: usize, size: usize, cmp: &dyn Fn(*const c_void, *const c_void) -> i32) -> *mut c_void {
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        // SAFETY: an element of the title's array.
        let at = unsafe { base.cast::<u8>().add(mid * size) }.cast::<c_void>();
        match cmp(key, at) {
            0 => return at.cast_mut(),
            r if r < 0 => hi = mid,
            _ => lo = mid + 1,
        }
    }
    std::ptr::null_mut()
}

unsafe extern "win64" fn bsearch(key: *const c_void, base: *const c_void, n: usize, size: usize, cmp: Compare) -> *mut c_void {
    // SAFETY: the title's key, array and comparator.
    unsafe { search(key, base, n, size, &|k, e| cmp(k, e)) }
}

unsafe extern "win64" fn bsearch_s(
    key: *const c_void,
    base: *const c_void,
    n: usize,
    size: usize,
    cmp: CompareS,
    context: *mut c_void,
) -> *mut c_void {
    // SAFETY: the title's key, array, comparator and context.
    unsafe { search(key, base, n, size, &|k, e| cmp(context, k, e)) }
}

unsafe extern "win64" fn _lfind(key: *const c_void, base: *const c_void, n: *const u32, size: u32, cmp: Compare) -> *mut c_void {
    if n.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: the title's count, array and comparator.
    unsafe {
        for i in 0..*n as usize {
            let at = base.cast::<u8>().add(i * size as usize).cast::<c_void>();
            if cmp(key, at) == 0 {
                return at.cast_mut();
            }
        }
    }
    std::ptr::null_mut()
}

thread_local! {
    static SEED: Cell<u32> = const { Cell::new(1) };
}

/// `rand`: Windows' own generator, per thread, so seeded runs repeat.
unsafe extern "win64" fn rand() -> i32 {
    SEED.with(|s| {
        let next = s.get().wrapping_mul(214_013).wrapping_add(2_531_011);
        s.set(next);
        ((next >> 16) & 0x7fff) as i32
    })
}

unsafe extern "win64" fn srand(seed: u32) {
    SEED.with(|s| s.set(seed));
}

unsafe extern "win64" fn rand_s(out: *mut u32) -> i32 {
    if out.is_null() {
        invalid_parameter("rand_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    let mut v = 0u32;
    // SAFETY: four bytes of a local.
    unsafe {
        if libc::getentropy((&raw mut v).cast(), 4) != 0 {
            return super::set_errno_from_host();
        }
        *out = v;
    }
    0
}

// --- the locale ---------------------------------------------------------------------

static C_LOCALE: &[u8] = b"C\0";
static C_LOCALE_WIDE: [u16; 2] = [b'C' as u16, 0];

unsafe extern "win64" fn setlocale(_category: i32, locale: *const c_char) -> *const c_char {
    if !locale.is_null() {
        // SAFETY: the title's string.
        let name = unsafe { narrow(locale) };
        if !(name.is_empty() || name == "C" || name.eq_ignore_ascii_case("POSIX")) {
            tracing::debug!("crt: setlocale({name:?}) stays in the C locale");
        }
    }
    C_LOCALE.as_ptr().cast()
}

unsafe extern "win64" fn _wsetlocale(_category: i32, _locale: *const u16) -> *const u16 {
    C_LOCALE_WIDE.as_ptr()
}

/// Windows' `struct lconv` for the C locale.
#[repr(C)]
struct Lconv {
    strings: [*const c_char; 10],
    chars: [u8; 8],
    wide: [*const u16; 8],
}

// SAFETY: points at immutable statics only.
unsafe impl Sync for Lconv {}
unsafe impl Send for Lconv {}

fn lconv() -> &'static Lconv {
    static L: OnceLock<Lconv> = OnceLock::new();
    static POINT: &[u8] = b".\0";
    static EMPTY: &[u8] = b"\0";
    static WPOINT: [u16; 2] = [b'.' as u16, 0];
    static WEMPTY: [u16; 1] = [0];
    L.get_or_init(|| {
        let e = EMPTY.as_ptr().cast::<c_char>();
        Lconv {
            strings: [POINT.as_ptr().cast(), e, e, e, e, e, e, e, e, e],
            chars: [127; 8],
            wide: [WPOINT.as_ptr(), WEMPTY.as_ptr(), WEMPTY.as_ptr(), WEMPTY.as_ptr(), WEMPTY.as_ptr(), WEMPTY.as_ptr(), WEMPTY.as_ptr(), WEMPTY.as_ptr()],
        }
    })
}

unsafe extern "win64" fn localeconv() -> *const Lconv {
    lconv()
}

/// A `_locale_t` to hand out: the C locale, whose contents nothing reads.
static LOCALE: [usize; 2] = [0, 0];

unsafe extern "win64" fn _create_locale(_category: i32, _name: *const c_char) -> *const usize {
    LOCALE.as_ptr()
}

unsafe extern "win64" fn _wcreate_locale(_category: i32, _name: *const u16) -> *const usize {
    LOCALE.as_ptr()
}

unsafe extern "win64" fn _get_current_locale() -> *const usize {
    LOCALE.as_ptr()
}

unsafe extern "win64" fn _free_locale(_locale: *const usize) {}

unsafe extern "win64" fn ___lc_codepage_func() -> u32 {
    65001
}

unsafe extern "win64" fn ___mb_cur_max_func() -> i32 {
    4
}

unsafe extern "win64" fn ___lc_locale_name_func() -> *const usize {
    static NAMES: [usize; 6] = [0; 6];
    NAMES.as_ptr()
}

unsafe extern "win64" fn _getmbcp() -> i32 {
    65001
}

unsafe extern "win64" fn _setmbcp(_cp: i32) -> i32 {
    0
}

unsafe extern "win64" fn isleadbyte(_c: i32) -> i32 {
    0 // UTF-8 is no DBCS code page
}

unsafe extern "win64" fn _lock_locales() {}

unsafe extern "win64" fn _unlock_locales() {}

// --- vcruntime's C parts --------------------------------------------------------------

static TERMINATE: AtomicUsize = AtomicUsize::new(0);
static PURECALL: AtomicUsize = AtomicUsize::new(0);

unsafe extern "win64" fn set_terminate(f: usize) -> usize {
    TERMINATE.swap(f, Ordering::AcqRel)
}

unsafe extern "win64" fn _get_terminate() -> usize {
    TERMINATE.load(Ordering::Acquire)
}

unsafe extern "win64" fn terminate() -> ! {
    let f = TERMINATE.load(Ordering::Acquire);
    if f != 0 {
        // SAFETY: the title's terminate handler.
        unsafe {
            let f: Init = std::mem::transmute(f);
            f();
        }
    }
    tracing::error!("the title called terminate()");
    // SAFETY: as `abort`.
    unsafe { abort() }
}

unsafe extern "win64" fn _set_purecall_handler(f: usize) -> usize {
    PURECALL.swap(f, Ordering::AcqRel)
}

unsafe extern "win64" fn _get_purecall_handler() -> usize {
    PURECALL.load(Ordering::Acquire)
}

unsafe extern "win64" fn _purecall() -> ! {
    let f = PURECALL.load(Ordering::Acquire);
    if f != 0 {
        // SAFETY: the title's handler.
        unsafe {
            let f: Init = std::mem::transmute(f);
            f();
        }
    }
    tracing::error!("the title called a pure virtual function");
    // SAFETY: as `abort`.
    unsafe { abort() }
}

/// `__std_exception_data`: `what()` and whether it is ours to free.
#[repr(C)]
struct ExceptionData {
    what: *const c_char,
    do_free: bool,
}

unsafe extern "win64" fn __std_exception_copy(from: *const ExceptionData, to: *mut ExceptionData) {
    // SAFETY: the title's exception objects.
    unsafe {
        let f = &*from;
        if f.do_free && !f.what.is_null() {
            let copy = heap_copy(units(f.what.cast::<u8>()));
            *to = ExceptionData { what: copy.cast(), do_free: !copy.is_null() };
        } else {
            *to = ExceptionData { what: f.what, do_free: false };
        }
    }
}

unsafe extern "win64" fn __std_exception_destroy(data: *mut ExceptionData) {
    // SAFETY: the title's exception object.
    unsafe {
        let d = &mut *data;
        if d.do_free {
            libc::free(d.what.cast_mut().cast());
        }
        *d = ExceptionData { what: std::ptr::null(), do_free: false };
    }
}

/// `__std_type_info_data`: the undecorated name (made on demand) and the
/// decorated one (`.?AVName@ns@@`).
#[repr(C)]
struct TypeInfoData {
    undecorated: AtomicPtr<c_char>,
    decorated: [c_char; 1],
}

unsafe extern "win64" fn __std_type_info_compare(a: *const TypeInfoData, b: *const TypeInfoData) -> i32 {
    if a == b {
        return 0;
    }
    // SAFETY: the title's type_info names (skipping the leading '.').
    unsafe {
        let (x, y) = (units((*a).decorated.as_ptr().add(1).cast::<u8>()), units((*b).decorated.as_ptr().add(1).cast::<u8>()));
        match x.cmp(y) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    }
}

unsafe extern "win64" fn __std_type_info_hash(data: *const TypeInfoData) -> usize {
    // FNV-1a over the decorated name, as the vcruntime does.
    // SAFETY: the title's type_info name.
    let name = unsafe { units((*data).decorated.as_ptr().add(1).cast::<u8>()) };
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in name {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h as usize
}

/// A decorated type name made readable (`class ns::Name`), for the plain
/// cases; anything else stays as it is.
fn undecorate(decorated: &str) -> String {
    let body = decorated.strip_prefix('.').unwrap_or(decorated);
    let (kind, rest) = if let Some(r) = body.strip_prefix("?AV") {
        ("class ", r)
    } else if let Some(r) = body.strip_prefix("?AU") {
        ("struct ", r)
    } else if let Some(r) = body.strip_prefix("?AW4") {
        ("enum ", r)
    } else {
        return body.to_string();
    };
    match rest.strip_suffix("@@") {
        Some(names) if !names.contains(['?', '$']) => {
            let parts: Vec<&str> = names.split('@').rev().collect();
            format!("{kind}{}", parts.join("::"))
        }
        _ => body.to_string(),
    }
}

unsafe extern "win64" fn __std_type_info_name(data: *mut TypeInfoData, _list: *mut c_void) -> *const c_char {
    // SAFETY: the title's type_info.
    unsafe {
        let existing = (*data).undecorated.load(Ordering::Acquire);
        if !existing.is_null() {
            return existing;
        }
        let decorated = narrow((*data).decorated.as_ptr());
        let name = heap_copy(undecorate(&decorated).as_bytes()).cast::<c_char>();
        match (*data).undecorated.compare_exchange(std::ptr::null_mut(), name, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => name,
            Err(other) => {
                libc::free(name.cast());
                other
            }
        }
    }
}

unsafe extern "win64" fn __std_type_info_destroy_list(_list: *mut c_void) {}

thread_local! {
    static CURRENT_EXCEPTION: Cell<usize> = const { Cell::new(0) };
    static CURRENT_CONTEXT: Cell<usize> = const { Cell::new(0) };
    static PROCESSING_THROW: Cell<i32> = const { Cell::new(0) };
}

unsafe extern "win64" fn __current_exception() -> *mut usize {
    CURRENT_EXCEPTION.with(Cell::as_ptr)
}

unsafe extern "win64" fn __current_exception_context() -> *mut usize {
    CURRENT_CONTEXT.with(Cell::as_ptr)
}

unsafe extern "win64" fn __processing_throw() -> *mut i32 {
    PROCESSING_THROW.with(Cell::as_ptr)
}

unsafe extern "win64" fn __uncaught_exception() -> bool {
    false
}

unsafe extern "win64" fn __uncaught_exceptions() -> i32 {
    0
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: __p___argc, __p___argv, __p___wargv, __p__acmdln, __p__wcmdln, __p__pgmptr, __p__wpgmptr, _get_pgmptr,
        _get_wpgmptr, _get_narrow_winmain_command_line, _get_wide_winmain_command_line, _configure_narrow_argv,
        _configure_wide_argv, _initialize_narrow_environment, _initialize_wide_environment, __p__environ,
        __p__wenviron, _get_initial_narrow_environment, _get_initial_wide_environment, getenv, _wgetenv, getenv_s,
        _wgetenv_s, _dupenv_s, _wdupenv_s, _putenv, _wputenv, _putenv_s, _wputenv_s);
    exports!(t: _initterm, _initterm_e, _set_app_type, __setusermatherr, _set_fmode, _get_fmode, __p__fmode,
        __p__commode, _set_new_mode, _query_new_mode, _configthreadlocale, _set_error_mode,
        __telemetry_main_invoke_trigger, __telemetry_main_return_trigger);
    exports!(t: atexit, _onexit, at_quick_exit, exit, _exit, quick_exit, _cexit, _c_exit,
        _register_thread_local_exe_atexit_callback, _initialize_onexit_table, _register_onexit_function,
        _execute_onexit_table, abort, _set_abort_behavior, system, _getpid, _assert, _wassert);
    exports!(t: _errno, __doserrno, _get_errno, _set_errno, _get_doserrno, _set_doserrno,
        _set_invalid_parameter_handler, _get_invalid_parameter_handler, _set_thread_local_invalid_parameter_handler,
        _get_thread_local_invalid_parameter_handler, _invalid_parameter_noinfo, _invalid_parameter_noinfo_noreturn,
        _invalid_parameter, _invoke_watson);
    exports!(t: _control87, _controlfp, _controlfp_s, _set_controlfp, __control87_2, _clearfp, _statusfp, _statusfp2,
        _fpreset, _set_FMA3_enable, _get_FMA3_enable, fegetround, fesetround, feclearexcept, fetestexcept,
        feraiseexcept, fegetenv, fesetenv, feholdexcept, feupdateenv, fegetexceptflag, fesetexceptflag);
    exports!(t: _beginthreadex, _beginthread, _endthreadex, _endthread);
    exports!(t: signal, raise, _seh_filter_exe, qsort, qsort_s, bsearch, bsearch_s, _lfind, rand, srand, rand_s);
    exports!(t: setlocale, _wsetlocale, localeconv, _create_locale, _wcreate_locale, _get_current_locale,
        _free_locale, ___lc_codepage_func, ___mb_cur_max_func, ___lc_locale_name_func, _getmbcp, _setmbcp,
        isleadbyte, _lock_locales, _unlock_locales);
    exports!(t: set_terminate, _get_terminate, terminate, _set_purecall_handler, _get_purecall_handler, _purecall,
        __std_exception_copy, __std_exception_destroy, __std_type_info_compare, __std_type_info_hash,
        __std_type_info_name, __std_type_info_destroy_list, __current_exception, __current_exception_context,
        __processing_throw, __uncaught_exception, __uncaught_exceptions);
    let named: &[(&'static str, usize)] = &[
        // Data: the address is what the title's import holds.
        ("_Fenv1", &raw const FENV1 as usize),
        // Exception handling and jumps, from `exception`.
        ("__C_specific_handler", exception::c_specific_handler as *const () as usize),
        ("__C_specific_handler_noexcept", exception::c_specific_handler as *const () as usize),
        ("_local_unwind", exception::local_unwind as *const () as usize),
        ("_setjmp", exception::setjmp as *const () as usize),
        ("_setjmpex", exception::setjmp as *const () as usize),
        ("__intrinsic_setjmp", exception::setjmp as *const () as usize),
        ("__intrinsic_setjmpex", exception::setjmp as *const () as usize),
        ("longjmp", exception::longjmp as *const () as usize),
        // Other names for the same functions.
        ("_crt_atexit", atexit as *const () as usize),
        ("_crt_at_quick_exit", at_quick_exit as *const () as usize),
        ("_Exit", _exit as *const () as usize),
        ("__std_terminate", terminate as *const () as usize),
        ("?terminate@@YAXXZ", terminate as *const () as usize),
        ("_seh_filter_dll", _seh_filter_exe as *const () as usize),
        ("_isleadbyte_l", isleadbyte as *const () as usize),
        ("___lc_collate_cp_func", ___lc_codepage_func as *const () as usize),
        ("_localeconv_l", localeconv as *const () as usize),
    ];
    t.extend(named.iter().copied());
}
