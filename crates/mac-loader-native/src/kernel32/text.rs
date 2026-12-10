//! Text: code-page conversion (`MultiByteToWideChar`,
//! `WideCharToMultiByte`), string comparison and mapping, the locale
//! (`en-US`), and `FormatMessage`.
//!
//! The title's ANSI and OEM code page is UTF-8 (65001), as the C runtime's
//! is; Windows-1252, Latin-1 and ASCII convert too.

use std::ffi::c_char;

use super::{Table, error, fail, text_a, text_w};
use crate::crt::{exports, to_lower_wide, to_upper_wide, units, wide_class};

// --- code pages --------------------------------------------------------------------

const CP_ACP: u32 = 0;
const CP_OEMCP: u32 = 1;
const CP_MACCP: u32 = 2;
const CP_THREAD_ACP: u32 = 3;
const CP_UTF8: u32 = 65001;
const CP_1252: u32 = 1252;
const CP_LATIN1: u32 = 28591;
const CP_ASCII: u32 = 20127;
const MB_ERR_INVALID_CHARS: u32 = 0x8;
const WC_ERR_INVALID_CHARS: u32 = 0x80;

/// Windows-1252's characters at 0x80..=0x9f (the rest are Latin-1's).
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x008D,
    0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A,
    0x0153, 0x009D, 0x017E, 0x0178,
];

fn is_utf8(cp: u32) -> bool {
    matches!(cp, CP_ACP | CP_OEMCP | CP_MACCP | CP_THREAD_ACP | CP_UTF8)
}

/// Bytes of code page `cp` as UTF-16; `Err` with the Windows error.
fn decode(cp: u32, bytes: &[u8], strict: bool) -> Result<Vec<u16>, u32> {
    match cp {
        cp if is_utf8(cp) => {
            if strict {
                crate::crt::utf8_to_utf16(bytes).ok_or(error::NO_UNICODE_TRANSLATION)
            } else {
                Ok(String::from_utf8_lossy(bytes).encode_utf16().collect())
            }
        }
        CP_1252 => Ok(bytes
            .iter()
            .map(|&b| if (0x80..0xa0).contains(&b) { CP1252_HIGH[b as usize - 0x80] } else { u16::from(b) })
            .collect()),
        CP_LATIN1 => Ok(bytes.iter().map(|&b| u16::from(b)).collect()),
        CP_ASCII => Ok(bytes.iter().map(|&b| if b < 0x80 { u16::from(b) } else { u16::from(b'?') }).collect()),
        _ => Err(error::INVALID_PARAMETER),
    }
}

/// UTF-16 as code page `cp`; whether a default character was used.
fn encode(cp: u32, units: &[u16], strict: bool, default: u8) -> Result<(Vec<u8>, bool), u32> {
    if is_utf8(cp) {
        if strict && char::decode_utf16(units.iter().copied()).any(|c| c.is_err()) {
            return Err(error::NO_UNICODE_TRANSLATION);
        }
        return Ok((String::from_utf16_lossy(units).into_bytes(), false));
    }
    let mut used = false;
    let bytes = units
        .iter()
        .map(|&u| {
            let mapped = match cp {
                CP_ASCII => (u < 0x80).then_some(u as u8),
                CP_LATIN1 => (u < 0x100).then_some(u as u8),
                CP_1252 => match u {
                    0..0x80 | 0xa0..0x100 => Some(u as u8),
                    _ => CP1252_HIGH.iter().position(|&c| c == u).map(|i| 0x80 + i as u8),
                },
                _ => None,
            };
            mapped.unwrap_or_else(|| {
                used = true;
                default
            })
        })
        .collect();
    match cp {
        CP_ASCII | CP_LATIN1 | CP_1252 => Ok((bytes, used)),
        _ => Err(error::INVALID_PARAMETER),
    }
}

