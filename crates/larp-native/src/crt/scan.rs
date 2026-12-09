//! `scanf` over strings: the UCRT's `__stdio_common_vsscanf` and
//! `__stdio_common_vswscanf`, which the headers' inline `sscanf`,
//! `sscanf_s`, `swscanf`, ... call. Sizes follow Windows (`l` is 32 bits
//! for integers, `I64`); the secure form reads a size after each `%s`,
//! `%c` and `%[` pointer.

use std::ffi::c_void;

use super::convert::{parse_float, parse_integer};
use super::errno::EINVAL;
use super::format::{Out, VaList};
use super::string::{units, utf8_to_utf16, utf16_to_utf8};
use super::{Table, exports, invalid_parameter, set_errno};

/// `_CRT_INTERNAL_SCANF_*` options.
const SECURECRT: u64 = 0x1;
const LEGACY_WIDE_SPECIFIERS: u64 = 0x2;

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

fn is_space(c: u32) -> bool {
    matches!(c, 0x20 | 0x09..=0x0d)
}

/// The characters a `%[...]` set takes.
struct Set {
    negate: bool,
    ranges: Vec<(u32, u32)>,
}

impl Set {
    fn contains(&self, c: u32) -> bool {
        self.ranges.iter().any(|&(a, b)| (a..=b).contains(&c)) != self.negate
    }
}

/// Copies a token into the title's buffer: narrow or wide, NUL-terminated
/// unless `nul` is false (`%c`); `false` if the secure size is too small.
unsafe fn store_token<T: Out>(token: &[T], wide: bool, nul: bool, dest: *mut c_void, size: Option<usize>) -> bool {
    let narrow_of = |t: &[T]| -> Vec<u8> {
        if T::WIDE {
            let w: Vec<u16> = t.iter().map(|c| c.to_u32() as u16).collect();
            utf16_to_utf8(&w)
        } else {
            t.iter().map(|c| c.to_u32() as u8).collect()
        }
    };
    let wide_of = |t: &[T]| -> Vec<u16> {
        if T::WIDE {
            t.iter().map(|c| c.to_u32() as u16).collect()
        } else {
            let b: Vec<u8> = t.iter().map(|c| c.to_u32() as u8).collect();
            utf8_to_utf16(&b).unwrap_or_else(|| b.iter().map(|&x| u16::from(x)).collect())
        }
    };
    // SAFETY: the title's buffer, of `size` elements when given.
    unsafe {
        if wide {
            let w = wide_of(token);
            let need = w.len() + usize::from(nul);
            if size.is_some_and(|s| need > s) {
                if size.unwrap_or(0) > 0 {
                    *dest.cast::<u16>() = 0;
                }
                return false;
            }
            std::ptr::copy_nonoverlapping(w.as_ptr(), dest.cast::<u16>(), w.len());
            if nul {
                *dest.cast::<u16>().add(w.len()) = 0;
            }
        } else {
            let b = narrow_of(token);
            let need = b.len() + usize::from(nul);
            if size.is_some_and(|s| need > s) {
                if size.unwrap_or(0) > 0 {
                    *dest.cast::<u8>() = 0;
                }
                return false;
            }
            std::ptr::copy_nonoverlapping(b.as_ptr(), dest.cast::<u8>(), b.len());
            if nul {
                *dest.cast::<u8>().add(b.len()) = 0;
            }
        }
    }
    true
}

