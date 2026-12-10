//! The title's C runtime, without Windows.
//!
//! On Windows a title's imports from `ucrtbase.dll` (directly, or through
//! the `api-ms-win-crt-*` API sets that forward to it) and the C parts of
//! `vcruntime140.dll` bind to the host's own DLLs. Natively nothing provides
//! them, so this module does: every function is an `extern "win64"` one the
//! title's code calls with its own convention, built on the host's libc or
//! written here where Windows and POSIX differ.
//!
//! Where they differ, Windows wins: `long` is 32 bits, `wchar_t` is 16 bits
//! (UTF-16), `errno` values are Windows' own (`_errno`), the `printf` and
//! `scanf` engines read Windows `va_list`s and know `%I64d` and `%ls`, the
//! `stat` and `tm` structures have Windows' layout, `FILE` text mode turns
//! `\r\n` into `\n` on reading. Multibyte strings are UTF-8 (the code page
//! the title is given is 65001).
//!
//! What a title calls that is not here (C++ exceptions, RTTI casts, the C++
//! library in `msvcp140.dll`, `_beginthreadex`) is listed in
//! `docs/native-macos.md`.
//!
//! [`bind`] resolves an import; [`set_path_mapper`], [`set_command_line`]
//! and [`set_exit_handler`] are Mac-Loader's hooks into it.

// The functions keep the names the title imports them by.
#![allow(non_snake_case)]

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use mac_loader_pe::ImportSymbol;

mod convert;
mod format;
mod math;
mod memory;
mod runtime;
mod scan;
mod stdio;
mod string;
mod time;

pub use runtime::{set_command_line, set_exit_handler};
pub use stdio::set_path_mapper;

// Shared with `kernel32`, which keeps the same process state.
pub(crate) use runtime::{command_line, env_all, env_get, env_set, exit_process, program};
pub(crate) use stdio::{flush_all, host_path};
pub(crate) use string::{narrow, to_lower_wide, to_upper_wide, units, utf8_to_utf16, utf16_to_utf8, wide, wide_class};

/// Adds functions to an export table under their own names.
macro_rules! exports {
    ($table:ident: $($name:ident),* $(,)?) => {
        $( $table.insert(stringify!($name), $name as *const () as usize); )*
    };
}
pub(crate) use exports;

type Table = HashMap<&'static str, usize>;

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = Table::new();
        convert::exports(&mut t);
        format::exports(&mut t);
        math::exports(&mut t);
        memory::exports(&mut t);
        runtime::exports(&mut t);
        scan::exports(&mut t);
        stdio::exports(&mut t);
        string::exports(&mut t);
        time::exports(&mut t);
        t
    })
}

/// Whether imports from `dll` are the C runtime's.
pub fn is_crt_dll(dll: &str) -> bool {
    let dll = dll.to_ascii_lowercase();
    let dll = dll.strip_suffix(".dll").unwrap_or(&dll);
    dll == "ucrtbase"
        || dll == "ucrtbased"
        || dll == "msvcrt"
        || dll.starts_with("api-ms-win-crt-")
        || dll.starts_with("vcruntime140")
}

/// The address of the C runtime's function `name`, whichever of its DLLs
/// the title imports it from.
pub fn resolve(name: &str) -> Option<usize> {
    table().get(name).copied()
}

/// Binds an import of the title's: `Some` for a C runtime function this
/// module has, `None` for another DLL's or one it does not have.
pub fn bind(dll: &str, symbol: &ImportSymbol) -> Option<usize> {
    match symbol {
        ImportSymbol::Name { name, .. } if is_crt_dll(dll) => resolve(name),
        _ => None,
    }
}

/// Every function name this module provides, sorted.
pub fn names() -> Vec<&'static str> {
    let mut names: Vec<_> = table().keys().copied().collect();
    names.sort_unstable();
    names
}

// --- errno ------------------------------------------------------------------

/// Windows' `errno` values (`errno.h`), which are not POSIX's.
pub mod errno {
    pub const EPERM: i32 = 1;
    pub const ENOENT: i32 = 2;
    pub const ESRCH: i32 = 3;
    pub const EINTR: i32 = 4;
    pub const EIO: i32 = 5;
    pub const ENXIO: i32 = 6;
    pub const E2BIG: i32 = 7;
    pub const ENOEXEC: i32 = 8;
    pub const EBADF: i32 = 9;
    pub const ECHILD: i32 = 10;
    pub const EAGAIN: i32 = 11;
    pub const ENOMEM: i32 = 12;
    pub const EACCES: i32 = 13;
    pub const EFAULT: i32 = 14;
    pub const EBUSY: i32 = 16;
    pub const EEXIST: i32 = 17;
    pub const EXDEV: i32 = 18;
    pub const ENODEV: i32 = 19;
    pub const ENOTDIR: i32 = 20;
    pub const EISDIR: i32 = 21;
    pub const EINVAL: i32 = 22;
    pub const ENFILE: i32 = 23;
    pub const EMFILE: i32 = 24;
    pub const ENOTTY: i32 = 25;
    pub const EFBIG: i32 = 27;
    pub const ENOSPC: i32 = 28;
    pub const ESPIPE: i32 = 29;
    pub const EROFS: i32 = 30;
    pub const EMLINK: i32 = 31;
    pub const EPIPE: i32 = 32;
    pub const EDOM: i32 = 33;
    pub const ERANGE: i32 = 34;
    pub const EDEADLK: i32 = 36;
    pub const ENAMETOOLONG: i32 = 38;
    pub const ENOLCK: i32 = 39;
    pub const ENOSYS: i32 = 40;
    pub const ENOTEMPTY: i32 = 41;
    pub const EILSEQ: i32 = 42;
    pub const STRUNCATE: i32 = 80;
}