unsafe extern "win64" fn MultiByteToWideChar(
    cp: u32,
    flags: u32,
    source: *const u8,
    length: i32,
    out: *mut u16,
    size: i32,
) -> i32 {
    if source.is_null() || length == 0 || size < 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    // SAFETY: the caller's string: NUL-terminated (its NUL converted too)
    // or of `length` bytes.
    let bytes = unsafe {
        if length < 0 {
            let s = units(source);
            std::slice::from_raw_parts(source, s.len() + 1)
        } else {
            std::slice::from_raw_parts(source, length as usize)
        }
    };
    let converted = match decode(cp, bytes, flags & MB_ERR_INVALID_CHARS != 0) {
        Ok(c) => c,
        Err(e) => return fail(e, 0),
    };
    if size == 0 {
        return converted.len() as i32;
    }
    if converted.len() > size as usize {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    // SAFETY: the caller's buffer of `size` units.
    unsafe { std::ptr::copy_nonoverlapping(converted.as_ptr(), out, converted.len()) };
    converted.len() as i32
}

unsafe extern "win64" fn WideCharToMultiByte(
    cp: u32,
    flags: u32,
    source: *const u16,
    length: i32,
    out: *mut u8,
    size: i32,
    default: *const c_char,
    used_default: *mut i32,
) -> i32 {
    if source.is_null() || length == 0 || size < 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    // SAFETY: as above.
    let wide = unsafe {
        if length < 0 {
            let s = units(source);
            std::slice::from_raw_parts(source, s.len() + 1)
        } else {
            std::slice::from_raw_parts(source, length as usize)
        }
    };
    // SAFETY: the caller's default character, if any.
    let default_byte = if default.is_null() { b'?' } else { unsafe { *default as u8 } };
    let (converted, used) = match encode(cp, wide, flags & WC_ERR_INVALID_CHARS != 0, default_byte) {
        Ok(c) => c,
        Err(e) => return fail(e, 0),
    };
    if !used_default.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *used_default = i32::from(used) };
    }
    if size == 0 {
        return converted.len() as i32;
    }
    if converted.len() > size as usize {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    // SAFETY: the caller's buffer of `size` bytes.
    unsafe { std::ptr::copy_nonoverlapping(converted.as_ptr(), out, converted.len()) };
    converted.len() as i32
}

unsafe extern "win64" fn GetACP() -> u32 {
    CP_UTF8
}

unsafe extern "win64" fn IsValidCodePage(cp: u32) -> i32 {
    i32::from(matches!(cp, CP_UTF8 | CP_1252 | CP_LATIN1 | CP_ASCII))
}

/// `CPINFO`: the longest character, the default character, lead bytes.
unsafe extern "win64" fn GetCPInfo(cp: u32, info: *mut u8) -> i32 {
    let max = match cp {
        cp if is_utf8(cp) => 4,
        CP_1252 | CP_LATIN1 | CP_ASCII => 1,
        _ => return fail(error::INVALID_PARAMETER, 0),
    };
    // SAFETY: the caller's 20-byte structure.
    unsafe {
        std::ptr::write_bytes(info, 0, 20);
        info.cast::<u32>().write_unaligned(max);
        info.add(4).write(b'?');
    }
    1
}

// --- strings ---------------------------------------------------------------------

unsafe extern "win64" fn lstrlenW(s: *const u16) -> i32 {
    // SAFETY: the title's string, if any.
    if s.is_null() { 0 } else { unsafe { units(s) }.len() as i32 }
}

unsafe extern "win64" fn lstrlenA(s: *const u8) -> i32 {
    // SAFETY: as above.
    if s.is_null() { 0 } else { unsafe { units(s) }.len() as i32 }
}

unsafe extern "win64" fn lstrcpyW(to: *mut u16, from: *const u16) -> *mut u16 {
    // SAFETY: the title's strings; `to` holds `from` and its NUL.
    unsafe {
        let s = units(from);
        std::ptr::copy(s.as_ptr(), to, s.len());
        *to.add(s.len()) = 0;
    }
    to
}

