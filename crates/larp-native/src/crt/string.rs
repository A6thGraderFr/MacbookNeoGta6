//! Strings: the narrow and wide (UTF-16) string functions, character
//! classes, multibyte conversions (UTF-8) and `strerror`.
//!
//! Character classes and case are the C locale's: ASCII for narrow
//! characters, Unicode for wide ones (as the UCRT's C locale does).

use std::cell::Cell;
use std::ffi::c_char;
use std::sync::OnceLock;

use super::errno::{EILSEQ, EINVAL, ERANGE, STRUNCATE};
use super::{Table, exports, get_errno, invalid_parameter, set_errno};

/// `_TRUNCATE`: the count that asks the `_s` functions to truncate.
pub(crate) const TRUNCATE: usize = usize::MAX;

/// A string's code unit: `u8` (narrow) or `u16` (wide).
pub(crate) trait Unit: Copy + Eq + Ord + Default + std::fmt::Debug + 'static {
    const ZERO: Self;
    fn to_u32(self) -> u32;
    /// Truncates.
    fn from_u32(c: u32) -> Self;
}

impl Unit for u8 {
    const ZERO: u8 = 0;
    fn to_u32(self) -> u32 {
        u32::from(self)
    }
    fn from_u32(c: u32) -> u8 {
        c as u8
    }
}

impl Unit for u16 {
    const ZERO: u16 = 0;
    fn to_u32(self) -> u32 {
        u32::from(self)
    }
    fn from_u32(c: u32) -> u16 {
        c as u16
    }
}

/// The length of a NUL-terminated string.
///
/// # Safety
/// `s` is a NUL-terminated string.
pub(crate) unsafe fn len<T: Unit>(s: *const T) -> usize {
    let mut n = 0;
    // SAFETY: up to the NUL.
    while unsafe { *s.add(n) } != T::ZERO {
        n += 1;
    }
    n
}

/// A NUL-terminated string, without its NUL.
///
/// # Safety
/// As [`len`]; the string outlives the slice.
pub(crate) unsafe fn units<'a, T: Unit>(s: *const T) -> &'a [T] {
    // SAFETY: the caller's string.
    unsafe { std::slice::from_raw_parts(s, len(s)) }
}

/// A narrow string as Rust text (UTF-8, invalid bytes replaced).
///
/// # Safety
/// As [`len`].
pub(crate) unsafe fn narrow(s: *const c_char) -> String {
    // SAFETY: the caller's string.
    String::from_utf8_lossy(unsafe { units(s.cast::<u8>()) }).into_owned()
}

/// A wide string as Rust text (unpaired surrogates replaced).
///
/// # Safety
/// As [`len`].
pub(crate) unsafe fn wide(s: *const u16) -> String {
    // SAFETY: the caller's string.
    String::from_utf16_lossy(unsafe { units(s) })
}

/// Rust text as a NUL-terminated wide string.
pub(crate) fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A copy of `s` (NUL added) in the title's heap.
pub(crate) fn heap_copy<T: Unit>(s: &[T]) -> *mut T {
    let bytes = std::mem::size_of_val(s) + std::mem::size_of::<T>();
    // SAFETY: a fresh block of `bytes`, filled before it is returned.
    unsafe {
        let p = libc::malloc(bytes).cast::<T>();
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(s.as_ptr(), p, s.len());
            *p.add(s.len()) = T::ZERO;
        }
        p
    }
}

fn fold(c: u32) -> u32 {
    if (u32::from(b'A')..=u32::from(b'Z')).contains(&c) { c + 32 } else { c }
}

unsafe fn compare<T: Unit>(a: *const T, b: *const T, n: usize, fold_case: bool) -> i32 {
    for i in 0..n {
        // SAFETY: both strings, up to their NULs or `n`.
        let (x, y) = unsafe { ((*a.add(i)).to_u32(), (*b.add(i)).to_u32()) };
        let (x, y) = if fold_case { (fold(x), fold(y)) } else { (x, y) };
        if x != y {
            return if x < y { -1 } else { 1 };
        }
        if x == 0 {
            break;
        }
    }
    0
}

unsafe fn find<T: Unit>(s: *const T, c: T) -> *mut T {
    let mut p = s;
    loop {
        // SAFETY: up to and including the NUL.
        let u = unsafe { *p };
        if u == c {
            return p.cast_mut();
        }
        if u == T::ZERO {
            return std::ptr::null_mut();
        }
        // SAFETY: still inside the string.
        p = unsafe { p.add(1) };
    }
}

unsafe fn find_last<T: Unit>(s: *const T, c: T) -> *mut T {
    let mut last = std::ptr::null_mut();
    let mut p = s;
    loop {
        // SAFETY: up to and including the NUL.
        let u = unsafe { *p };
        if u == c {
            last = p.cast_mut();
        }
        if u == T::ZERO {
            return last;
        }
        // SAFETY: still inside the string.
        p = unsafe { p.add(1) };
    }
}

unsafe fn find_str<T: Unit>(hay: *const T, needle: *const T) -> *mut T {
    // SAFETY: the title's strings.
    let (h, n) = unsafe { (units(hay), units(needle)) };
    if n.is_empty() {
        return hay.cast_mut();
    }
    match h.windows(n.len()).position(|w| w == n) {
        // SAFETY: inside `hay`.
        Some(i) => unsafe { hay.add(i).cast_mut() },
        None => std::ptr::null_mut(),
    }
}

unsafe fn span<T: Unit>(s: *const T, set: *const T, inside: bool) -> usize {
    // SAFETY: the title's strings.
    let (s, set) = unsafe { (units(s), units(set)) };
    s.iter().position(|c| set.contains(c) != inside).unwrap_or(s.len())
}

unsafe fn copy<T: Unit>(dest: *mut T, src: *const T) -> *mut T {
    // SAFETY: `dest` holds `src` and its NUL.
    unsafe { std::ptr::copy(src, dest, len(src) + 1) };
    dest
}

unsafe fn copy_n<T: Unit>(dest: *mut T, src: *const T, n: usize) -> *mut T {
    let mut i = 0;
    // SAFETY: `dest` holds `n` units; `src` is read up to its NUL.
    unsafe {
        while i < n && *src.add(i) != T::ZERO {
            *dest.add(i) = *src.add(i);
            i += 1;
        }
        while i < n {
            *dest.add(i) = T::ZERO;
            i += 1;
        }
    }
    dest
}

unsafe fn append<T: Unit>(dest: *mut T, src: *const T, n: usize) -> *mut T {
    // SAFETY: `dest` has room for what is appended and a NUL.
    unsafe {
        let end = dest.add(len(dest));
        let mut i = 0;
        while i < n && *src.add(i) != T::ZERO {
            *end.add(i) = *src.add(i);
            i += 1;
        }
        *end.add(i) = T::ZERO;
    }
    dest
}

