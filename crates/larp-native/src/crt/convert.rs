//! Numbers to and from text: `strtol`, `strtod`, `atoi`, `_itoa_s` and
//! their wide twins. `long` is 32 bits, as on Windows.

use std::ffi::c_char;

use super::errno::{EINVAL, ERANGE};
use super::string::Unit;
use super::{Table, exports, invalid_parameter, set_errno};

fn is_space(c: u32) -> bool {
    matches!(c, 0x20 | 0x09..=0x0d)
}

fn digit(c: u32, base: u32) -> Option<u32> {
    let d = match c {
        0x30..=0x39 => c - 0x30,
        0x61..=0x7a => c - 0x61 + 10,
        0x41..=0x5a => c - 0x41 + 10,
        _ => return None,
    };
    (d < base).then_some(d)
}

/// What an integer parse found.
pub(crate) struct Parsed {
    /// The magnitude, saturated at `u64::MAX`.
    pub magnitude: u64,
    pub negative: bool,
    /// Whether the magnitude overflowed 64 bits.
    pub overflow: bool,
    /// Units consumed (0: no number).
    pub end: usize,
}

/// Parses an integer the way `strtol` does: spaces, a sign, a `0x` or `0`
/// prefix by base, digits.
///
/// # Safety
/// `s` is a NUL-terminated string.
pub(crate) unsafe fn parse_integer<T: Unit>(s: *const T, base: u32) -> Parsed {
    // SAFETY: read up to the NUL.
    let at = |i: usize| unsafe { (*s.add(i)).to_u32() };
    let mut i = 0;
    while is_space(at(i)) {
        i += 1;
    }
    let mut negative = false;
    if at(i) == u32::from(b'-') || at(i) == u32::from(b'+') {
        negative = at(i) == u32::from(b'-');
        i += 1;
    }
    let mut base = base;
    let hex_prefix = at(i) == u32::from(b'0') && (at(i + 1) | 0x20) == u32::from(b'x') && digit(at(i + 2), 16).is_some();
    if (base == 0 || base == 16) && hex_prefix {
        base = 16;
        i += 2;
    } else if base == 0 {
        base = if at(i) == u32::from(b'0') { 8 } else { 10 };
    }
    let fail = Parsed { magnitude: 0, negative: false, overflow: false, end: 0 };
    if !(2..=36).contains(&base) {
        return fail;
    }
    let start = i;
    let (mut magnitude, mut overflow) = (0u64, false);
    while let Some(d) = digit(at(i), base) {
        match magnitude.checked_mul(u64::from(base)).and_then(|m| m.checked_add(u64::from(d))) {
            Some(m) => magnitude = m,
            None => {
                overflow = true;
                magnitude = u64::MAX;
            }
        }
        i += 1;
    }
    if i == start {
        return fail;
    }
    Parsed { magnitude, negative, overflow, end: i }
}

/// A signed parse clamped to `[min, max]`, with `ERANGE` on overflow.
fn signed(p: &Parsed, min: i64, max: i64) -> i64 {
    let limit = if p.negative { min.unsigned_abs() } else { max as u64 };
    if p.overflow || p.magnitude > limit {
        set_errno(ERANGE);
        return if p.negative { min } else { max };
    }
    if p.negative { (p.magnitude as i64).wrapping_neg() } else { p.magnitude as i64 }
}

/// An unsigned parse clamped to `max` (a negative sign negates, as C says).
fn unsigned(p: &Parsed, max: u64) -> u64 {
    if p.overflow || p.magnitude > max {
        set_errno(ERANGE);
        return max;
    }
    if p.negative { p.magnitude.wrapping_neg() & max } else { p.magnitude }
}

unsafe fn set_end<T: Unit>(end: *mut *mut T, s: *const T, consumed: usize) {
    if !end.is_null() {
        // SAFETY: the title's out parameter; `consumed` is inside `s`.
        unsafe { *end = s.add(consumed).cast_mut() };
    }
}