unsafe extern "win64" fn lstrcpyA(to: *mut u8, from: *const u8) -> *mut u8 {
    // SAFETY: as above.
    unsafe {
        let s = units(from);
        std::ptr::copy(s.as_ptr(), to, s.len());
        *to.add(s.len()) = 0;
    }
    to
}

unsafe extern "win64" fn lstrcpynW(to: *mut u16, from: *const u16, max: i32) -> *mut u16 {
    if max <= 0 {
        return to;
    }
    // SAFETY: the title's strings; `to` holds `max` units.
    unsafe {
        let s = units(from);
        let n = s.len().min(max as usize - 1);
        std::ptr::copy(s.as_ptr(), to, n);
        *to.add(n) = 0;
    }
    to
}

unsafe extern "win64" fn lstrcatW(to: *mut u16, from: *const u16) -> *mut u16 {
    // SAFETY: as lstrcpyW, after `to`'s own string.
    unsafe { lstrcpyW(to.add(units(to).len()), from) };
    to
}

/// Folds a UTF-16 unit for comparisons without case (upper case, as
/// Windows' ordinal comparisons fold).
fn fold(u: u16) -> u16 {
    to_upper_wide(u32::from(u)) as u16
}

/// `CSTR_LESS_THAN` 1, `CSTR_EQUAL` 2, `CSTR_GREATER_THAN` 3.
fn cstr(order: std::cmp::Ordering) -> i32 {
    order as i32 + 2
}

/// A title's wide string of `length` units, or up to its NUL if negative.
unsafe fn counted<'a>(s: *const u16, length: i32) -> &'a [u16] {
    // SAFETY: the caller's string.
    unsafe { if length < 0 { units(s) } else { std::slice::from_raw_parts(s, length as usize) } }
}

unsafe extern "win64" fn CompareStringOrdinal(
    a: *const u16,
    a_len: i32,
    b: *const u16,
    b_len: i32,
    ignore_case: i32,
) -> i32 {
    if a.is_null() || b.is_null() {
        return fail(error::INVALID_PARAMETER, 0);
    }
    // SAFETY: the title's strings.
    let (a, b) = unsafe { (counted(a, a_len), counted(b, b_len)) };
    if ignore_case != 0 { cstr(a.iter().map(|&u| fold(u)).cmp(b.iter().map(|&u| fold(u)))) } else { cstr(a.cmp(b)) }
}

const NORM_IGNORECASE: u32 = 0x1;
const LINGUISTIC_IGNORECASE: u32 = 0x10;

/// A comparison close to Windows' linguistic one: letters without case
/// first, then lower case before upper case.
fn linguistic(a: &[u16], b: &[u16], flags: u32) -> std::cmp::Ordering {
    let lower = |s: &[u16]| s.iter().map(|&u| to_lower_wide(u32::from(u))).collect::<Vec<_>>();
    let primary = lower(a).cmp(&lower(b));
    if primary.is_ne() || flags & (NORM_IGNORECASE | LINGUISTIC_IGNORECASE) != 0 {
        return primary;
    }
    // Same letters: lower case sorts first, the reverse of code order.
    b.cmp(a)
}

unsafe extern "win64" fn CompareStringEx(
    _locale: *const u16,
    flags: u32,
    a: *const u16,
    a_len: i32,
    b: *const u16,
    b_len: i32,
    _version: usize,
    _reserved: usize,
    _param: usize,
) -> i32 {
    if a.is_null() || b.is_null() {
        return fail(error::INVALID_PARAMETER, 0);
    }
    // SAFETY: the title's strings.
    let (a, b) = unsafe { (counted(a, a_len), counted(b, b_len)) };
    cstr(linguistic(a, b, flags))
}

unsafe extern "win64" fn CompareStringW(
    _lcid: u32,
    flags: u32,
    a: *const u16,
    a_len: i32,
    b: *const u16,
    b_len: i32,
) -> i32 {
    // SAFETY: as above.
    unsafe { CompareStringEx(std::ptr::null(), flags, a, a_len, b, b_len, 0, 0, 0) }
}

