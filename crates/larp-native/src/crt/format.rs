//! `printf`: the UCRT's `__stdio_common_v*printf*` entry points, which the
//! headers' inline `sprintf`, `snprintf`, `printf`, `swprintf`, ... call.
//!
//! The engine reads a Windows x64 `va_list` (a pointer to 8-byte slots) and
//! follows Windows' rules: `l` is 32 bits for integers, `I64`/`I32`/`I`
//! sizes, `%S`/`%C` are the other width's string and character, `%s` in a
//! wide function is wide under the legacy option (what the headers pass by
//! default), `%p` is 16 upper-case hex digits, infinities and NaNs print as
//! `inf`, `nan` and `-nan(ind)`, `%a` keeps 13 hex digits, `%n` is refused.

use std::ffi::c_void;

use super::errno::{EINVAL, ERANGE};
use super::string::{TRUNCATE, Unit, units, utf8_to_utf16, utf16_to_utf8};
use super::{Table, exports, invalid_parameter, set_errno};

/// `_CRT_INTERNAL_PRINTF_*` options.
pub(crate) const LEGACY_VSPRINTF_NULL_TERMINATION: u64 = 0x1;
pub(crate) const STANDARD_SNPRINTF_BEHAVIOR: u64 = 0x2;
pub(crate) const LEGACY_WIDE_SPECIFIERS: u64 = 0x4;
pub(crate) const LEGACY_THREE_DIGIT_EXPONENTS: u64 = 0x10;

/// A Windows x64 `va_list`: each argument fills an 8-byte slot.
#[derive(Debug)]
pub(crate) struct VaList(*const u64);

impl VaList {
    /// # Safety
    /// `p` is a `va_list` whose slots hold what the format asks for.
    pub(crate) unsafe fn new(p: *const c_void) -> VaList {
        VaList(p.cast())
    }

    pub(crate) unsafe fn next(&mut self) -> u64 {
        // SAFETY: the caller's slots.
        unsafe {
            let v = self.0.read_unaligned();
            self.0 = self.0.add(1);
            v
        }
    }

    pub(crate) unsafe fn next_ptr<T>(&mut self) -> *mut T {
        // SAFETY: as above.
        unsafe { self.next() as usize as *mut T }
    }
}

/// Output code units: narrow (UTF-8) or wide (UTF-16).
pub(crate) trait Out: Unit {
    const WIDE: bool;
    fn push_text(out: &mut Vec<Self>, s: &str);
    fn push_narrow(out: &mut Vec<Self>, bytes: &[u8]);
    fn push_wide(out: &mut Vec<Self>, units: &[u16]);
}

impl Out for u8 {
    const WIDE: bool = false;
    fn push_text(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(s.as_bytes());
    }
    fn push_narrow(out: &mut Vec<u8>, bytes: &[u8]) {
        out.extend_from_slice(bytes);
    }
    fn push_wide(out: &mut Vec<u8>, units: &[u16]) {
        out.extend_from_slice(&utf16_to_utf8(units));
    }
}