/// `strcpy_s`, `strncpy_s` (with `count`) and their wide twins.
unsafe fn copy_s<T: Unit>(dest: *mut T, size: usize, src: *const T, count: Option<usize>, name: &str) -> i32 {
    if dest.is_null() || size == 0 {
        invalid_parameter(name);
        set_errno(EINVAL);
        return EINVAL;
    }
    if src.is_null() {
        // SAFETY: `dest` holds at least one unit.
        unsafe { *dest = T::ZERO };
        invalid_parameter(name);
        set_errno(EINVAL);
        return EINVAL;
    }
    let mut n = 0;
    // SAFETY: `src` up to its NUL (or `count`); `dest` holds `size` units.
    unsafe {
        let limit = count.unwrap_or(usize::MAX);
        while n < limit && *src.add(n) != T::ZERO {
            n += 1;
        }
        if n < size {
            std::ptr::copy(src, dest, n);
            *dest.add(n) = T::ZERO;
            return 0;
        }
        if count == Some(TRUNCATE) {
            std::ptr::copy(src, dest, size - 1);
            *dest.add(size - 1) = T::ZERO;
            return STRUNCATE;
        }
        *dest = T::ZERO;
    }
    invalid_parameter(name);
    set_errno(ERANGE);
    ERANGE
}