unsafe extern "win64" fn CompareStringA(
    _lcid: u32,
    flags: u32,
    a: *const u8,
    a_len: i32,
    b: *const u8,
    b_len: i32,
) -> i32 {
    if a.is_null() || b.is_null() {
        return fail(error::INVALID_PARAMETER, 0);
    }
    // SAFETY: the title's strings.
    let (a, b) = unsafe {
        let bytes = |s: *const u8, n: i32| {
            if n < 0 { units(s) } else { std::slice::from_raw_parts(s, n as usize) }
        };
        (bytes(a, a_len), bytes(b, b_len))
    };
    let wide = |s: &[u8]| String::from_utf8_lossy(s).encode_utf16().collect::<Vec<_>>();
    cstr(linguistic(&wide(a), &wide(b), flags))
}

unsafe extern "win64" fn lstrcmpW(a: *const u16, b: *const u16) -> i32 {
    // SAFETY: the title's strings.
    unsafe { CompareStringEx(std::ptr::null(), 0, a, -1, b, -1, 0, 0, 0) - 2 }
}

unsafe extern "win64" fn lstrcmpiW(a: *const u16, b: *const u16) -> i32 {
    // SAFETY: as above.
    unsafe { CompareStringEx(std::ptr::null(), NORM_IGNORECASE, a, -1, b, -1, 0, 0, 0) - 2 }
}

unsafe extern "win64" fn lstrcmpA(a: *const u8, b: *const u8) -> i32 {
    // SAFETY: as above.
    unsafe { CompareStringA(0, 0, a, -1, b, -1) - 2 }
}

unsafe extern "win64" fn lstrcmpiA(a: *const u8, b: *const u8) -> i32 {
    // SAFETY: as above.
    unsafe { CompareStringA(0, NORM_IGNORECASE, a, -1, b, -1) - 2 }
}

const LCMAP_LOWERCASE: u32 = 0x100;
const LCMAP_UPPERCASE: u32 = 0x200;
const LCMAP_SORTKEY: u32 = 0x400;

unsafe extern "win64" fn LCMapStringEx(
    _locale: *const u16,
    flags: u32,
    source: *const u16,
    length: i32,
    out: *mut u16,
    size: i32,
    _version: usize,
    _reserved: usize,
    _param: usize,
) -> i32 {
    if source.is_null() || flags & LCMAP_SORTKEY != 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    // SAFETY: the title's string; with a negative length its NUL counts.
    let mut s = unsafe { counted(source, length) }.to_vec();
    if length < 0 {
        s.push(0);
    }
    for u in &mut s {
        if flags & LCMAP_LOWERCASE != 0 {
            *u = to_lower_wide(u32::from(*u)) as u16;
        } else if flags & LCMAP_UPPERCASE != 0 {
            *u = to_upper_wide(u32::from(*u)) as u16;
        }
    }
    if size == 0 {
        return s.len() as i32;
    }
    if s.len() > size as usize {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    // SAFETY: the caller's buffer of `size` units.
    unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), out, s.len()) };
    s.len() as i32
}

unsafe extern "win64" fn LCMapStringW(
    _lcid: u32,
    flags: u32,
    source: *const u16,
    length: i32,
    out: *mut u16,
    size: i32,
) -> i32 {
    // SAFETY: as above.
    unsafe { LCMapStringEx(std::ptr::null(), flags, source, length, out, size, 0, 0, 0) }
}

/// `GetStringTypeW(CT_CTYPE1, ...)`: the C classes of each unit.
unsafe extern "win64" fn GetStringTypeW(kind: u32, source: *const u16, length: i32, out: *mut u16) -> i32 {
    if kind != 1 || source.is_null() || out.is_null() {
        return fail(error::INVALID_PARAMETER, 0);
    }
    // SAFETY: the title's string and an array of as many words.
    unsafe {
        for (i, &u) in counted(source, length).iter().enumerate() {
            *out.add(i) = wide_class(u32::from(u));
        }
    }
    1
}