impl Out for u16 {
    const WIDE: bool = true;
    fn push_text(out: &mut Vec<u16>, s: &str) {
        out.extend(s.encode_utf16());
    }
    fn push_narrow(out: &mut Vec<u16>, bytes: &[u8]) {
        match utf8_to_utf16(bytes) {
            Some(w) => out.extend_from_slice(&w),
            None => out.extend(bytes.iter().map(|&b| u16::from(b))), // not UTF-8: bytes as Latin-1
        }
    }
    fn push_wide(out: &mut Vec<u16>, units: &[u16]) {
        out.extend_from_slice(units);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Size {
    Default,
    Char,
    Short,
    Long,
    LongLong,
    Pointer,
    Wide,
    LongDouble,
}

#[derive(Debug, Default, Clone, Copy)]
struct Spec {
    left: bool,
    plus: bool,
    space: bool,
    alt: bool,
    zero: bool,
    width: usize,
    precision: Option<usize>,
}

/// Pads `body` (after `prefix`) to the spec's width.
fn pad<T: Out>(out: &mut Vec<T>, spec: &Spec, prefix: &[T], body: &[T], zero_ok: bool) {
    let n = prefix.len() + body.len();
    let fill = spec.width.saturating_sub(n);
    if spec.left {
        out.extend_from_slice(prefix);
        out.extend_from_slice(body);
        out.extend(std::iter::repeat_n(T::from_u32(u32::from(b' ')), fill));
    } else if spec.zero && zero_ok {
        out.extend_from_slice(prefix);
        out.extend(std::iter::repeat_n(T::from_u32(u32::from(b'0')), fill));
        out.extend_from_slice(body);
    } else {
        out.extend(std::iter::repeat_n(T::from_u32(u32::from(b' ')), fill));
        out.extend_from_slice(prefix);
        out.extend_from_slice(body);
    }
}

fn text<T: Out>(s: &str) -> Vec<T> {
    let mut v = Vec::new();
    T::push_text(&mut v, s);
    v
}

fn sign_prefix(negative: bool, spec: &Spec) -> &'static str {
    if negative {
        "-"
    } else if spec.plus {
        "+"
    } else if spec.space {
        " "
    } else {
        ""
    }
}

fn integer<T: Out>(out: &mut Vec<T>, spec: &Spec, magnitude: u64, negative: bool, base: u32, upper: bool, signed: bool) {
    let mut digits = if spec.precision == Some(0) && magnitude == 0 {
        String::new()
    } else {
        match (base, upper) {
            (8, _) => format!("{magnitude:o}"),
            (16, false) => format!("{magnitude:x}"),
            (16, true) => format!("{magnitude:X}"),
            _ => magnitude.to_string(),
        }
    };
    if let Some(p) = spec.precision
        && digits.len() < p
    {
        digits.insert_str(0, &"0".repeat(p - digits.len()));
    }
    if spec.alt && base == 8 && !digits.starts_with('0') {
        digits.insert(0, '0');
    }
    let mut prefix = String::from(if signed { sign_prefix(negative, spec) } else { "" });
    if spec.alt && base == 16 && magnitude != 0 {
        prefix.push_str(if upper { "0X" } else { "0x" });
    }
    pad(out, spec, &text::<T>(&prefix), &text::<T>(&digits), spec.precision.is_none());
}

/// A decimal exponent as Windows writes it: a sign and at least two digits
/// (three under the legacy option).
fn exponent(e: i32, upper: bool, three: bool) -> String {
    let width = if three { 3 } else { 2 };
    format!("{}{}{:0width$}", if upper { 'E' } else { 'e' }, if e < 0 { '-' } else { '+' }, e.unsigned_abs())
}

/// `%e`: `d.ddde+xx`.
fn exp_style(v: f64, precision: usize, alt: bool, upper: bool, three: bool) -> String {
    let s = format!("{v:.precision$e}");
    let (mantissa, e) = s.split_once('e').unwrap_or((&s, "0"));
    let e: i32 = e.parse().unwrap_or(0);
    let mut out = mantissa.to_string();
    if alt && precision == 0 {
        out.push('.');
    }
    out.push_str(&exponent(e, upper, three));
    out
}

/// `%g`: `%e` or `%f`, whichever suits, without trailing zeros.
fn general_style(v: f64, precision: Option<usize>, alt: bool, upper: bool, three: bool) -> String {
    let p = match precision {
        None => 6,
        Some(0) => 1,
        Some(p) => p,
    };
    let probe = format!("{v:.prec$e}", prec = p - 1);
    let x: i32 = probe.split_once('e').map_or(0, |(_, e)| e.parse().unwrap_or(0));
    let mut s = if (p as i32) > x && x >= -4 {
        let prec = (p as i32 - 1 - x) as usize;
        let mut f = format!("{v:.prec$}");
        if alt && prec == 0 {
            f.push('.');
        }
        f
    } else {
        exp_style(v, p - 1, alt, upper, three)
    };
    if !alt {
        let (mantissa, exp) = match s.find(['e', 'E']) {
            Some(i) => (s[..i].to_string(), s[i..].to_string()),
            None => (s.clone(), String::new()),
        };
        let mantissa = if mantissa.contains('.') {
            mantissa.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            mantissa
        };
        s = mantissa + &exp;
    }
    s
}

/// `%a`: `0x1.hhhhp+d`, 13 hex digits unless a precision says otherwise.
fn hex_style(v: f64, precision: Option<usize>, alt: bool, upper: bool) -> (String, String) {
    let bits = v.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i64;
    let mut fraction = bits & ((1 << 52) - 1);
    let (mut lead, exp) = match (biased, fraction) {
        (0, 0) => (0u64, 0i64),
        (0, _) => (0, -1022),
        _ => (1, biased - 1023),
    };
    let digits = precision.unwrap_or(13);
    let mut hex = if digits < 13 {
        let shift = (13 - digits) * 4;
        let half = 1u64 << (shift - 1);
        let rest = fraction & ((1u64 << shift) - 1);
        fraction >>= shift;
        // Round half to even.
        if rest > half || (rest == half && fraction & 1 == 1) {
            fraction += 1;
            if digits == 0 || fraction >> (digits * 4) != 0 {
                lead += 1;
                fraction &= if digits == 0 { 0 } else { (1u64 << (digits * 4)) - 1 };
            }
        }
        if digits == 0 { String::new() } else { format!("{fraction:0digits$x}") }
    } else {
        let mut h = format!("{fraction:013x}");
        h.push_str(&"0".repeat(digits - 13));
        h
    };
    if upper {
        hex = hex.to_uppercase();
    }
    let point = if digits > 0 || alt { "." } else { "" };
    let p = if upper { 'P' } else { 'p' };
    let body = format!("{lead}{point}{hex}{p}{}{}", if exp < 0 { '-' } else { '+' }, exp.unsigned_abs());
    (String::from(if upper { "0X" } else { "0x" }), body)
}

fn float<T: Out>(out: &mut Vec<T>, spec: &Spec, v: f64, conv: u8, options: u64) {
    let upper = conv.is_ascii_uppercase();
    let three = options & LEGACY_THREE_DIGIT_EXPONENTS != 0;
    if !v.is_finite() {
        let negative = v.is_sign_negative();
        let word = if v.is_infinite() {
            "inf"
        } else if negative && v.to_bits() & ((1 << 52) - 1) == 1 << 51 {
            "nan(ind)"
        } else if v.to_bits() & (1 << 51) == 0 {
            "nan(snan)"
        } else {
            "nan"
        };
        let word = if upper { word.to_uppercase() } else { word.to_string() };
        pad(out, spec, &text::<T>(sign_prefix(negative, spec)), &text::<T>(&word), false);
        return;
    }
    let negative = v.is_sign_negative();
    let a = v.abs();
    let (extra, body) = match conv.to_ascii_lowercase() {
        b'f' => {
            let p = spec.precision.unwrap_or(6);
            let mut s = format!("{a:.p$}");
            if spec.alt && p == 0 {
                s.push('.');
            }
            (String::new(), s)
        }
        b'e' => (String::new(), exp_style(a, spec.precision.unwrap_or(6), spec.alt, upper, three)),
        b'g' => (String::new(), general_style(a, spec.precision, spec.alt, upper, three)),
        _ => hex_style(a, spec.precision, spec.alt, upper),
    };
    let prefix = format!("{}{extra}", sign_prefix(negative, spec));
    pad(out, spec, &text::<T>(&prefix), &text::<T>(&body), true);
}

/// Formats `format` with `args` under `options`; `None` for a bad format.
///
/// # Safety
/// `format` is NUL-terminated; `args` holds what it asks for.
pub(crate) unsafe fn format<T: Out>(format: *const T, args: &mut VaList, options: u64) -> Option<Vec<T>> {
    // SAFETY: the caller's format string.
    let f = unsafe { units(format) };
    let at = |i: usize| f.get(i).map_or(0, |c| c.to_u32());
    let mut out = Vec::with_capacity(f.len() + 16);
    let mut i = 0;
    while i < f.len() {
        if at(i) != u32::from(b'%') {
            out.push(f[i]);
            i += 1;
            continue;
        }
        i += 1;
        let mut spec = Spec::default();
        loop {
            match at(i) {
                0x2d => spec.left = true,
                0x2b => spec.plus = true,
                0x20 => spec.space = true,
                0x23 => spec.alt = true,
                0x30 => spec.zero = true,
                _ => break,
            }
            i += 1;
        }
        if at(i) == u32::from(b'*') {
            // SAFETY: the caller's arguments.
            let w = unsafe { args.next() } as i32;
            if w < 0 {
                spec.left = true;
            }
            spec.width = w.unsigned_abs() as usize;
            i += 1;
        } else {
            while (0x30..=0x39).contains(&at(i)) {
                spec.width = spec.width.saturating_mul(10).saturating_add((at(i) - 0x30) as usize);
                i += 1;
            }
        }
        if at(i) == u32::from(b'.') {
            i += 1;
            if at(i) == u32::from(b'*') {
                // SAFETY: as above.
                let p = unsafe { args.next() } as i32;
                spec.precision = usize::try_from(p).ok();
                i += 1;
            } else {
                let mut p = 0usize;
                while (0x30..=0x39).contains(&at(i)) {
                    p = p.saturating_mul(10).saturating_add((at(i) - 0x30) as usize);
                    i += 1;
                }
                spec.precision = Some(p);
            }
        }
        let size = match at(i) as u8 {
            b'h' if at(i + 1) == u32::from(b'h') => {
                i += 2;
                Size::Char
            }
            b'h' => {
                i += 1;
                Size::Short
            }
            b'l' if at(i + 1) == u32::from(b'l') => {
                i += 2;
                Size::LongLong
            }
            b'l' => {
                i += 1;
                Size::Long
            }
            b'w' => {
                i += 1;
                Size::Wide
            }
            b'L' => {
                i += 1;
                Size::LongDouble
            }
            b'j' | b'z' | b't' => {
                i += 1;
                Size::Pointer
            }
            b'I' if at(i + 1) == u32::from(b'6') && at(i + 2) == u32::from(b'4') => {
                i += 3;
                Size::LongLong
            }
            b'I' if at(i + 1) == u32::from(b'3') && at(i + 2) == u32::from(b'2') => {
                i += 3;
                Size::Long
            }
            b'I' => {
                i += 1;
                Size::Pointer
            }
            _ => Size::Default,
        };
        let conv = at(i);
        i += 1;
        if conv > 0x7f {
            return None;
        }
        let conv = conv as u8;
        // SAFETY (for the rest): the caller's arguments, as the format says.
        match conv {
            b'%' => out.push(T::from_u32(u32::from(b'%'))),
            b'd' | b'i' => {
                let raw = unsafe { args.next() };
                let v: i64 = match size {
                    Size::Char => i64::from(raw as i8),
                    Size::Short => i64::from(raw as i16),
                    Size::LongLong | Size::Pointer | Size::LongDouble => raw as i64,
                    _ => i64::from(raw as i32),
                };
                integer(&mut out, &spec, v.unsigned_abs(), v < 0, 10, false, true);
            }
            b'u' | b'o' | b'x' | b'X' => {
                let raw = unsafe { args.next() };
                let v: u64 = match size {
                    Size::Char => u64::from(raw as u8),
                    Size::Short => u64::from(raw as u16),
                    Size::LongLong | Size::Pointer | Size::LongDouble => raw,
                    _ => u64::from(raw as u32),
                };
                let base = match conv {
                    b'o' => 8,
                    b'u' => 10,
                    _ => 16,
                };
                integer(&mut out, &spec, v, false, base, conv == b'X', false);
            }
            b'p' => {
                let v = unsafe { args.next() };
                let mut digits = format!("{v:016X}");
                if let Some(p) = spec.precision
                    && digits.len() < p
                {
                    digits.insert_str(0, &"0".repeat(p - digits.len()));
                }
                let prefix = if spec.alt { "0X" } else { "" };
                pad(&mut out, &spec, &text::<T>(prefix), &text::<T>(&digits), spec.precision.is_none());
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A' => {
                let v = f64::from_bits(unsafe { args.next() });
                float(&mut out, &spec, v, conv, options);
            }
            b'c' | b'C' => {
                let raw = unsafe { args.next() };
                let wide = char_is_wide::<T>(conv, size, options);
                let mut body = Vec::new();
                if wide {
                    T::push_wide(&mut body, &[raw as u16]);
                } else {
                    T::push_narrow(&mut body, &[raw as u8]);
                }
                pad(&mut out, &spec, &[], &body, false);
            }
            b's' | b'S' => {
                let p = unsafe { args.next_ptr::<c_void>() };
                let wide = char_is_wide::<T>(conv, size, options);
                let mut body = Vec::new();
                if p.is_null() {
                    let n = spec.precision.map_or(6, |p| p.min(6));
                    T::push_text(&mut body, &"(null)"[..n]);
                } else if wide {
                    let s = unsafe { limited(p.cast::<u16>(), spec.precision) };
                    T::push_wide(&mut body, s);
                } else {
                    let s = unsafe { limited(p.cast::<u8>(), spec.precision) };
                    T::push_narrow(&mut body, s);
                }
                pad(&mut out, &spec, &[], &body, false);
            }
            b'Z' => {
                // ANSI_STRING / UNICODE_STRING: lengths in bytes, then a buffer.
                let p = unsafe { args.next_ptr::<u8>() };
                let mut body = Vec::new();
                if p.is_null() {
                    T::push_text(&mut body, "(null)");
                } else {
                    let (length, buffer) = unsafe { (p.cast::<u16>().read_unaligned(), p.add(8).cast::<usize>().read_unaligned()) };
                    if size == Size::Long || size == Size::Wide {
                        let s = unsafe { std::slice::from_raw_parts(buffer as *const u16, usize::from(length) / 2) };
                        T::push_wide(&mut body, s);
                    } else {
                        let s = unsafe { std::slice::from_raw_parts(buffer as *const u8, usize::from(length)) };
                        T::push_narrow(&mut body, s);
                    }
                }
                pad(&mut out, &spec, &[], &body, false);
            }
            _ => return None, // %n (refused, as the UCRT does by default) and unknown conversions
        }
    }
    Some(out)
}

/// Whether a `%c`/`%s` argument is wide: `h` says narrow, `l`/`w` wide;
/// otherwise lower case is the function's own width (narrow in a wide
/// function without the legacy option) and upper case the other.
fn char_is_wide<T: Out>(conv: u8, size: Size, options: u64) -> bool {
    match size {
        Size::Short => false,
        Size::Long | Size::Wide => true,
        _ => {
            let natural = T::WIDE && options & LEGACY_WIDE_SPECIFIERS != 0;
            if conv.is_ascii_uppercase() { !natural } else { natural }
        }
    }
}

/// A string argument cut at its precision (and never read past it).
unsafe fn limited<'a, U: Unit>(p: *const U, precision: Option<usize>) -> &'a [U] {
    let max = precision.unwrap_or(usize::MAX);
    let mut n = 0;
    // SAFETY: the title's string, up to its NUL or the precision.
    while n < max && unsafe { *p.add(n) } != U::ZERO {
        n += 1;
    }
    // SAFETY: as above.
    unsafe { std::slice::from_raw_parts(p, n) }
}

/// Stores formatted text in a buffer by the `vsprintf`/`vsnprintf` rules
/// `options` choose.
unsafe fn store<T: Out>(options: u64, buf: *mut T, count: usize, text: Option<Vec<T>>, name: &str) -> i32 {
    if count != 0 && buf.is_null() {
        invalid_parameter(name);
        set_errno(EINVAL);
        return -1;
    }
    let Some(text) = text else {
        if count > 0 {
            // SAFETY: the title's buffer of `count` units.
            unsafe { *buf = T::ZERO };
        }
        invalid_parameter(name);
        set_errno(EINVAL);
        return -1;
    };
    let len = text.len();
    if buf.is_null() || count == 0 {
        return if options & STANDARD_SNPRINTF_BEHAVIOR != 0 || buf.is_null() { len as i32 } else { -1 };
    }
    let put = |n: usize, nul: Option<usize>| {
        // SAFETY: `n` and the NUL's index are inside the buffer of `count`.
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), buf, n);
            if let Some(at) = nul {
                *buf.add(at) = T::ZERO;
            }
        }
    };
    if options & STANDARD_SNPRINTF_BEHAVIOR != 0 {
        let n = len.min(count - 1);
        put(n, Some(n));
        return len as i32;
    }
    if len < count {
        put(len, Some(len));
        return len as i32;
    }
    if options & LEGACY_VSPRINTF_NULL_TERMINATION != 0 {
        put(count - 1, Some(count - 1));
        return -1;
    }
    if len == count {
        put(len, None);
        return len as i32;
    }
    put(count, None);
    -1
}