macro_rules! strto_signed {
    ($($name:ident: $unit:ty => $ret:ty),* $(,)?) => {$(
        unsafe extern "win64" fn $name(s: *const $unit, end: *mut *mut $unit, base: i32) -> $ret {
            if s.is_null() || !(base == 0 || (2..=36).contains(&base)) {
                invalid_parameter(stringify!($name));
                set_errno(EINVAL);
                return 0;
            }
            // SAFETY: the title's string and out parameter.
            unsafe {
                let p = parse_integer(s, base as u32);
                set_end(end, s, p.end);
                signed(&p, <$ret>::MIN as i64, <$ret>::MAX as i64) as $ret
            }
        }
    )*};
}

macro_rules! strto_unsigned {
    ($($name:ident: $unit:ty => $ret:ty),* $(,)?) => {$(
        unsafe extern "win64" fn $name(s: *const $unit, end: *mut *mut $unit, base: i32) -> $ret {
            if s.is_null() || !(base == 0 || (2..=36).contains(&base)) {
                invalid_parameter(stringify!($name));
                set_errno(EINVAL);
                return 0;
            }
            // SAFETY: the title's string and out parameter.
            unsafe {
                let p = parse_integer(s, base as u32);
                set_end(end, s, p.end);
                unsigned(&p, <$ret>::MAX as u64) as $ret
            }
        }
    )*};
}

strto_signed! {
    strtol: u8 => i32,
    strtoll: u8 => i64,
    wcstol: u16 => i32,
    wcstoll: u16 => i64,
}

strto_unsigned! {
    strtoul: u8 => u32,
    strtoull: u8 => u64,
    wcstoul: u16 => u32,
    wcstoull: u16 => u64,
}

macro_rules! ato {
    ($($name:ident: $unit:ty => $ret:ty),* $(,)?) => {$(
        unsafe extern "win64" fn $name(s: *const $unit) -> $ret {
            if s.is_null() {
                invalid_parameter(stringify!($name));
                set_errno(EINVAL);
                return 0;
            }
            // SAFETY: the title's string.
            let p = unsafe { parse_integer(s, 10) };
            signed(&p, <$ret>::MIN as i64, <$ret>::MAX as i64) as $ret
        }
    )*};
}

ato! {
    atoi: u8 => i32,
    atoll: u8 => i64,
    _wtoi: u16 => i32,
    _wtoll: u16 => i64,
}

// --- floating point ---------------------------------------------------------