unsafe extern "win64" fn GetStringTypeExW(
    _lcid: u32,
    kind: u32,
    source: *const u16,
    length: i32,
    out: *mut u16,
) -> i32 {
    // SAFETY: as above.
    unsafe { GetStringTypeW(kind, source, length, out) }
}

// --- the locale --------------------------------------------------------------------

const EN_US: u32 = 0x409;
const LOCALE_NAME: &str = "en-US";

unsafe extern "win64" fn GetUserDefaultLCID() -> u32 {
    EN_US
}

unsafe extern "win64" fn GetUserDefaultLangID() -> u16 {
    EN_US as u16
}

unsafe extern "win64" fn SetThreadLocale(_lcid: u32) -> i32 {
    1
}

/// Copies a locale string out, its NUL counted in the result.
fn locale_out(text: &str, buf: *mut u16, len: i32) -> i32 {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    if len == 0 || buf.is_null() {
        return units.len() as i32;
    }
    if units.len() > len as usize {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    // SAFETY: the caller's buffer of `len` units.
    unsafe { std::ptr::copy_nonoverlapping(units.as_ptr(), buf, units.len()) };
    units.len() as i32
}

unsafe extern "win64" fn GetUserDefaultLocaleName(buf: *mut u16, len: i32) -> i32 {
    locale_out(LOCALE_NAME, buf, len)
}

unsafe extern "win64" fn LCIDToLocaleName(_lcid: u32, buf: *mut u16, len: i32, _flags: u32) -> i32 {
    locale_out(LOCALE_NAME, buf, len)
}

unsafe extern "win64" fn LocaleNameToLCID(_name: *const u16, _flags: u32) -> u32 {
    EN_US
}

unsafe extern "win64" fn IsValidLocaleName(_name: *const u16) -> i32 {
    1
}

unsafe extern "win64" fn IsValidLocale(_lcid: u32, _flags: u32) -> i32 {
    1
}

const LOCALE_RETURN_NUMBER: u32 = 0x2000_0000;

/// `GetLocaleInfoEx`: what en-US says for the common fields.
unsafe extern "win64" fn GetLocaleInfoEx(_locale: *const u16, field: u32, buf: *mut u16, len: i32) -> i32 {
    let number = field & LOCALE_RETURN_NUMBER != 0;
    let value = match field & !LOCALE_RETURN_NUMBER & 0x0fff_ffff {
        0x5c => LOCALE_NAME,                    // LOCALE_SNAME
        0x59 => "en",                           // LOCALE_SISO639LANGNAME
        0x5a => "US",                           // LOCALE_SISO3166CTRYNAME
        0x1001 => "English",                    // LOCALE_SENGLISHLANGUAGENAME
        0x1002 => "United States",              // LOCALE_SENGLISHCOUNTRYNAME
        0x2 | 0x4 => "English (United States)", // LOCALE_SLOCALIZEDDISPLAYNAME, SNATIVELANGNAME
        0xe => ".",                             // LOCALE_SDECIMAL
        0xf => ",",                             // LOCALE_STHOUSAND
        0x1004 | 0xb => "65001",                // LOCALE_IDEFAULTANSICODEPAGE, IDEFAULTCODEPAGE
        0x1 => "0409",                          // LOCALE_ILANGUAGE
        0x14 => "$",                            // LOCALE_SCURRENCY
        0x1f => "M/d/yyyy",                     // LOCALE_SSHORTDATE
        0x20 => "dddd, MMMM d, yyyy",           // LOCALE_SLONGDATE
        0x1003 => "h:mm:ss tt",                 // LOCALE_STIMEFORMAT
        _ => return fail(error::INVALID_FLAGS, 0),
    };
    if number {
        let Ok(n) = u32::from_str_radix(value, if field & 0xfff == 1 { 16 } else { 10 }) else {
            return fail(error::INVALID_FLAGS, 0);
        };
        if len == 0 {
            return 2;
        }
        if len < 2 {
            return fail(error::INSUFFICIENT_BUFFER, 0);
        }
        // SAFETY: the caller's two units.
        unsafe { buf.cast::<u32>().write_unaligned(n) };
        return 2;
    }
    locale_out(value, buf, len)
}

unsafe extern "win64" fn GetLocaleInfoW(_lcid: u32, field: u32, buf: *mut u16, len: i32) -> i32 {
    // SAFETY: as above.
    unsafe { GetLocaleInfoEx(std::ptr::null(), field, buf, len) }
}

/// The preferred UI languages: `en-US`, as a double-NUL-ended list.
unsafe extern "win64" fn GetUserPreferredUILanguages(
    _flags: u32,
    count: *mut u32,
    buf: *mut u16,
    len: *mut u32,
) -> i32 {
    let list: Vec<u16> = LOCALE_NAME.encode_utf16().chain([0, 0]).collect();
    // SAFETY: the caller's in/out parameters.
    unsafe {
        if !count.is_null() {
            *count = 1;
        }
        let room = *len as usize;
        *len = list.len() as u32;
        if buf.is_null() {
            return 1;
        }
        if room < list.len() {
            return fail(error::INSUFFICIENT_BUFFER, 0);
        }
        std::ptr::copy_nonoverlapping(list.as_ptr(), buf, list.len());
    }
    1
}

// --- FormatMessage ------------------------------------------------------------------

const FORMAT_MESSAGE_ALLOCATE_BUFFER: u32 = 0x100;
const FORMAT_MESSAGE_IGNORE_INSERTS: u32 = 0x200;
const FORMAT_MESSAGE_FROM_STRING: u32 = 0x400;
const FORMAT_MESSAGE_FROM_HMODULE: u32 = 0x800;
const FORMAT_MESSAGE_FROM_SYSTEM: u32 = 0x1000;
const FORMAT_MESSAGE_ARGUMENT_ARRAY: u32 = 0x2000;

/// The system's text for an error, for the ones a title is likely to show.
fn system_message(id: u32) -> Option<&'static str> {
    Some(match id {
        0 => "The operation completed successfully.",
        1 => "Incorrect function.",
        2 => "The system cannot find the file specified.",
        3 => "The system cannot find the path specified.",
        4 => "The system cannot open the file.",
        5 => "Access is denied.",
        6 => "The handle is invalid.",
        8 => "Not enough memory resources are available to process this command.",
        14 => "Not enough memory resources are available to complete this operation.",
        18 => "There are no more files.",
        32 => "The process cannot access the file because it is being used by another process.",
        38 => "Reached the end of the file.",
        50 => "The request is not supported.",
        80 => "The file exists.",
        87 => "The parameter is incorrect.",
        112 => "There is not enough space on the disk.",
        122 => "The data area passed to a system call is too small.",
        126 => "The specified module could not be found.",
        127 => "The specified procedure could not be found.",
        145 => "The directory is not empty.",
        183 => "Cannot create a file when that file already exists.",
        203 => "The system could not find the environment option that was entered.",
        259 => "No more data is available.",
        487 => "Attempt to access invalid address.",
        998 => "Invalid access to memory location.",
        1460 => "This operation returned because the timeout period expired.",
        _ => return None,
    })
}