/// `vsprintf_s`: fits with its NUL, or the buffer is emptied and it fails.
unsafe fn store_s<T: Out>(buf: *mut T, count: usize, text: Option<Vec<T>>, name: &str) -> i32 {
    if buf.is_null() || count == 0 {
        invalid_parameter(name);
        set_errno(EINVAL);
        return -1;
    }
    match text {
        Some(text) if text.len() < count => {
            // SAFETY: the buffer holds the text and its NUL.
            unsafe {
                std::ptr::copy_nonoverlapping(text.as_ptr(), buf, text.len());
                *buf.add(text.len()) = T::ZERO;
            }
            text.len() as i32
        }
        other => {
            // SAFETY: the buffer holds at least one unit.
            unsafe { *buf = T::ZERO };
            invalid_parameter(name);
            set_errno(if other.is_some() { ERANGE } else { EINVAL });
            -1
        }
    }
}

/// `vsnprintf_s`: at most `max` units (`_TRUNCATE`: as many as fit).
unsafe fn store_ns<T: Out>(buf: *mut T, count: usize, max: usize, text: Option<Vec<T>>, name: &str) -> i32 {
    if max == 0 && buf.is_null() && count == 0 {
        return 0;
    }
    if buf.is_null() || count == 0 {
        invalid_parameter(name);
        set_errno(EINVAL);
        return -1;
    }
    let Some(text) = text else {
        // SAFETY: the buffer holds at least one unit.
        unsafe { *buf = T::ZERO };
        invalid_parameter(name);
        set_errno(EINVAL);
        return -1;
    };
    let len = text.len();
    let put = |n: usize| {
        // SAFETY: `n < count`.
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), buf, n);
            *buf.add(n) = T::ZERO;
        }
    };
    if len < count && len <= max {
        put(len);
        return len as i32;
    }
    if max == TRUNCATE || max < count {
        let n = len.min(count - 1).min(max);
        put(n);
        return if n < len { -1 } else { len as i32 };
    }
    // SAFETY: as above.
    unsafe { *buf = T::ZERO };
    invalid_parameter(name);
    set_errno(ERANGE);
    -1
}