/// `strcat_s`, `strncat_s` (with `count`) and their wide twins.
unsafe fn append_s<T: Unit>(dest: *mut T, size: usize, src: *const T, count: Option<usize>, name: &str) -> i32 {
    if dest.is_null() || size == 0 {
        invalid_parameter(name);
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: `dest` holds `size` units.
    let used = unsafe { (0..size).find(|&i| *dest.add(i) == T::ZERO) };
    let Some(used) = used else {
        invalid_parameter(name);
        set_errno(EINVAL);
        return EINVAL;
    };
    if src.is_null() {
        // SAFETY: as above.
        unsafe { *dest = T::ZERO };
        invalid_parameter(name);
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the rest of `dest` from its NUL; as `copy_s` there.
    let e = unsafe { copy_s(dest.add(used), size - used, src, count, name) };
    if e == ERANGE {
        // SAFETY: as above.
        unsafe { *dest = T::ZERO };
    }
    e
}

thread_local! {
    static TOKEN: Cell<usize> = const { Cell::new(0) };
}

/// `strtok_s` and `wcstok`: the next token of `s` (or of `*context`).
unsafe fn token<T: Unit>(s: *mut T, delims: *const T, context: *mut *mut T) -> *mut T {
    // SAFETY: the title's strings and context.
    unsafe {
        let mut p = if s.is_null() { *context } else { s };
        if p.is_null() {
            return std::ptr::null_mut();
        }
        let set = units(delims);
        while *p != T::ZERO && set.contains(&*p) {
            p = p.add(1);
        }
        if *p == T::ZERO {
            *context = p;
            return std::ptr::null_mut();
        }
        let start = p;
        while *p != T::ZERO && !set.contains(&*p) {
            p = p.add(1);
        }
        if *p != T::ZERO {
            *p = T::ZERO;
            p = p.add(1);
        }
        *context = p;
        start
    }
}

unsafe fn map_case<T: Unit>(s: *mut T, upper: bool, wide_rules: bool) -> *mut T {
    let mut p = s;
    // SAFETY: up to the NUL.
    unsafe {
        while *p != T::ZERO {
            let c = (*p).to_u32();
            let m = if wide_rules {
                if upper { to_upper_wide(c) } else { to_lower_wide(c) }
            } else if upper {
                u32::from((c as u8).to_ascii_uppercase())
            } else {
                u32::from((c as u8).to_ascii_lowercase())
            };
            *p = T::from_u32(m);
            p = p.add(1);
        }
    }
    s
}

// --- narrow strings ---------------------------------------------------------

unsafe extern "win64" fn strlen(s: *const c_char) -> usize {
    // SAFETY: the title's string.
    unsafe { len(s.cast::<u8>()) }
}

unsafe extern "win64" fn strnlen(s: *const c_char, max: usize) -> usize {
    let s = s.cast::<u8>();
    // SAFETY: up to `max` bytes or the NUL.
    (0..max).find(|&i| unsafe { *s.add(i) } == 0).unwrap_or(max)
}

unsafe extern "win64" fn strcmp(a: *const c_char, b: *const c_char) -> i32 {
    // SAFETY: the title's strings.
    unsafe { compare(a.cast::<u8>(), b.cast::<u8>(), usize::MAX, false) }
}

unsafe extern "win64" fn strncmp(a: *const c_char, b: *const c_char, n: usize) -> i32 {
    // SAFETY: the title's strings.
    unsafe { compare(a.cast::<u8>(), b.cast::<u8>(), n, false) }
}

unsafe extern "win64" fn _stricmp(a: *const c_char, b: *const c_char) -> i32 {
    // SAFETY: the title's strings.
    unsafe { compare(a.cast::<u8>(), b.cast::<u8>(), usize::MAX, true) }
}

unsafe extern "win64" fn _strnicmp(a: *const c_char, b: *const c_char, n: usize) -> i32 {
    // SAFETY: the title's strings.
    unsafe { compare(a.cast::<u8>(), b.cast::<u8>(), n, true) }
}

unsafe extern "win64" fn strcpy(dest: *mut c_char, src: *const c_char) -> *mut c_char {
    // SAFETY: the title's buffers.
    unsafe { copy(dest.cast::<u8>(), src.cast::<u8>()).cast() }
}

unsafe extern "win64" fn strncpy(dest: *mut c_char, src: *const c_char, n: usize) -> *mut c_char {
    // SAFETY: the title's buffers.
    unsafe { copy_n(dest.cast::<u8>(), src.cast::<u8>(), n).cast() }
}

unsafe extern "win64" fn strcat(dest: *mut c_char, src: *const c_char) -> *mut c_char {
    // SAFETY: the title's buffers.
    unsafe { append(dest.cast::<u8>(), src.cast::<u8>(), usize::MAX).cast() }
}

unsafe extern "win64" fn strncat(dest: *mut c_char, src: *const c_char, n: usize) -> *mut c_char {
    // SAFETY: the title's buffers.
    unsafe { append(dest.cast::<u8>(), src.cast::<u8>(), n).cast() }
}

unsafe extern "win64" fn strcpy_s(dest: *mut c_char, size: usize, src: *const c_char) -> i32 {
    // SAFETY: the title's buffers.
    unsafe { copy_s(dest.cast::<u8>(), size, src.cast::<u8>(), None, "strcpy_s") }
}

unsafe extern "win64" fn strncpy_s(dest: *mut c_char, size: usize, src: *const c_char, count: usize) -> i32 {
    // SAFETY: the title's buffers.
    unsafe { copy_s(dest.cast::<u8>(), size, src.cast::<u8>(), Some(count), "strncpy_s") }
}

unsafe extern "win64" fn strcat_s(dest: *mut c_char, size: usize, src: *const c_char) -> i32 {
    // SAFETY: the title's buffers.
    unsafe { append_s(dest.cast::<u8>(), size, src.cast::<u8>(), None, "strcat_s") }
}

unsafe extern "win64" fn strncat_s(dest: *mut c_char, size: usize, src: *const c_char, count: usize) -> i32 {
    // SAFETY: the title's buffers.
    unsafe { append_s(dest.cast::<u8>(), size, src.cast::<u8>(), Some(count), "strncat_s") }
}

unsafe extern "win64" fn strchr(s: *const c_char, c: i32) -> *mut c_char {
    // SAFETY: the title's string.
    unsafe { find(s.cast::<u8>(), c as u8).cast() }
}

unsafe extern "win64" fn strrchr(s: *const c_char, c: i32) -> *mut c_char {
    // SAFETY: the title's string.
    unsafe { find_last(s.cast::<u8>(), c as u8).cast() }
}

unsafe extern "win64" fn strstr(hay: *const c_char, needle: *const c_char) -> *mut c_char {
    // SAFETY: the title's strings.
    unsafe { find_str(hay.cast::<u8>(), needle.cast::<u8>()).cast() }
}

unsafe extern "win64" fn strspn(s: *const c_char, set: *const c_char) -> usize {
    // SAFETY: the title's strings.
    unsafe { span(s.cast::<u8>(), set.cast::<u8>(), true) }
}

unsafe extern "win64" fn strcspn(s: *const c_char, set: *const c_char) -> usize {
    // SAFETY: the title's strings.
    unsafe { span(s.cast::<u8>(), set.cast::<u8>(), false) }
}

unsafe extern "win64" fn strpbrk(s: *const c_char, set: *const c_char) -> *mut c_char {
    // SAFETY: the title's strings.
    unsafe {
        let n = strcspn(s, set);
        if *s.add(n) == 0 { std::ptr::null_mut() } else { s.add(n).cast_mut() }
    }
}

unsafe extern "win64" fn strtok_s(s: *mut c_char, delims: *const c_char, context: *mut *mut c_char) -> *mut c_char {
    // SAFETY: the title's strings and context.
    unsafe { token(s.cast::<u8>(), delims.cast::<u8>(), context.cast::<*mut u8>()).cast() }
}

unsafe extern "win64" fn strtok(s: *mut c_char, delims: *const c_char) -> *mut c_char {
    let mut context = TOKEN.with(Cell::get) as *mut u8;
    // SAFETY: the title's strings; the context is this thread's.
    let t = unsafe { token(s.cast::<u8>(), delims.cast::<u8>(), &mut context) };
    TOKEN.with(|c| c.set(context as usize));
    t.cast()
}

unsafe extern "win64" fn _strdup(s: *const c_char) -> *mut c_char {
    if s.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: the title's string.
    heap_copy(unsafe { units(s.cast::<u8>()) }).cast()
}

unsafe extern "win64" fn _strlwr(s: *mut c_char) -> *mut c_char {
    // SAFETY: the title's string.
    unsafe { map_case(s.cast::<u8>(), false, false).cast() }
}

unsafe extern "win64" fn _strupr(s: *mut c_char) -> *mut c_char {
    // SAFETY: the title's string.
    unsafe { map_case(s.cast::<u8>(), true, false).cast() }
}

unsafe extern "win64" fn _strlwr_s(s: *mut c_char, size: usize) -> i32 {
    // SAFETY: the title's buffer of `size` bytes.
    if s.is_null() || unsafe { strnlen(s, size) } >= size {
        invalid_parameter("_strlwr_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: NUL-terminated inside its buffer (checked).
    unsafe { _strlwr(s) };
    0
}

unsafe extern "win64" fn _strupr_s(s: *mut c_char, size: usize) -> i32 {
    // SAFETY: the title's buffer of `size` bytes.
    if s.is_null() || unsafe { strnlen(s, size) } >= size {
        invalid_parameter("_strupr_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: NUL-terminated inside its buffer (checked).
    unsafe { _strupr(s) };
    0
}

unsafe extern "win64" fn _strrev(s: *mut c_char) -> *mut c_char {
    // SAFETY: the title's string.
    unsafe { std::slice::from_raw_parts_mut(s.cast::<u8>(), len(s.cast::<u8>())).reverse() };
    s
}

unsafe extern "win64" fn _strset(s: *mut c_char, c: i32) -> *mut c_char {
    // SAFETY: the title's string.
    unsafe { std::slice::from_raw_parts_mut(s.cast::<u8>(), len(s.cast::<u8>())).fill(c as u8) };
    s
}

unsafe extern "win64" fn _strnset(s: *mut c_char, c: i32, n: usize) -> *mut c_char {
    // SAFETY: the title's string.
    unsafe {
        let n = strnlen(s, n);
        std::slice::from_raw_parts_mut(s.cast::<u8>(), n).fill(c as u8);
    }
    s
}

unsafe extern "win64" fn strxfrm(dest: *mut c_char, src: *const c_char, n: usize) -> usize {
    // SAFETY: the title's buffers.
    unsafe {
        let l = strlen(src);
        if l < n && !dest.is_null() {
            copy(dest.cast::<u8>(), src.cast::<u8>());
        }
        l
    }
}

// --- wide strings -----------------------------------------------------------

unsafe extern "win64" fn wcslen(s: *const u16) -> usize {
    // SAFETY: the title's string.
    unsafe { len(s) }
}

unsafe extern "win64" fn wcsnlen(s: *const u16, max: usize) -> usize {
    // SAFETY: up to `max` units or the NUL.
    (0..max).find(|&i| unsafe { *s.add(i) } == 0).unwrap_or(max)
}

unsafe extern "win64" fn wcscmp(a: *const u16, b: *const u16) -> i32 {
    // SAFETY: the title's strings.
    unsafe { compare(a, b, usize::MAX, false) }
}

unsafe extern "win64" fn wcsncmp(a: *const u16, b: *const u16, n: usize) -> i32 {
    // SAFETY: the title's strings.
    unsafe { compare(a, b, n, false) }
}

unsafe extern "win64" fn _wcsicmp(a: *const u16, b: *const u16) -> i32 {
    // SAFETY: the title's strings.
    unsafe { compare(a, b, usize::MAX, true) }
}

unsafe extern "win64" fn _wcsnicmp(a: *const u16, b: *const u16, n: usize) -> i32 {
    // SAFETY: the title's strings.
    unsafe { compare(a, b, n, true) }
}

unsafe extern "win64" fn wcscpy(dest: *mut u16, src: *const u16) -> *mut u16 {
    // SAFETY: the title's buffers.
    unsafe { copy(dest, src) }
}

unsafe extern "win64" fn wcsncpy(dest: *mut u16, src: *const u16, n: usize) -> *mut u16 {
    // SAFETY: the title's buffers.
    unsafe { copy_n(dest, src, n) }
}

unsafe extern "win64" fn wcscat(dest: *mut u16, src: *const u16) -> *mut u16 {
    // SAFETY: the title's buffers.
    unsafe { append(dest, src, usize::MAX) }
}

unsafe extern "win64" fn wcsncat(dest: *mut u16, src: *const u16, n: usize) -> *mut u16 {
    // SAFETY: the title's buffers.
    unsafe { append(dest, src, n) }
}

unsafe extern "win64" fn wcscpy_s(dest: *mut u16, size: usize, src: *const u16) -> i32 {
    // SAFETY: the title's buffers.
    unsafe { copy_s(dest, size, src, None, "wcscpy_s") }
}

unsafe extern "win64" fn wcsncpy_s(dest: *mut u16, size: usize, src: *const u16, count: usize) -> i32 {
    // SAFETY: the title's buffers.
    unsafe { copy_s(dest, size, src, Some(count), "wcsncpy_s") }
}

unsafe extern "win64" fn wcscat_s(dest: *mut u16, size: usize, src: *const u16) -> i32 {
    // SAFETY: the title's buffers.
    unsafe { append_s(dest, size, src, None, "wcscat_s") }
}

unsafe extern "win64" fn wcsncat_s(dest: *mut u16, size: usize, src: *const u16, count: usize) -> i32 {
    // SAFETY: the title's buffers.
    unsafe { append_s(dest, size, src, Some(count), "wcsncat_s") }
}

unsafe extern "win64" fn wcschr(s: *const u16, c: u16) -> *mut u16 {
    // SAFETY: the title's string.
    unsafe { find(s, c) }
}

unsafe extern "win64" fn wcsrchr(s: *const u16, c: u16) -> *mut u16 {
    // SAFETY: the title's string.
    unsafe { find_last(s, c) }
}

unsafe extern "win64" fn wcsstr(hay: *const u16, needle: *const u16) -> *mut u16 {
    // SAFETY: the title's strings.
    unsafe { find_str(hay, needle) }
}

unsafe extern "win64" fn wcsspn(s: *const u16, set: *const u16) -> usize {
    // SAFETY: the title's strings.
    unsafe { span(s, set, true) }
}

unsafe extern "win64" fn wcscspn(s: *const u16, set: *const u16) -> usize {
    // SAFETY: the title's strings.
    unsafe { span(s, set, false) }
}

unsafe extern "win64" fn wcspbrk(s: *const u16, set: *const u16) -> *mut u16 {
    // SAFETY: the title's strings.
    unsafe {
        let n = wcscspn(s, set);
        if *s.add(n) == 0 { std::ptr::null_mut() } else { s.add(n).cast_mut() }
    }
}

unsafe extern "win64" fn wcstok(s: *mut u16, delims: *const u16, context: *mut *mut u16) -> *mut u16 {
    if context.is_null() {
        // SAFETY: as `_wcstok`.
        return unsafe { _wcstok(s, delims) };
    }
    // SAFETY: the title's strings and context.
    unsafe { token(s, delims, context) }
}

unsafe extern "win64" fn _wcstok(s: *mut u16, delims: *const u16) -> *mut u16 {
    let mut context = TOKEN.with(Cell::get) as *mut u16;
    // SAFETY: the title's strings; the context is this thread's.
    let t = unsafe { token(s, delims, &mut context) };
    TOKEN.with(|c| c.set(context as usize));
    t
}

unsafe extern "win64" fn _wcsdup(s: *const u16) -> *mut u16 {
    if s.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: the title's string.
    heap_copy(unsafe { units(s) })
}

unsafe extern "win64" fn _wcslwr(s: *mut u16) -> *mut u16 {
    // SAFETY: the title's string.
    unsafe { map_case(s, false, true) }
}

unsafe extern "win64" fn _wcsupr(s: *mut u16) -> *mut u16 {
    // SAFETY: the title's string.
    unsafe { map_case(s, true, true) }
}

unsafe extern "win64" fn _wcslwr_s(s: *mut u16, size: usize) -> i32 {
    // SAFETY: the title's buffer of `size` units.
    if s.is_null() || unsafe { wcsnlen(s, size) } >= size {
        invalid_parameter("_wcslwr_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: NUL-terminated inside its buffer (checked).
    unsafe { _wcslwr(s) };
    0
}

unsafe extern "win64" fn _wcsupr_s(s: *mut u16, size: usize) -> i32 {
    // SAFETY: the title's buffer of `size` units.
    if s.is_null() || unsafe { wcsnlen(s, size) } >= size {
        invalid_parameter("_wcsupr_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: NUL-terminated inside its buffer (checked).
    unsafe { _wcsupr(s) };
    0
}

unsafe extern "win64" fn _wcsrev(s: *mut u16) -> *mut u16 {
    // SAFETY: the title's string.
    unsafe { std::slice::from_raw_parts_mut(s, len(s)).reverse() };
    s
}

unsafe extern "win64" fn wcsxfrm(dest: *mut u16, src: *const u16, n: usize) -> usize {
    // SAFETY: the title's buffers.
    unsafe {
        let l = len(src);
        if l < n && !dest.is_null() {
            copy(dest, src);
        }
        l
    }
}

// --- character classes ------------------------------------------------------

/// The `_ctype` bits.
pub(crate) mod class {
    pub const UPPER: u16 = 0x1;
    pub const LOWER: u16 = 0x2;
    pub const DIGIT: u16 = 0x4;
    pub const SPACE: u16 = 0x8;
    pub const PUNCT: u16 = 0x10;
    pub const CONTROL: u16 = 0x20;
    pub const BLANK: u16 = 0x40;
    pub const HEX: u16 = 0x80;
    pub const ALPHA: u16 = 0x100 | UPPER | LOWER;
}

/// The C locale's class of an ASCII character (0 for the rest).
fn ascii_class(c: u8) -> u16 {
    use class::*;
    let mut m = 0;
    if c.is_ascii_uppercase() {
        m |= ALPHA | UPPER;
    }
    if c.is_ascii_lowercase() {
        m |= ALPHA | LOWER;
    }
    if c.is_ascii_digit() {
        m |= DIGIT;
    }
    if c.is_ascii_hexdigit() {
        m |= HEX;
    }
    if matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        m |= SPACE;
    }
    if matches!(c, b' ' | b'\t') {
        m |= BLANK;
    }
    if c.is_ascii_punctuation() {
        m |= PUNCT;
    }
    if c.is_ascii_control() {
        m |= CONTROL;
    }
    m
}

/// `_pctype`: classes for -128..=255, indexed from the middle.
fn ctype_table() -> &'static [u16; 384] {
    static TABLE: OnceLock<[u16; 384]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0; 384];
        for c in 0..128u8 {
            t[128 + usize::from(c)] = ascii_class(c);
        }
        t
    })
}

/// The class of a wide character, by Unicode.
pub(crate) fn wide_class(c: u32) -> u16 {
    use class::*;
    if c < 0x80 {
        return ascii_class(c as u8);
    }
    let Some(ch) = char::from_u32(c) else {
        return 0;
    };
    let mut m = 0;
    if ch.is_alphabetic() {
        m |= 0x100;
    }
    if ch.is_uppercase() {
        m |= UPPER;
    }
    if ch.is_lowercase() {
        m |= LOWER;
    }
    if ch.is_whitespace() {
        m |= SPACE;
    }
    if ch.is_control() {
        m |= CONTROL;
    }
    if !ch.is_alphanumeric() && !ch.is_whitespace() && !ch.is_control() {
        m |= PUNCT;
    }
    if c == 0xa0 || c == 0x3000 || (0x2000..=0x200a).contains(&c) {
        m |= BLANK;
    }
    m
}

/// `__pwctype_func`'s table: classes of wide characters 0..=255.
fn wide_table() -> &'static [u16; 256] {
    static TABLE: OnceLock<[u16; 256]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|c| wide_class(c as u32)))
}

pub(crate) fn class_of(c: i32) -> u16 {
    if (-128..=255).contains(&c) { ctype_table()[(c + 128) as usize] } else { 0 }
}

pub(crate) fn to_lower_wide(c: u32) -> u32 {
    match char::from_u32(c) {
        Some(ch) => {
            let mut l = ch.to_lowercase();
            match (l.next(), l.next()) {
                (Some(x), None) if (x as u32) < 0x10000 => x as u32,
                _ => c,
            }
        }
        None => c,
    }
}

pub(crate) fn to_upper_wide(c: u32) -> u32 {
    match char::from_u32(c) {
        Some(ch) => {
            let mut u = ch.to_uppercase();
            match (u.next(), u.next()) {
                (Some(x), None) if (x as u32) < 0x10000 => x as u32,
                _ => c,
            }
        }
        None => c,
    }
}

unsafe extern "win64" fn __pctype_func() -> *const u16 {
    ctype_table()[128..].as_ptr()
}

unsafe extern "win64" fn __pwctype_func() -> *const u16 {
    wide_table().as_ptr()
}

unsafe extern "win64" fn _isctype(c: i32, mask: i32) -> i32 {
    i32::from(class_of(c) & mask as u16)
}

unsafe extern "win64" fn iswctype(c: u16, mask: u16) -> i32 {
    i32::from(wide_class(u32::from(c)) & mask)
}

macro_rules! narrow_class {
    ($($name:ident => $mask:expr),* $(,)?) => {
        $( unsafe extern "win64" fn $name(c: i32) -> i32 { i32::from(class_of(c) & ($mask)) } )*
    };
}
narrow_class! {
    isalpha => class::ALPHA,
    isupper => class::UPPER,
    islower => class::LOWER,
    isdigit => class::DIGIT,
    isxdigit => class::HEX,
    isspace => class::SPACE,
    ispunct => class::PUNCT,
    isalnum => class::ALPHA | class::DIGIT,
    isprint => class::ALPHA | class::DIGIT | class::PUNCT | class::BLANK,
    isgraph => class::ALPHA | class::DIGIT | class::PUNCT,
    iscntrl => class::CONTROL,
}

unsafe extern "win64" fn isblank(c: i32) -> i32 {
    i32::from(c == i32::from(b' ') || c == i32::from(b'\t'))
}

macro_rules! wide_class_fn {
    ($($name:ident => $mask:expr),* $(,)?) => {
        $( unsafe extern "win64" fn $name(c: u16) -> i32 { i32::from(wide_class(u32::from(c)) & ($mask)) } )*
    };
}
wide_class_fn! {
    iswalpha => 0x100,
    iswupper => class::UPPER,
    iswlower => class::LOWER,
    iswspace => class::SPACE,
    iswpunct => class::PUNCT,
    iswalnum => 0x100 | class::DIGIT,
    iswgraph => 0x100 | class::DIGIT | class::PUNCT,
    iswcntrl => class::CONTROL,
}

unsafe extern "win64" fn iswdigit(c: u16) -> i32 {
    i32::from((u16::from(b'0')..=u16::from(b'9')).contains(&c))
}

unsafe extern "win64" fn iswxdigit(c: u16) -> i32 {
    i32::from(c < 0x80 && (c as u8).is_ascii_hexdigit())
}

unsafe extern "win64" fn iswprint(c: u16) -> i32 {
    i32::from(wide_class(u32::from(c)) & class::CONTROL == 0 && c != 0xffff)
}

unsafe extern "win64" fn iswblank(c: u16) -> i32 {
    i32::from(c == u16::from(b' ') || c == u16::from(b'\t') || wide_class(u32::from(c)) & class::BLANK != 0)
}

unsafe extern "win64" fn tolower(c: i32) -> i32 {
    if (i32::from(b'A')..=i32::from(b'Z')).contains(&c) { c + 32 } else { c }
}

unsafe extern "win64" fn toupper(c: i32) -> i32 {
    if (i32::from(b'a')..=i32::from(b'z')).contains(&c) { c - 32 } else { c }
}

unsafe extern "win64" fn _tolower(c: i32) -> i32 {
    c + 32
}

unsafe extern "win64" fn _toupper(c: i32) -> i32 {
    c - 32
}

unsafe extern "win64" fn towlower(c: u16) -> u16 {
    to_lower_wide(u32::from(c)) as u16
}

unsafe extern "win64" fn towupper(c: u16) -> u16 {
    to_upper_wide(u32::from(c)) as u16
}

unsafe extern "win64" fn __isascii(c: i32) -> i32 {
    i32::from((0..0x80).contains(&c))
}

unsafe extern "win64" fn __toascii(c: i32) -> i32 {
    c & 0x7f
}

unsafe extern "win64" fn __iscsym(c: i32) -> i32 {
    i32::from(class_of(c) & (class::ALPHA | class::DIGIT) != 0 || c == i32::from(b'_'))
}

unsafe extern "win64" fn __iscsymf(c: i32) -> i32 {
    i32::from(class_of(c) & class::ALPHA != 0 || c == i32::from(b'_'))
}

// --- multibyte (UTF-8) ------------------------------------------------------

/// Decodes one UTF-8 character from `bytes`: `(code point, length)`;
/// `None` if it is invalid or cut short.
pub(crate) fn decode_utf8(bytes: &[u8]) -> Option<(u32, usize)> {
    let b0 = *bytes.first()?;
    let (len, init) = match b0 {
        0x00..=0x7f => return Some((u32::from(b0), 1)),
        0xc2..=0xdf => (2, u32::from(b0 & 0x1f)),
        0xe0..=0xef => (3, u32::from(b0 & 0x0f)),
        0xf0..=0xf4 => (4, u32::from(b0 & 0x07)),
        _ => return None,
    };
    if bytes.len() < len {
        return None;
    }
    let mut c = init;
    for &b in &bytes[1..len] {
        if b & 0xc0 != 0x80 {
            return None;
        }
        c = (c << 6) | u32::from(b & 0x3f);
    }
    let min = [0, 0, 0x80, 0x800, 0x10000][len];
    if c < min || c > 0x10ffff || (0xd800..0xe000).contains(&c) {
        return None;
    }
    Some((c, len))
}

/// Encodes a code point as UTF-8.
pub(crate) fn encode_utf8(c: u32, out: &mut Vec<u8>) {
    let ch = char::from_u32(c).unwrap_or('\u{fffd}');
    let mut buf = [0; 4];
    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
}

/// A narrow string as UTF-16 (no NUL); `None` if it is not UTF-8.
pub(crate) fn utf8_to_utf16(bytes: &[u8]) -> Option<Vec<u16>> {
    let s = std::str::from_utf8(bytes).ok()?;
    Some(s.encode_utf16().collect())
}

/// A wide string as UTF-8 (no NUL); unpaired surrogates become U+FFFD.
pub(crate) fn utf16_to_utf8(units: &[u16]) -> Vec<u8> {
    String::from_utf16_lossy(units).into_bytes()
}

unsafe extern "win64" fn mbstowcs(dest: *mut u16, src: *const c_char, n: usize) -> usize {
    // SAFETY: the title's string.
    let Some(wide) = utf8_to_utf16(unsafe { units(src.cast::<u8>()) }) else {
        set_errno(EILSEQ);
        return usize::MAX;
    };
    if dest.is_null() {
        return wide.len();
    }
    let k = wide.len().min(n);
    // SAFETY: `dest` holds `n` units.
    unsafe {
        std::ptr::copy_nonoverlapping(wide.as_ptr(), dest, k);
        if k < n {
            *dest.add(k) = 0;
        }
    }
    k
}

unsafe extern "win64" fn wcstombs(dest: *mut c_char, src: *const u16, n: usize) -> usize {
    // SAFETY: the title's string.
    let bytes = utf16_to_utf8(unsafe { units(src) });
    if dest.is_null() {
        return bytes.len();
    }
    // Whole characters only.
    let mut k = bytes.len().min(n);
    while k < bytes.len() && k > 0 && bytes[k] & 0xc0 == 0x80 {
        k -= 1;
    }
    // SAFETY: `dest` holds `n` bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dest.cast::<u8>(), k);
        if k < n {
            *dest.add(k) = 0;
        }
    }
    k
}

/// `mbstowcs_s` and `wcstombs_s`, after conversion: copies `converted` (no
/// NUL) into `dest` of `size` units, at most `count` of them.
unsafe fn store_s<T: Unit>(written: *mut usize, dest: *mut T, size: usize, converted: &[T], count: usize, name: &str) -> i32 {
    if dest.is_null() {
        if !written.is_null() {
            // SAFETY: the title's out parameter.
            unsafe { *written = converted.len() + 1 };
        }
        return 0;
    }
    if size == 0 {
        invalid_parameter(name);
        set_errno(EINVAL);
        return EINVAL;
    }
    let want = converted.len().min(count);
    let (n, result) = if want < size {
        (want, 0)
    } else if count == TRUNCATE {
        (size - 1, STRUNCATE)
    } else {
        // SAFETY: `dest` holds `size >= 1` units.
        unsafe { *dest = T::ZERO };
        invalid_parameter(name);
        set_errno(ERANGE);
        return ERANGE;
    };
    // SAFETY: `dest` holds `size > n` units.
    unsafe {
        std::ptr::copy_nonoverlapping(converted.as_ptr(), dest, n);
        *dest.add(n) = T::ZERO;
        if !written.is_null() {
            *written = n + 1;
        }
    }
    result
}

unsafe extern "win64" fn mbstowcs_s(written: *mut usize, dest: *mut u16, size: usize, src: *const c_char, count: usize) -> i32 {
    if src.is_null() {
        invalid_parameter("mbstowcs_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's string (at most `count` bytes of it).
    let bytes = unsafe { units(src.cast::<u8>()) };
    let bytes = &bytes[..bytes.len().min(count)];
    let Some(wide) = utf8_to_utf16(bytes) else {
        set_errno(EILSEQ);
        return EILSEQ;
    };
    let count = if count == TRUNCATE { TRUNCATE } else { wide.len() };
    // SAFETY: as `store_s`.
    unsafe { store_s(written, dest, size, &wide, count, "mbstowcs_s") }
}

unsafe extern "win64" fn wcstombs_s(written: *mut usize, dest: *mut c_char, size: usize, src: *const u16, count: usize) -> i32 {
    if src.is_null() {
        invalid_parameter("wcstombs_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's string.
    let wide = unsafe { units(src) };
    let bytes = utf16_to_utf8(&wide[..wide.len().min(count)]);
    // SAFETY: as `store_s`.
    unsafe { store_s(written, dest.cast::<u8>(), size, &bytes, if count == TRUNCATE { TRUNCATE } else { bytes.len() }, "wcstombs_s") }
}

unsafe extern "win64" fn mbtowc(dest: *mut u16, s: *const c_char, n: usize) -> i32 {
    if s.is_null() {
        return 0; // stateless
    }
    // SAFETY: up to `n` bytes of the title's string, stopping at its NUL.
    let bytes: Vec<u8> = (0..n.min(4)).map(|i| unsafe { *s.cast::<u8>().add(i) }).take_while(|&b| b != 0).collect();
    if n > 0 && bytes.is_empty() {
        if !dest.is_null() {
            // SAFETY: the title's out parameter.
            unsafe { *dest = 0 };
        }
        return 0;
    }
    match decode_utf8(&bytes) {
        Some((c, l)) if c < 0x10000 => {
            if !dest.is_null() {
                // SAFETY: as above.
                unsafe { *dest = c as u16 };
            }
            l as i32
        }
        _ => {
            set_errno(EILSEQ);
            -1
        }
    }
}

unsafe extern "win64" fn mblen(s: *const c_char, n: usize) -> i32 {
    // SAFETY: as `mbtowc`.
    unsafe { mbtowc(std::ptr::null_mut(), s, n) }
}

unsafe extern "win64" fn wctomb(s: *mut c_char, c: u16) -> i32 {
    if s.is_null() {
        return 0;
    }
    if (0xd800..0xe000).contains(&c) {
        set_errno(EILSEQ);
        return -1;
    }
    let mut out = Vec::new();
    encode_utf8(u32::from(c), &mut out);
    // SAFETY: room for MB_CUR_MAX (4) bytes.
    unsafe { std::ptr::copy_nonoverlapping(out.as_ptr(), s.cast::<u8>(), out.len()) };
    out.len() as i32
}

unsafe extern "win64" fn wctomb_s(written: *mut i32, s: *mut c_char, size: usize, c: u16) -> i32 {
    let mut out = Vec::new();
    if (0xd800..0xe000).contains(&c) {
        set_errno(EILSEQ);
        return EILSEQ;
    }
    encode_utf8(u32::from(c), &mut out);
    if !s.is_null() {
        if out.len() > size {
            invalid_parameter("wctomb_s");
            set_errno(ERANGE);
            return ERANGE;
        }
        // SAFETY: `s` holds `size` bytes.
        unsafe { std::ptr::copy_nonoverlapping(out.as_ptr(), s.cast::<u8>(), out.len()) };
    }
    if !written.is_null() {
        // SAFETY: the title's out parameter.
        unsafe { *written = out.len() as i32 };
    }
    0
}

/// `mbstate_t`: Windows keeps a pending high surrogate here.
#[repr(C)]
struct MbState {
    wchar: u32,
    byte: u16,
    state: u16,
}

unsafe extern "win64" fn mbrtowc(dest: *mut u16, s: *const c_char, n: usize, _state: *mut MbState) -> usize {
    if s.is_null() {
        return 0;
    }
    // SAFETY: up to `n` bytes of the title's buffer.
    let bytes: Vec<u8> = (0..n.min(4)).map(|i| unsafe { *s.cast::<u8>().add(i) }).collect();
    if bytes.first() == Some(&0) {
        if !dest.is_null() {
            // SAFETY: the title's out parameter.
            unsafe { *dest = 0 };
        }
        return 0;
    }
    match decode_utf8(&bytes) {
        Some((c, l)) if c < 0x10000 => {
            if !dest.is_null() {
                // SAFETY: as above.
                unsafe { *dest = c as u16 };
            }
            l
        }
        Some(_) => {
            set_errno(EILSEQ);
            usize::MAX
        }
        None if bytes.len() < 4 && bytes.len() == n => usize::MAX - 1, // incomplete
        None => {
            set_errno(EILSEQ);
            usize::MAX
        }
    }
}

unsafe extern "win64" fn mbrlen(s: *const c_char, n: usize, state: *mut MbState) -> usize {
    // SAFETY: as `mbrtowc`.
    unsafe { mbrtowc(std::ptr::null_mut(), s, n, state) }
}

unsafe extern "win64" fn wcrtomb(s: *mut c_char, c: u16, state: *mut MbState) -> usize {
    if s.is_null() {
        return 1;
    }
    let mut out = Vec::new();
    // SAFETY: the title's state, if any.
    let state = unsafe { state.as_mut() };
    match (c, state) {
        (0xd800..=0xdbff, Some(st)) => {
            st.wchar = u32::from(c);
            return 0;
        }
        (0xdc00..=0xdfff, Some(st)) if (0xd800..0xdc00).contains(&st.wchar) => {
            let cp = 0x10000 + ((st.wchar - 0xd800) << 10) + (u32::from(c) - 0xdc00);
            st.wchar = 0;
            encode_utf8(cp, &mut out);
        }
        (0xd800..=0xdfff, _) => {
            set_errno(EILSEQ);
            return usize::MAX;
        }
        _ => encode_utf8(u32::from(c), &mut out),
    }
    // SAFETY: room for MB_CUR_MAX (4) bytes.
    unsafe { std::ptr::copy_nonoverlapping(out.as_ptr(), s.cast::<u8>(), out.len()) };
    out.len()
}

unsafe extern "win64" fn mbsrtowcs(dest: *mut u16, src: *mut *const c_char, n: usize, _state: *mut MbState) -> usize {
    // SAFETY: the title's pointer to its string.
    let text = unsafe { units((*src).cast::<u8>()) };
    let Ok(text) = std::str::from_utf8(text) else {
        set_errno(EILSEQ);
        return usize::MAX;
    };
    if dest.is_null() {
        return text.encode_utf16().count();
    }
    // Whole characters while they fit in `n` units.
    let (mut units_done, mut bytes_done) = (0, 0);
    for ch in text.chars() {
        let mut buf = [0; 2];
        let enc = ch.encode_utf16(&mut buf);
        if units_done + enc.len() > n {
            break;
        }
        // SAFETY: `dest` holds `n` units.
        unsafe { std::ptr::copy_nonoverlapping(enc.as_ptr(), dest.add(units_done), enc.len()) };
        units_done += enc.len();
        bytes_done += ch.len_utf8();
    }
    // SAFETY: as above; the title's pointer moves past what was converted.
    unsafe {
        if bytes_done == text.len() && units_done < n {
            *dest.add(units_done) = 0;
            *src = std::ptr::null();
        } else {
            *src = (*src).add(bytes_done);
        }
    }
    units_done
}

unsafe extern "win64" fn wcsrtombs(dest: *mut c_char, src: *mut *const u16, n: usize, _state: *mut MbState) -> usize {
    // SAFETY: the title's pointer to its string.
    let wide = unsafe { units(*src) };
    if dest.is_null() {
        return utf16_to_utf8(wide).len();
    }
    let (mut bytes_done, mut units_done) = (0, 0);
    for ch in char::decode_utf16(wide.iter().copied()) {
        let ch = ch.unwrap_or('\u{fffd}');
        let mut buf = [0; 4];
        let enc = ch.encode_utf8(&mut buf).as_bytes();
        if bytes_done + enc.len() > n {
            break;
        }
        // SAFETY: `dest` holds `n` bytes.
        unsafe { std::ptr::copy_nonoverlapping(enc.as_ptr(), dest.cast::<u8>().add(bytes_done), enc.len()) };
        bytes_done += enc.len();
        units_done += ch.len_utf16(); // an unpaired surrogate (1 unit) became U+FFFD (1 unit)
    }
    // SAFETY: as above; the title's pointer moves past what was converted.
    unsafe {
        if units_done >= wide.len() && bytes_done < n {
            *dest.add(bytes_done) = 0;
            *src = std::ptr::null();
        } else {
            *src = (*src).add(units_done);
        }
    }
    bytes_done
}

unsafe extern "win64" fn btowc(c: i32) -> u16 {
    if (0..0x80).contains(&c) { c as u16 } else { 0xffff }
}

unsafe extern "win64" fn wctob(c: u16) -> i32 {
    if c < 0x80 { i32::from(c) } else { -1 }
}

unsafe extern "win64" fn _mbstrlen(s: *const c_char) -> usize {
    // SAFETY: the title's string.
    match std::str::from_utf8(unsafe { units(s.cast::<u8>()) }) {
        Ok(text) => text.chars().count(),
        Err(_) => {
            set_errno(EILSEQ);
            usize::MAX
        }
    }
}

// --- strerror ---------------------------------------------------------------

const MESSAGES: [&str; 43] = [
    "No error",
    "Operation not permitted",
    "No such file or directory",
    "No such process",
    "Interrupted function call",
    "Input/output error",
    "No such device or address",
    "Arg list too long",
    "Exec format error",
    "Bad file descriptor",
    "No child processes",
    "Resource temporarily unavailable",
    "Not enough space",
    "Permission denied",
    "Bad address",
    "Unknown error",
    "Resource device",
    "File exists",
    "Improper link",
    "No such device",
    "Not a directory",
    "Is a directory",
    "Invalid argument",
    "Too many open files in system",
    "Too many open files",
    "Inappropriate I/O control operation",
    "Unknown error",
    "File too large",
    "No space left on device",
    "Invalid seek",
    "Read-only file system",
    "Too many links",
    "Broken pipe",
    "Domain error",
    "Result too large",
    "Unknown error",
    "Resource deadlock avoided",
    "Unknown error",
    "Filename too long",
    "No locks available",
    "Function not implemented",
    "Directory not empty",
    "Illegal byte sequence",
];

/// Windows' message for an `errno`.
pub(crate) fn message(e: i32) -> &'static str {
    usize::try_from(e).ok().and_then(|i| MESSAGES.get(i)).copied().unwrap_or("Unknown error")
}

fn narrow_messages() -> &'static Vec<Vec<u8>> {
    static M: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    M.get_or_init(|| MESSAGES.iter().map(|m| m.bytes().chain(std::iter::once(0)).collect()).collect())
}

fn wide_messages() -> &'static Vec<Vec<u16>> {
    static M: OnceLock<Vec<Vec<u16>>> = OnceLock::new();
    M.get_or_init(|| MESSAGES.iter().map(|m| to_wide(m)).collect())
}

fn message_index(e: i32) -> usize {
    usize::try_from(e).ok().filter(|&i| i < MESSAGES.len()).unwrap_or(15)
}

unsafe extern "win64" fn strerror(e: i32) -> *const c_char {
    narrow_messages()[message_index(e)].as_ptr().cast()
}

unsafe extern "win64" fn _wcserror(e: i32) -> *const u16 {
    wide_messages()[message_index(e)].as_ptr()
}

unsafe extern "win64" fn strerror_s(buf: *mut c_char, size: usize, e: i32) -> i32 {
    let m = &narrow_messages()[message_index(e)];
    // SAFETY: the title's buffer; a truncated copy.
    match unsafe { copy_s(buf.cast::<u8>(), size, m.as_ptr(), Some(TRUNCATE), "strerror_s") } {
        STRUNCATE => 0,
        e => e,
    }
}

unsafe extern "win64" fn _wcserror_s(buf: *mut u16, size: usize, e: i32) -> i32 {
    let m = &wide_messages()[message_index(e)];
    // SAFETY: the title's buffer; a truncated copy.
    match unsafe { copy_s(buf, size, m.as_ptr(), Some(TRUNCATE), "_wcserror_s") } {
        STRUNCATE => 0,
        e => e,
    }
}

unsafe extern "win64" fn perror(s: *const c_char) {
    let m = message(get_errno());
    // SAFETY: the title's string, if any.
    let line = if s.is_null() || unsafe { *s } == 0 { format!("{m}\n") } else { format!("{}: {m}\n", unsafe { narrow(s) }) };
    super::stdio::write_stderr(line.as_bytes());
}

unsafe extern "win64" fn _wperror(s: *const u16) {
    let m = message(get_errno());
    // SAFETY: the title's string, if any.
    let line = if s.is_null() || unsafe { *s } == 0 { format!("{m}\n") } else { format!("{}: {m}\n", unsafe { wide(s) }) };
    super::stdio::write_stderr(line.as_bytes());
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: strlen, strnlen, strcmp, strncmp, _stricmp, _strnicmp, strcpy, strncpy, strcat, strncat, strcpy_s,
        strncpy_s, strcat_s, strncat_s, strchr, strrchr, strstr, strspn, strcspn, strpbrk, strtok, strtok_s, _strdup,
        _strlwr, _strupr, _strlwr_s, _strupr_s, _strrev, _strset, _strnset, strxfrm);
    exports!(t: wcslen, wcsnlen, wcscmp, wcsncmp, _wcsicmp, _wcsnicmp, wcscpy, wcsncpy, wcscat, wcsncat, wcscpy_s,
        wcsncpy_s, wcscat_s, wcsncat_s, wcschr, wcsrchr, wcsstr, wcsspn, wcscspn, wcspbrk, wcstok, _wcstok, _wcsdup,
        _wcslwr, _wcsupr, _wcslwr_s, _wcsupr_s, _wcsrev, wcsxfrm);
    exports!(t: __pctype_func, __pwctype_func, _isctype, iswctype, isalpha, isupper, islower, isdigit, isxdigit,
        isspace, ispunct, isalnum, isprint, isgraph, iscntrl, isblank, iswalpha, iswupper, iswlower, iswspace,
        iswpunct, iswalnum, iswgraph, iswcntrl, iswdigit, iswxdigit, iswprint, iswblank, tolower, toupper, _tolower,
        _toupper, towlower, towupper, __isascii, __toascii, __iscsym, __iscsymf);
    exports!(t: mbstowcs, wcstombs, mbstowcs_s, wcstombs_s, mbtowc, mblen, wctomb, wctomb_s, mbrtowc, mbrlen,
        wcrtomb, mbsrtowcs, wcsrtombs, btowc, wctob, _mbstrlen);
    exports!(t: strerror, _wcserror, strerror_s, _wcserror_s, perror, _wperror);
    // The same functions under their other names. `_l` variants take a
    // locale as their last argument, which the C locale ignores (the Windows
    // x64 convention lets a callee ignore trailing arguments).
    let aliases: &[(&'static str, usize)] = &[
        ("_strcmpi", _stricmp as *const () as usize),
        ("_stricmp_l", _stricmp as *const () as usize),
        ("_strnicmp_l", _strnicmp as *const () as usize),
        ("strcoll", strcmp as *const () as usize),
        ("_strcoll_l", strcmp as *const () as usize),
        ("_stricoll", _stricmp as *const () as usize),
        ("_stricoll_l", _stricmp as *const () as usize),
        ("_strncoll", strncmp as *const () as usize),
        ("_strnicoll", _strnicmp as *const () as usize),
        ("_strlwr_l", _strlwr as *const () as usize),
        ("_strupr_l", _strupr as *const () as usize),
        ("_strlwr_s_l", _strlwr_s as *const () as usize),
        ("_strupr_s_l", _strupr_s as *const () as usize),
        ("_strxfrm_l", strxfrm as *const () as usize),
        ("_wcsicmp_l", _wcsicmp as *const () as usize),
        ("_wcsnicmp_l", _wcsnicmp as *const () as usize),
        ("wcscoll", wcscmp as *const () as usize),
        ("_wcscoll_l", wcscmp as *const () as usize),
        ("_wcsicoll", _wcsicmp as *const () as usize),
        ("_wcsicoll_l", _wcsicmp as *const () as usize),
        ("_wcsncoll", wcsncmp as *const () as usize),
        ("_wcsnicoll", _wcsnicmp as *const () as usize),
        ("_wcslwr_l", _wcslwr as *const () as usize),
        ("_wcsupr_l", _wcsupr as *const () as usize),
        ("_wcslwr_s_l", _wcslwr_s as *const () as usize),
        ("_wcsupr_s_l", _wcsupr_s as *const () as usize),
        ("_wcsxfrm_l", wcsxfrm as *const () as usize),
        ("_wcsdup_dbg", _wcsdup as *const () as usize),
        ("_isctype_l", _isctype as *const () as usize),
        ("_iswctype_l", iswctype as *const () as usize),
        ("is_wctype", iswctype as *const () as usize),
        ("_isalpha_l", isalpha as *const () as usize),
        ("_isupper_l", isupper as *const () as usize),
        ("_islower_l", islower as *const () as usize),
        ("_isdigit_l", isdigit as *const () as usize),
        ("_isxdigit_l", isxdigit as *const () as usize),
        ("_isspace_l", isspace as *const () as usize),
        ("_ispunct_l", ispunct as *const () as usize),
        ("_isalnum_l", isalnum as *const () as usize),
        ("_isprint_l", isprint as *const () as usize),
        ("_isgraph_l", isgraph as *const () as usize),
        ("_iscntrl_l", iscntrl as *const () as usize),
        ("_isblank_l", isblank as *const () as usize),
        ("_iswalpha_l", iswalpha as *const () as usize),
        ("_iswupper_l", iswupper as *const () as usize),
        ("_iswlower_l", iswlower as *const () as usize),
        ("_iswdigit_l", iswdigit as *const () as usize),
        ("_iswxdigit_l", iswxdigit as *const () as usize),
        ("_iswspace_l", iswspace as *const () as usize),
        ("_iswpunct_l", iswpunct as *const () as usize),
        ("_iswalnum_l", iswalnum as *const () as usize),
        ("_iswprint_l", iswprint as *const () as usize),
        ("_iswgraph_l", iswgraph as *const () as usize),
        ("_iswcntrl_l", iswcntrl as *const () as usize),
        ("_iswblank_l", iswblank as *const () as usize),
        ("_tolower_l", tolower as *const () as usize),
        ("_toupper_l", toupper as *const () as usize),
        ("_towlower_l", towlower as *const () as usize),
        ("_towupper_l", towupper as *const () as usize),
        ("_mbstowcs_l", mbstowcs as *const () as usize),
        ("_wcstombs_l", wcstombs as *const () as usize),
        ("_mbstowcs_s_l", mbstowcs_s as *const () as usize),
        ("_wcstombs_s_l", wcstombs_s as *const () as usize),
        ("_mbtowc_l", mbtowc as *const () as usize),
        ("_mblen_l", mblen as *const () as usize),
        ("_wctomb_l", wctomb as *const () as usize),
        ("_wctomb_s_l", wctomb_s as *const () as usize),
        ("_mbstrlen_l", _mbstrlen as *const () as usize),
    ];
    t.extend(aliases.iter().copied());
}