/// Formats `template`'s inserts (`%1`..`%99`, with `!fmt!`), `%n` and the
/// other escapes, reading inserts from `args` (word slots).
fn format_inserts(template: &[u16], args: *const usize, wide: bool) -> Vec<u16> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < template.len() {
        let c = template[i];
        if c != u16::from(b'%') || i + 1 == template.len() {
            out.push(c);
            i += 1;
            continue;
        }
        let next = template[i + 1];
        i += 2;
        match char::from_u32(u32::from(next)).unwrap_or('\0') {
            '0' => break,
            'n' => out.extend([u16::from(b'\r'), u16::from(b'\n')]),
            't' => out.push(u16::from(b'\t')),
            'r' => out.push(u16::from(b'\r')),
            d @ '1'..='9' => {
                let mut n = d as usize - '0' as usize;
                if let Some(&u) = template.get(i)
                    && (u16::from(b'0')..=u16::from(b'9')).contains(&u)
                {
                    n = n * 10 + usize::from(u - u16::from(b'0'));
                    i += 1;
                }
                let mut spec = String::from("s");
                if template.get(i) == Some(&u16::from(b'!'))
                    && let Some(end) = template[i + 1..].iter().position(|&u| u == u16::from(b'!'))
                {
                    spec = String::from_utf16_lossy(&template[i + 1..i + 1 + end]);
                    i += end + 2;
                }
                if args.is_null() {
                    continue;
                }
                // SAFETY: the caller's insert slots.
                let arg = unsafe { *args.add(n - 1) };
                let text = match spec.trim_start_matches(|c: char| !c.is_ascii_alphabetic()).chars().next() {
                    Some('d' | 'i') => (arg as i32).to_string(),
                    Some('u') => (arg as u32).to_string(),
                    Some('x') => format!("{:x}", arg as u32),
                    Some('X') => format!("{:X}", arg as u32),
                    Some('c') => char::from_u32(arg as u32).map(String::from).unwrap_or_default(),
                    // %s is the caller's width: wide for the W function.
                    Some('S') if wide => unsafe { text_a(arg as *const c_char) }.unwrap_or_default(),
                    Some('S') => unsafe { text_w(arg as *const u16) }.unwrap_or_default(),
                    _ if wide => unsafe { text_w(arg as *const u16) }.unwrap_or_default(),
                    _ => unsafe { text_a(arg as *const c_char) }.unwrap_or_default(),
                };
                out.extend(text.encode_utf16());
            }
            other => out.extend(other.encode_utf16(&mut [0; 2]).iter()),
        }
    }
    out
}