unsafe extern "win64" fn __stdio_common_vsprintf(
    options: u64,
    buf: *mut u8,
    count: usize,
    fmt: *const u8,
    _locale: usize,
    args: *const c_void,
) -> i32 {
    if fmt.is_null() {
        invalid_parameter("vsprintf");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's format, arguments and buffer.
    unsafe {
        let text = format(fmt, &mut VaList::new(args), options);
        store(options, buf, count, text, "vsprintf")
    }
}

unsafe extern "win64" fn __stdio_common_vswprintf(
    options: u64,
    buf: *mut u16,
    count: usize,
    fmt: *const u16,
    _locale: usize,
    args: *const c_void,
) -> i32 {
    if fmt.is_null() {
        invalid_parameter("vswprintf");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's format, arguments and buffer.
    unsafe {
        let text = format(fmt, &mut VaList::new(args), options);
        store(options, buf, count, text, "vswprintf")
    }
}

unsafe extern "win64" fn __stdio_common_vsprintf_s(
    options: u64,
    buf: *mut u8,
    count: usize,
    fmt: *const u8,
    _locale: usize,
    args: *const c_void,
) -> i32 {
    if fmt.is_null() {
        invalid_parameter("vsprintf_s");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's format, arguments and buffer.
    unsafe { store_s(buf, count, format(fmt, &mut VaList::new(args), options), "vsprintf_s") }
}

unsafe extern "win64" fn __stdio_common_vswprintf_s(
    options: u64,
    buf: *mut u16,
    count: usize,
    fmt: *const u16,
    _locale: usize,
    args: *const c_void,
) -> i32 {
    if fmt.is_null() {
        invalid_parameter("vswprintf_s");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's format, arguments and buffer.
    unsafe { store_s(buf, count, format(fmt, &mut VaList::new(args), options), "vswprintf_s") }
}

unsafe extern "win64" fn __stdio_common_vsnprintf_s(
    options: u64,
    buf: *mut u8,
    count: usize,
    max: usize,
    fmt: *const u8,
    _locale: usize,
    args: *const c_void,
) -> i32 {
    if fmt.is_null() {
        invalid_parameter("vsnprintf_s");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's format, arguments and buffer.
    unsafe { store_ns(buf, count, max, format(fmt, &mut VaList::new(args), options), "vsnprintf_s") }
}

unsafe extern "win64" fn __stdio_common_vsnwprintf_s(
    options: u64,
    buf: *mut u16,
    count: usize,
    max: usize,
    fmt: *const u16,
    _locale: usize,
    args: *const c_void,
) -> i32 {
    if fmt.is_null() {
        invalid_parameter("vsnwprintf_s");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's format, arguments and buffer.
    unsafe { store_ns(buf, count, max, format(fmt, &mut VaList::new(args), options), "vsnwprintf_s") }
}

unsafe extern "win64" fn __stdio_common_vfprintf(
    options: u64,
    file: *mut c_void,
    fmt: *const u8,
    _locale: usize,
    args: *const c_void,
) -> i32 {
    if fmt.is_null() || file.is_null() {
        invalid_parameter("vfprintf");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's format, arguments and stream.
    unsafe {
        let Some(text) = format(fmt, &mut VaList::new(args), options) else {
            set_errno(EINVAL);
            return -1;
        };
        if super::stdio::write_stream(file, &text) { text.len() as i32 } else { -1 }
    }
}

unsafe extern "win64" fn __stdio_common_vfwprintf(
    options: u64,
    file: *mut c_void,
    fmt: *const u16,
    _locale: usize,
    args: *const c_void,
) -> i32 {
    if fmt.is_null() || file.is_null() {
        invalid_parameter("vfwprintf");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's format, arguments and stream.
    unsafe {
        let Some(text) = format(fmt, &mut VaList::new(args), options) else {
            set_errno(EINVAL);
            return -1;
        };
        if super::stdio::write_stream(file, &utf16_to_utf8(&text)) { text.len() as i32 } else { -1 }
    }
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: __stdio_common_vsprintf, __stdio_common_vswprintf, __stdio_common_vsprintf_s,
        __stdio_common_vswprintf_s, __stdio_common_vsnprintf_s, __stdio_common_vsnwprintf_s,
        __stdio_common_vfprintf, __stdio_common_vfwprintf);
    // The `_p` (positional) and `_s` stream forms format the same way here.
    let aliases: &[(&'static str, &'static str)] = &[
        ("__stdio_common_vsprintf_p", "__stdio_common_vsprintf"),
        ("__stdio_common_vswprintf_p", "__stdio_common_vswprintf"),
        ("__stdio_common_vfprintf_s", "__stdio_common_vfprintf"),
        ("__stdio_common_vfprintf_p", "__stdio_common_vfprintf"),
        ("__stdio_common_vfwprintf_s", "__stdio_common_vfwprintf"),
        ("__stdio_common_vfwprintf_p", "__stdio_common_vfwprintf"),
    ];
    for &(alias, name) in aliases {
        let at = t[name];
        t.insert(alias, at);
    }
}