/// Parses a floating-point number the way `strtod` does: decimal (with an
/// exponent), hexadecimal (`0x1.8p3`), `inf`, `infinity`, `nan`, `nan(...)`.
/// `(value, units consumed, out of range)`.
///
/// # Safety
/// `s` is a NUL-terminated string.
pub(crate) unsafe fn parse_float<T: Unit>(s: *const T) -> (f64, usize, bool) {
    // SAFETY: read up to the NUL.
    let at = |i: usize| unsafe { (*s.add(i)).to_u32() };
    let lower = |i: usize| at(i) | 0x20;
    let matches = |i: usize, word: &str| word.bytes().enumerate().all(|(k, b)| lower(i + k) == u32::from(b));
    let mut i = 0;
    while is_space(at(i)) {
        i += 1;
    }
    let mut negative = false;
    if at(i) == u32::from(b'-') || at(i) == u32::from(b'+') {
        negative = at(i) == u32::from(b'-');
        i += 1;
    }
    let sign = |v: f64| if negative { -v } else { v };
    if matches(i, "infinity") {
        return (sign(f64::INFINITY), i + 8, false);
    }
    if matches(i, "inf") {
        return (sign(f64::INFINITY), i + 3, false);
    }
    if matches(i, "nan") {
        let mut j = i + 3;
        if at(j) == u32::from(b'(') {
            let mut k = j + 1;
            while at(k) != 0 && (digit(at(k), 36).is_some() || at(k) == u32::from(b'_')) {
                k += 1;
            }
            if at(k) == u32::from(b')') {
                j = k + 1;
            }
        }
        return (sign(f64::NAN), j, false);
    }
    if at(i) == u32::from(b'0') && lower(i + 1) == u32::from(b'x') {
        if let Some((v, used, range)) = parse_hex_float(&at, i + 2) {
            return (sign(v), used, range);
        }
        // "0x" with no hex digits: the "0" alone.
        return (sign(0.0), i + 1, false);
    }
    // Decimal: collect the text Rust's parser takes.
    let mut text = String::new();
    let mut j = i;
    let mut digits = 0;
    while (0x30..=0x39).contains(&at(j)) {
        text.push(at(j) as u8 as char);
        j += 1;
        digits += 1;
    }
    if at(j) == u32::from(b'.') {
        text.push('.');
        j += 1;
        while (0x30..=0x39).contains(&at(j)) {
            text.push(at(j) as u8 as char);
            j += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return (0.0, 0, false);
    }
    if lower(j) == u32::from(b'e') {
        let mut k = j + 1;
        let mut exp = String::from("e");
        if at(k) == u32::from(b'-') || at(k) == u32::from(b'+') {
            exp.push(at(k) as u8 as char);
            k += 1;
        }
        if (0x30..=0x39).contains(&at(k)) {
            while (0x30..=0x39).contains(&at(k)) {
                exp.push(at(k) as u8 as char);
                k += 1;
            }
            text.push_str(&exp);
            j = k;
        }
    }
    let v: f64 = text.parse().unwrap_or(0.0);
    let all_zero = !text.split(['e', 'E']).next().unwrap_or("").bytes().any(|b| (b'1'..=b'9').contains(&b));
    let range = v.is_infinite() || (v == 0.0 && !all_zero);
    (sign(v), j, range)
}

/// Hex digits, an optional point and a binary exponent, after `0x`.
fn parse_hex_float(at: &dyn Fn(usize) -> u32, start: usize) -> Option<(f64, usize, bool)> {
    let mut j = start;
    let mut mantissa: u64 = 0;
    let mut exp: i64 = 0;
    let mut any = false;
    let mut seen_point = false;
    loop {
        let c = at(j);
        if c == u32::from(b'.') && !seen_point {
            seen_point = true;
            j += 1;
            continue;
        }
        let Some(d) = digit(c, 16) else { break };
        any = true;
        if mantissa >> 56 == 0 {
            mantissa = (mantissa << 4) | u64::from(d);
            if seen_point {
                exp -= 4;
            }
        } else if !seen_point {
            exp += 4; // digits past what 64 bits keep
        }
        j += 1;
    }
    if !any {
        return None;
    }
    if at(j) | 0x20 == u32::from(b'p') {
        let mut k = j + 1;
        let mut neg = false;
        if at(k) == u32::from(b'-') || at(k) == u32::from(b'+') {
            neg = at(k) == u32::from(b'-');
            k += 1;
        }
        if (0x30..=0x39).contains(&at(k)) {
            let mut e: i64 = 0;
            while (0x30..=0x39).contains(&at(k)) {
                e = (e * 10 + i64::from(at(k) - 0x30)).min(100_000);
                k += 1;
            }
            exp += if neg { -e } else { e };
            j = k;
        }
    }
    let v = (mantissa as f64) * 2f64.powi(exp.clamp(-2000, 2000) as i32);
    let range = v.is_infinite() || (v == 0.0 && mantissa != 0);
    Some((v, j, range))
}

unsafe fn strto_float<T: Unit>(s: *const T, end: *mut *mut T, name: &str) -> f64 {
    if s.is_null() {
        invalid_parameter(name);
        set_errno(EINVAL);
        return 0.0;
    }
    // SAFETY: the title's string and out parameter.
    unsafe {
        let (v, used, range) = parse_float(s);
        set_end(end, s, used);
        if range {
            set_errno(ERANGE);
        }
        v
    }
}

unsafe extern "win64" fn strtod(s: *const c_char, end: *mut *mut c_char) -> f64 {
    // SAFETY: as `strto_float`.
    unsafe { strto_float(s.cast::<u8>(), end.cast::<*mut u8>(), "strtod") }
}

unsafe extern "win64" fn strtof(s: *const c_char, end: *mut *mut c_char) -> f32 {
    // SAFETY: as `strto_float`.
    let v = unsafe { strto_float(s.cast::<u8>(), end.cast::<*mut u8>(), "strtof") };
    let f = v as f32;
    if f.is_infinite() && v.is_finite() {
        set_errno(ERANGE);
    }
    f
}

unsafe extern "win64" fn wcstod(s: *const u16, end: *mut *mut u16) -> f64 {
    // SAFETY: as `strto_float`.
    unsafe { strto_float(s, end, "wcstod") }
}

unsafe extern "win64" fn wcstof(s: *const u16, end: *mut *mut u16) -> f32 {
    // SAFETY: as `strto_float`.
    unsafe { strto_float(s, end, "wcstof") as f32 }
}

unsafe extern "win64" fn atof(s: *const c_char) -> f64 {
    // SAFETY: as `strto_float`.
    unsafe { strto_float(s.cast::<u8>(), std::ptr::null_mut(), "atof") }
}

unsafe extern "win64" fn _wtof(s: *const u16) -> f64 {
    // SAFETY: as `strto_float`.
    unsafe { strto_float(s, std::ptr::null_mut(), "_wtof") }
}

// --- integers to text -------------------------------------------------------

/// Writes `value` (negative if `negative`) in `base` into `buf` of `size`
/// units, NUL-terminated.
unsafe fn to_text<T: Unit>(magnitude: u64, negative: bool, buf: *mut T, size: usize, base: i32, name: &str) -> i32 {
    if buf.is_null() || size == 0 {
        invalid_parameter(name);
        set_errno(EINVAL);
        return EINVAL;
    }
    if !(2..=36).contains(&base) {
        // SAFETY: `buf` holds `size >= 1` units.
        unsafe { *buf = T::ZERO };
        invalid_parameter(name);
        set_errno(EINVAL);
        return EINVAL;
    }
    let mut digits = Vec::new();
    let mut m = magnitude;
    loop {
        let d = (m % base as u64) as u32;
        digits.push(if d < 10 { 0x30 + d } else { 0x61 + d - 10 });
        m /= base as u64;
        if m == 0 {
            break;
        }
    }
    if negative {
        digits.push(u32::from(b'-'));
    }
    if digits.len() >= size {
        // SAFETY: as above.
        unsafe { *buf = T::ZERO };
        invalid_parameter(name);
        set_errno(ERANGE);
        return ERANGE;
    }
    // SAFETY: `buf` holds `size > digits.len()` units.
    unsafe {
        for (i, &c) in digits.iter().rev().enumerate() {
            *buf.add(i) = T::from_u32(c);
        }
        *buf.add(digits.len()) = T::ZERO;
    }
    0
}

/// Windows writes negative numbers with a sign in base 10 only; in other
/// bases it writes the two's complement of the type's width.
fn split(value: i64, base: i32, bits: u32) -> (u64, bool) {
    if base == 10 && value < 0 {
        (value.unsigned_abs(), true)
    } else if bits == 32 {
        (u64::from(value as u32), false)
    } else {
        (value as u64, false)
    }
}

macro_rules! itoa_s {
    ($($name:ident: $arg:ty, $unit:ty, $bits:expr, $signed:expr),* $(,)?) => {$(
        unsafe extern "win64" fn $name(value: $arg, buf: *mut $unit, size: usize, base: i32) -> i32 {
            let (m, neg) = if $signed { split(value as i64, base, $bits) } else { (value as u64, false) };
            // SAFETY: the title's buffer of `size` units.
            unsafe { to_text(m, neg, buf, size, base, stringify!($name)) }
        }
    )*};
}

itoa_s! {
    _itoa_s: i32, u8, 32, true,
    _ltoa_s: i32, u8, 32, true,
    _ultoa_s: u32, u8, 32, false,
    _i64toa_s: i64, u8, 64, true,
    _ui64toa_s: u64, u8, 64, false,
    _itow_s: i32, u16, 32, true,
    _ltow_s: i32, u16, 32, true,
    _ultow_s: u32, u16, 32, false,
    _i64tow_s: i64, u16, 64, true,
    _ui64tow_s: u64, u16, 64, false,
}

macro_rules! itoa {
    ($($name:ident => $safe:ident: $arg:ty, $unit:ty),* $(,)?) => {$(
        unsafe extern "win64" fn $name(value: $arg, buf: *mut $unit, base: i32) -> *mut $unit {
            // Room for any 64-bit number in base 2, its sign and NUL.
            // SAFETY: the title's buffer, which the unchecked form trusts.
            unsafe { $safe(value, buf, 66, base) };
            buf
        }
    )*};
}

itoa! {
    _itoa => _itoa_s: i32, u8,
    _ltoa => _ltoa_s: i32, u8,
    _ultoa => _ultoa_s: u32, u8,
    _i64toa => _i64toa_s: i64, u8,
    _ui64toa => _ui64toa_s: u64, u8,
    _itow => _itow_s: i32, u16,
    _ltow => _ltow_s: i32, u16,
    _ultow => _ultow_s: u32, u16,
    _i64tow => _i64tow_s: i64, u16,
    _ui64tow => _ui64tow_s: u64, u16,
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: strtol, strtoll, wcstol, wcstoll, strtoul, strtoull, wcstoul, wcstoull, atoi, atoll, _wtoi, _wtoll,
        strtod, strtof, wcstod, wcstof, atof, _wtof, _itoa_s, _ltoa_s, _ultoa_s, _i64toa_s, _ui64toa_s, _itow_s,
        _ltow_s, _ultow_s, _i64tow_s, _ui64tow_s, _itoa, _ltoa, _ultoa, _i64toa, _ui64toa, _itow, _ltow, _ultow,
        _i64tow, _ui64tow);
    let aliases: &[(&'static str, usize)] = &[
        ("atol", atoi as *const () as usize),
        ("_atoi64", atoll as *const () as usize),
        ("_wtol", _wtoi as *const () as usize),
        ("_wtoi64", _wtoll as *const () as usize),
        ("_strtoi64", strtoll as *const () as usize),
        ("_strtoui64", strtoull as *const () as usize),
        ("strtoimax", strtoll as *const () as usize),
        ("strtoumax", strtoull as *const () as usize),
        ("_wcstoi64", wcstoll as *const () as usize),
        ("_wcstoui64", wcstoull as *const () as usize),
        ("wcstoimax", wcstoll as *const () as usize),
        ("wcstoumax", wcstoull as *const () as usize),
        ("strtold", strtod as *const () as usize),
        ("wcstold", wcstod as *const () as usize),
        ("_strtol_l", strtol as *const () as usize),
        ("_strtoul_l", strtoul as *const () as usize),
        ("_strtoll_l", strtoll as *const () as usize),
        ("_strtoull_l", strtoull as *const () as usize),
        ("_strtoi64_l", strtoll as *const () as usize),
        ("_strtoui64_l", strtoull as *const () as usize),
        ("_wcstol_l", wcstol as *const () as usize),
        ("_wcstoul_l", wcstoul as *const () as usize),
        ("_wcstoll_l", wcstoll as *const () as usize),
        ("_wcstoull_l", wcstoull as *const () as usize),
        ("_wcstoi64_l", wcstoll as *const () as usize),
        ("_wcstoui64_l", wcstoull as *const () as usize),
        ("_strtod_l", strtod as *const () as usize),
        ("_strtof_l", strtof as *const () as usize),
        ("_strtold_l", strtod as *const () as usize),
        ("_wcstod_l", wcstod as *const () as usize),
        ("_wcstof_l", wcstof as *const () as usize),
        ("_wcstold_l", wcstod as *const () as usize),
        ("_atoi_l", atoi as *const () as usize),
        ("_atol_l", atoi as *const () as usize),
        ("_atoll_l", atoll as *const () as usize),
        ("_atoi64_l", atoll as *const () as usize),
        ("_atof_l", atof as *const () as usize),
        ("_wtoi_l", _wtoi as *const () as usize),
        ("_wtol_l", _wtoi as *const () as usize),
        ("_wtoll_l", _wtoll as *const () as usize),
        ("_wtoi64_l", _wtoll as *const () as usize),
        ("_wtof_l", _wtof as *const () as usize),
    ];
    t.extend(aliases.iter().copied());
}