/// The message `FormatMessage` makes, as UTF-16, or the error.
unsafe fn format_message(flags: u32, source: usize, id: u32, args: usize, wide: bool) -> Result<Vec<u16>, u32> {
    let template: Vec<u16> = if flags & FORMAT_MESSAGE_FROM_STRING != 0 {
        // SAFETY: the title's string.
        let text = unsafe { if wide { text_w(source as *const u16) } else { text_a(source as *const c_char) } };
        text.ok_or(error::INVALID_PARAMETER)?.encode_utf16().collect()
    } else if flags & FORMAT_MESSAGE_FROM_SYSTEM != 0 {
        let text = system_message(id).ok_or(317u32)?; // ERROR_MR_MID_NOT_FOUND
        format!("{text}%n").encode_utf16().collect()
    } else if flags & FORMAT_MESSAGE_FROM_HMODULE != 0 {
        return Err(error::RESOURCE_TYPE_NOT_FOUND);
    } else {
        return Err(error::INVALID_PARAMETER);
    };
    if flags & FORMAT_MESSAGE_IGNORE_INSERTS != 0 && flags & FORMAT_MESSAGE_FROM_STRING != 0 {
        return Ok(template);
    }
    let slots = if args == 0 || flags & FORMAT_MESSAGE_IGNORE_INSERTS != 0 {
        std::ptr::null()
    } else if flags & FORMAT_MESSAGE_ARGUMENT_ARRAY != 0 {
        args as *const usize
    } else {
        // A `va_list *`: the list is a pointer to the slots.
        // SAFETY: the caller's va_list.
        unsafe { *(args as *const *const usize) }
    };
    Ok(format_inserts(&template, slots, wide))
}