/// Scans `input` by `format`, storing through `args`; the number of fields
/// stored, or -1 if the input ran out before the first.
///
/// # Safety
/// `format` is NUL-terminated; `args` holds the pointers it asks for.
pub(crate) unsafe fn scan<T: Out>(input: &[T], format: *const T, args: &mut VaList, options: u64) -> i32 {
    // SAFETY: the caller's format.
    let f = unsafe { units(format) };
    let fc = |i: usize| f.get(i).map_or(0, |c| c.to_u32());
    let ic = |i: usize| input.get(i).map_or(0, |c| c.to_u32());
    let (mut fi, mut pos, mut stored, mut matched) = (0usize, 0usize, 0i32, false);
    let out_of_input = |stored: i32, matched: bool| if stored == 0 && !matched { -1 } else { stored };
    while fi < f.len() {
        let c = fc(fi);
        if is_space(c) {
            while is_space(fc(fi)) {
                fi += 1;
            }
            while pos < input.len() && is_space(ic(pos)) {
                pos += 1;
            }
            continue;
        }
        if c != u32::from(b'%') {
            if pos >= input.len() {
                return out_of_input(stored, matched);
            }
            if ic(pos) != c {
                return stored;
            }
            pos += 1;
            fi += 1;
            continue;
        }
        fi += 1;
        let suppress = fc(fi) == u32::from(b'*');
        if suppress {
            fi += 1;
        }
        let mut width = 0usize;
        while (0x30..=0x39).contains(&fc(fi)) {
            width = width * 10 + (fc(fi) - 0x30) as usize;
            fi += 1;
        }
        let size = match fc(fi) as u8 {
            b'h' if fc(fi + 1) == u32::from(b'h') => {
                fi += 2;
                Size::Char
            }
            b'h' => {
                fi += 1;
                Size::Short
            }
            b'l' if fc(fi + 1) == u32::from(b'l') => {
                fi += 2;
                Size::LongLong
            }
            b'l' => {
                fi += 1;
                Size::Long
            }
            b'L' => {
                fi += 1;
                Size::LongDouble
            }
            b'w' => {
                fi += 1;
                Size::Wide
            }
            b'j' | b'z' | b't' => {
                fi += 1;
                Size::Pointer
            }
            b'I' if fc(fi + 1) == u32::from(b'6') && fc(fi + 2) == u32::from(b'4') => {
                fi += 3;
                Size::LongLong
            }
            b'I' if fc(fi + 1) == u32::from(b'3') && fc(fi + 2) == u32::from(b'2') => {
                fi += 3;
                Size::Long
            }
            b'I' => {
                fi += 1;
                Size::Pointer
            }
            _ => Size::Default,
        };
        let conv = fc(fi);
        fi += 1;
        if conv > 0x7f {
            return stored;
        }
        let conv = conv as u8;
        let wide_arg = match size {
            Size::Short => false,
            Size::Long | Size::Wide => true,
            _ => {
                let natural = T::WIDE && options & LEGACY_WIDE_SPECIFIERS != 0;
                if conv.is_ascii_uppercase() { !natural } else { natural }
            }
        };
        // SAFETY (for the rest): the caller's pointers, as the format says.
        match conv {
            b'%' => {
                while pos < input.len() && is_space(ic(pos)) {
                    pos += 1;
                }
                if pos >= input.len() {
                    return out_of_input(stored, matched);
                }
                if ic(pos) != u32::from(b'%') {
                    return stored;
                }
                pos += 1;
            }
            b'n' => {
                if !suppress {
                    let p = unsafe { args.next_ptr::<i32>() };
                    unsafe { *p = pos as i32 };
                }
            }
            b'c' | b'C' => {
                let n = if width == 0 { 1 } else { width };
                if pos >= input.len() {
                    return out_of_input(stored, matched);
                }
                if pos + n > input.len() {
                    return stored;
                }
                let token = &input[pos..pos + n];
                pos += n;
                matched = true;
                if !suppress {
                    let dest = unsafe { args.next_ptr::<c_void>() };
                    let size = (options & SECURECRT != 0).then(|| unsafe { args.next() } as u32 as usize);
                    if !unsafe { store_token(token, wide_arg, false, dest, size) } {
                        return stored;
                    }
                    stored += 1;
                }
            }
            b's' | b'S' | b'[' => {
                let set = if conv == b'[' {
                    let mut set = Set { negate: false, ranges: Vec::new() };
                    if fc(fi) == u32::from(b'^') {
                        set.negate = true;
                        fi += 1;
                    }
                    if fc(fi) == u32::from(b']') {
                        set.ranges.push((0x5d, 0x5d));
                        fi += 1;
                    }
                    while fi < f.len() && fc(fi) != u32::from(b']') {
                        let a = fc(fi);
                        if fc(fi + 1) == u32::from(b'-') && fc(fi + 2) != u32::from(b']') && fc(fi + 2) != 0 {
                            let b = fc(fi + 2);
                            set.ranges.push((a.min(b), a.max(b)));
                            fi += 3;
                        } else {
                            set.ranges.push((a, a));
                            fi += 1;
                        }
                    }
                    fi += 1; // the ']'
                    Some(set)
                } else {
                    while pos < input.len() && is_space(ic(pos)) {
                        pos += 1;
                    }
                    None
                };
                if pos >= input.len() {
                    return out_of_input(stored, matched);
                }
                let limit = if width == 0 { usize::MAX } else { width };
                let start = pos;
                while pos < input.len() && pos - start < limit {
                    let ch = ic(pos);
                    let take = match &set {
                        Some(set) => set.contains(ch),
                        None => !is_space(ch),
                    };
                    if !take {
                        break;
                    }
                    pos += 1;
                }
                if pos == start {
                    return stored;
                }
                matched = true;
                if !suppress {
                    let dest = unsafe { args.next_ptr::<c_void>() };
                    let size = (options & SECURECRT != 0).then(|| unsafe { args.next() } as u32 as usize);
                    if !unsafe { store_token(&input[start..pos], wide_arg, true, dest, size) } {
                        return stored;
                    }
                    stored += 1;
                }
            }
            b'd' | b'i' | b'u' | b'o' | b'x' | b'X' | b'p' => {
                while pos < input.len() && is_space(ic(pos)) {
                    pos += 1;
                }
                if pos >= input.len() {
                    return out_of_input(stored, matched);
                }
                let limit = if width == 0 { input.len() - pos } else { width.min(input.len() - pos) };
                let mut field: Vec<T> = input[pos..pos + limit].to_vec();
                field.push(T::ZERO);
                let base = match conv {
                    b'd' | b'u' => 10,
                    b'i' => 0,
                    b'o' => 8,
                    _ => 16,
                };
                let p = unsafe { parse_integer(field.as_ptr(), base) };
                if p.end == 0 {
                    return stored;
                }
                pos += p.end;
                matched = true;
                if !suppress {
                    let v = if p.negative { p.magnitude.wrapping_neg() } else { p.magnitude };
                    let dest = unsafe { args.next_ptr::<u8>() };
                    let size = if conv == b'p' { Size::Pointer } else { size };
                    unsafe {
                        match size {
                            Size::Char => *dest = v as u8,
                            Size::Short => dest.cast::<u16>().write_unaligned(v as u16),
                            Size::LongLong | Size::Pointer => dest.cast::<u64>().write_unaligned(v),
                            _ => dest.cast::<u32>().write_unaligned(v as u32),
                        }
                    }
                    stored += 1;
                }
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A' => {
                while pos < input.len() && is_space(ic(pos)) {
                    pos += 1;
                }
                if pos >= input.len() {
                    return out_of_input(stored, matched);
                }
                let limit = if width == 0 { input.len() - pos } else { width.min(input.len() - pos) };
                let mut field: Vec<T> = input[pos..pos + limit].to_vec();
                field.push(T::ZERO);
                let (v, used, _) = unsafe { parse_float(field.as_ptr()) };
                if used == 0 {
                    return stored;
                }
                pos += used;
                matched = true;
                if !suppress {
                    let dest = unsafe { args.next_ptr::<u8>() };
                    unsafe {
                        if matches!(size, Size::Long | Size::LongDouble | Size::LongLong) {
                            dest.cast::<f64>().write_unaligned(v);
                        } else {
                            dest.cast::<f32>().write_unaligned(v as f32);
                        }
                    }
                    stored += 1;
                }
            }
            _ => return stored,
        }
    }
    stored
}

unsafe extern "win64" fn __stdio_common_vsscanf(
    options: u64,
    buf: *const u8,
    count: usize,
    fmt: *const u8,
    _locale: usize,
    args: *const c_void,
) -> i32 {
    if buf.is_null() || fmt.is_null() {
        invalid_parameter("vsscanf");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's string (at most `count` bytes), format and pointers.
    unsafe {
        let all = units(buf);
        let input = &all[..all.len().min(count)];
        scan(input, fmt, &mut VaList::new(args), options)
    }
}

unsafe extern "win64" fn __stdio_common_vswscanf(
    options: u64,
    buf: *const u16,
    count: usize,
    fmt: *const u16,
    _locale: usize,
    args: *const c_void,
) -> i32 {
    if buf.is_null() || fmt.is_null() {
        invalid_parameter("vswscanf");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's string (at most `count` units), format and pointers.
    unsafe {
        let all = units(buf);
        let input = &all[..all.len().min(count)];
        scan(input, fmt, &mut VaList::new(args), options)
    }
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: __stdio_common_vsscanf, __stdio_common_vswscanf);
}