/// The Windows `errno` for a host one.
pub fn errno_from_host(e: i32) -> i32 {
    use errno::*;
    match e {
        libc::EPERM => EPERM,
        libc::ENOENT => ENOENT,
        libc::ESRCH => ESRCH,
        libc::EINTR => EINTR,
        libc::EIO => EIO,
        libc::ENXIO => ENXIO,
        libc::E2BIG => E2BIG,
        libc::ENOEXEC => ENOEXEC,
        libc::EBADF => EBADF,
        libc::ECHILD => ECHILD,
        libc::EAGAIN => EAGAIN,
        libc::ENOMEM => ENOMEM,
        libc::EACCES => EACCES,
        libc::EFAULT => EFAULT,
        libc::EBUSY => EBUSY,
        libc::EEXIST => EEXIST,
        libc::EXDEV => EXDEV,
        libc::ENODEV => ENODEV,
        libc::ENOTDIR => ENOTDIR,
        libc::EISDIR => EISDIR,
        libc::EINVAL => EINVAL,
        libc::ENFILE => ENFILE,
        libc::EMFILE => EMFILE,
        libc::ENOTTY => ENOTTY,
        libc::EFBIG => EFBIG,
        libc::ENOSPC => ENOSPC,
        libc::ESPIPE => ESPIPE,
        libc::EROFS => EROFS,
        libc::EMLINK => EMLINK,
        libc::EPIPE => EPIPE,
        libc::EDOM => EDOM,
        libc::ERANGE => ERANGE,
        libc::EDEADLK => EDEADLK,
        libc::ENAMETOOLONG => ENAMETOOLONG,
        libc::ENOLCK => ENOLCK,
        libc::ENOSYS => ENOSYS,
        libc::ENOTEMPTY => ENOTEMPTY,
        libc::EILSEQ => EILSEQ,
        _ => EINVAL,
    }
}

thread_local! {
    static ERRNO: Cell<i32> = const { Cell::new(0) };
    static DOSERRNO: Cell<u32> = const { Cell::new(0) };
}

/// Sets the title's `errno`.
pub(crate) fn set_errno(e: i32) {
    ERRNO.with(|c| c.set(e));
}

/// The title's `errno`.
pub(crate) fn get_errno() -> i32 {
    ERRNO.with(Cell::get)
}

/// Sets the title's `errno` from the host's, after a libc call failed;
/// returns the Windows value.
pub(crate) fn set_errno_from_host() -> i32 {
    let e = errno_from_host(std::io::Error::last_os_error().raw_os_error().unwrap_or(0));
    set_errno(e);
    e
}

fn errno_location() -> *mut i32 {
    ERRNO.with(Cell::as_ptr)
}

fn doserrno_location() -> *mut u32 {
    DOSERRNO.with(Cell::as_ptr)
}

// --- the invalid-parameter handler -----------------------------------------

/// `_invalid_parameter_handler`: `(expression, function, file, line, reserved)`.
type InvalidParameterHandler = extern "win64" fn(*const u16, *const u16, *const u16, u32, usize);

static INVALID_PARAMETER: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static THREAD_INVALID_PARAMETER: Cell<usize> = const { Cell::new(0) };
}

/// What the CRT does with a bad argument: the title's handler if it set
/// one; otherwise a warning, and the function fails with `EINVAL` (where
/// Windows' default would end the process).
pub(crate) fn invalid_parameter(function: &str) {
    let handler = match THREAD_INVALID_PARAMETER.with(Cell::get) {
        0 => INVALID_PARAMETER.load(Ordering::Acquire),
        h => h,
    };
    if handler != 0 {
        // SAFETY: the title set this as an `_invalid_parameter_handler`.
        let handler: InvalidParameterHandler = unsafe { std::mem::transmute(handler) };
        let null = std::ptr::null();
        handler(null, null, null, 0, 0);
    } else {
        tracing::warn!("crt: invalid parameter to {function}");
    }
}

#[cfg(test)]
mod tests;