unsafe extern "win64" fn FormatMessageW(
    flags: u32,
    source: usize,
    id: u32,
    _lang: u32,
    buf: *mut u16,
    size: u32,
    args: usize,
) -> u32 {
    // SAFETY: the title's arguments.
    let message = match unsafe { format_message(flags, source, id, args, true) } {
        Ok(m) => m,
        Err(e) => return fail(e, 0),
    };
    if flags & FORMAT_MESSAGE_ALLOCATE_BUFFER != 0 {
        let copy = super::memory::local_copy(&message);
        // SAFETY: `buf` is where the caller wants the block (LocalFree).
        unsafe { *buf.cast::<*mut u16>() = copy };
        return message.len() as u32;
    }
    if message.len() >= size as usize {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    // SAFETY: the caller's buffer of `size` units.
    unsafe {
        std::ptr::copy_nonoverlapping(message.as_ptr(), buf, message.len());
        *buf.add(message.len()) = 0;
    }
    message.len() as u32
}

unsafe extern "win64" fn FormatMessageA(
    flags: u32,
    source: usize,
    id: u32,
    _lang: u32,
    buf: *mut u8,
    size: u32,
    args: usize,
) -> u32 {
    // SAFETY: as above.
    let message = match unsafe { format_message(flags, source, id, args, false) } {
        Ok(m) => String::from_utf16_lossy(&m).into_bytes(),
        Err(e) => return fail(e, 0),
    };
    if flags & FORMAT_MESSAGE_ALLOCATE_BUFFER != 0 {
        let copy = super::memory::allocate(message.len() + 1, true).cast::<u8>();
        if !copy.is_null() {
            // SAFETY: a fresh zeroed block with room for the NUL.
            unsafe { std::ptr::copy_nonoverlapping(message.as_ptr(), copy, message.len()) };
        }
        // SAFETY: as above.
        unsafe { *buf.cast::<*mut u8>() = copy };
        return message.len() as u32;
    }
    if message.len() >= size as usize {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    // SAFETY: as above.
    unsafe {
        std::ptr::copy_nonoverlapping(message.as_ptr(), buf, message.len());
        *buf.add(message.len()) = 0;
    }
    message.len() as u32
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: MultiByteToWideChar, WideCharToMultiByte, GetACP, IsValidCodePage, GetCPInfo, lstrlenW, lstrlenA, lstrcpyW,
        lstrcpyA, lstrcpynW, lstrcatW, CompareStringOrdinal, CompareStringEx, CompareStringW, CompareStringA, lstrcmpW,
        lstrcmpiW, lstrcmpA, lstrcmpiA, LCMapStringEx, LCMapStringW, GetStringTypeW, GetStringTypeExW, GetUserDefaultLCID,
        GetUserDefaultLangID, SetThreadLocale, GetUserDefaultLocaleName, LCIDToLocaleName, LocaleNameToLCID,
        IsValidLocaleName, IsValidLocale, GetLocaleInfoEx, GetLocaleInfoW, GetUserPreferredUILanguages, FormatMessageW,
        FormatMessageA);
    let same: &[(&'static str, &str)] = &[
        ("GetOEMCP", "GetACP"),
        ("GetSystemDefaultLCID", "GetUserDefaultLCID"),
        ("GetThreadLocale", "GetUserDefaultLCID"),
        ("GetSystemDefaultLangID", "GetUserDefaultLangID"),
        ("GetUserDefaultUILanguage", "GetUserDefaultLangID"),
        ("GetSystemDefaultUILanguage", "GetUserDefaultLangID"),
        ("GetThreadUILanguage", "GetUserDefaultLangID"),
        ("GetSystemDefaultLocaleName", "GetUserDefaultLocaleName"),
        ("GetSystemPreferredUILanguages", "GetUserPreferredUILanguages"),
        ("GetThreadPreferredUILanguages", "GetUserPreferredUILanguages"),
        ("lstrlen", "lstrlenA"),
        ("lstrcmp", "lstrcmpA"),
        ("lstrcmpi", "lstrcmpiA"),
    ];
    for &(alias, name) in same {
        let at = t[name];
        t.insert(alias, at);
    }
}
