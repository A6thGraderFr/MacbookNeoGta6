//! Resources: `FindResource(Ex)`, `LoadResource`, `LockResource`,
//! `SizeofResource`, read straight from a mapped image's resource
//! directory (a module's icons, version information, dialogs, and the
//! data files titles keep in their executables).
//!
//! A resource is found the way Windows finds one: its type, then its name
//! (an integer id, a `#123` string, or a name compared without case), then
//! its language: the one asked for, that language's neutral form, the
//! neutral language, and, when none was asked for, US English and at last
//! the first there is (Windows' user and system languages are US English
//! here).

use std::ffi::c_char;

use super::{Table, error, fail};
use crate::crt::{exports, narrow, wide};

fn read_u16(at: usize) -> u16 {
    // SAFETY: callers read inside a mapped image.
    unsafe { (at as *const u16).read_unaligned() }
}

fn read_u32(at: usize) -> u32 {
    // SAFETY: as above.
    unsafe { (at as *const u32).read_unaligned() }
}

/// A resource type, name or language to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Key {
    Id(u16),
    Name(Vec<u16>),
}

impl Key {
    /// An id (`MAKEINTRESOURCE`), a `#123` string, or a name, upper-cased
    /// as resource compilers store names.
    fn from_text(text: String) -> Key {
        if let Some(digits) = text.strip_prefix('#')
            && let Ok(id) = digits.parse::<u16>()
        {
            return Key::Id(id);
        }
        Key::Name(text.to_uppercase().encode_utf16().collect())
    }

    unsafe fn wide(p: *const u16) -> Key {
        if (p as usize) < 0x1_0000 {
            Key::Id(p as usize as u16)
        } else {
            // SAFETY: the title's string.
            Key::from_text(unsafe { wide(p) })
        }
    }

    unsafe fn narrow(p: *const c_char) -> Key {
        if (p as usize) < 0x1_0000 {
            Key::Id(p as usize as u16)
        } else {
            // SAFETY: the title's string.
            Key::from_text(unsafe { narrow(p) })
        }
    }
}

/// The module's resource directory: (its address, its size), if it has one.
fn resource_root(module: usize) -> Option<usize> {
    // A module loaded for its resources has its low bits set.
    let module = module & !3;
    if module == 0 || read_u16(module) != 0x5a4d {
        return None;
    }
    let nt = module + read_u32(module + 0x3c) as usize;
    let optional = nt + 24;
    if read_u32(nt) != 0x4550 || read_u16(optional) != 0x20b || read_u32(optional + 108) <= 2 {
        return None;
    }
    match read_u32(optional + 128) {
        0 => None,
        rva => Some(module + rva as usize),
    }
}

/// The entries of the directory at `dir`: (name or id, offset field).
fn entries(dir: usize) -> impl Iterator<Item = (u32, u32)> {
    let count = read_u16(dir + 12) as usize + read_u16(dir + 14) as usize;
    (0..count).map(move |i| (read_u32(dir + 16 + i * 8), read_u32(dir + 16 + i * 8 + 4)))
}

/// Whether an entry's name field is `key`.
fn matches(root: usize, name: u32, key: &Key) -> bool {
    match key {
        Key::Id(id) => name & 0x8000_0000 == 0 && name == u32::from(*id),
        Key::Name(wanted) => {
            if name & 0x8000_0000 == 0 {
                return false;
            }
            let at = root + (name & 0x7fff_ffff) as usize;
            let len = read_u16(at) as usize;
            len == wanted.len()
                && (0..len).all(|i| {
                    let unit = read_u16(at + 2 + i * 2);
                    let upper = char::from_u32(u32::from(unit))
                        .and_then(|c| c.to_uppercase().next())
                        .map_or(unit, |c| c as u16);
                    upper == wanted[i]
                })
        }
    }
}

/// The offset field of the entry `key` names in the directory at `dir`.
fn find(root: usize, dir: usize, key: &Key) -> Option<u32> {
    entries(dir).find(|&(name, _)| matches(root, name, key)).map(|(_, offset)| offset)
}

const LANG_ENGLISH_US: u16 = 0x0409;

/// The languages to try, in order, for `lang` (Wine's order, with US
/// English as the user's and system's).
fn languages(lang: u16) -> Vec<u16> {
    let primary = lang & 0x3ff;
    let mut list = vec![lang, primary, 0];
    if primary == 0 {
        list.extend([LANG_ENGLISH_US, LANG_ENGLISH_US & 0x3ff]);
    }
    list.dedup();
    list
}

/// Finds a resource: the address of its `IMAGE_RESOURCE_DATA_ENTRY`.
fn find_resource(module: usize, kind: &Key, name: &Key, lang: u16) -> Result<usize, u32> {
    let module = if module & !3 == 0 { super::module::image_base() } else { module & !3 };
    let root = resource_root(module).ok_or(error::RESOURCE_DATA_NOT_FOUND)?;
    let subdirectory = |offset: u32| (offset & 0x8000_0000 != 0).then(|| root + (offset & 0x7fff_ffff) as usize);
    let types = find(root, root, kind).and_then(subdirectory).ok_or(error::RESOURCE_TYPE_NOT_FOUND)?;
    let names = find(root, types, name).and_then(subdirectory).ok_or(error::RESOURCE_NAME_NOT_FOUND)?;
    let leaf = |offset: u32| (offset & 0x8000_0000 == 0).then(|| root + offset as usize);
    for l in languages(lang) {
        if let Some(entry) = find(root, names, &Key::Id(l)).and_then(leaf) {
            return Ok(entry);
        }
    }
    if lang & 0x3ff == 0
        && let Some(entry) = entries(names).next().and_then(|(_, offset)| leaf(offset))
    {
        return Ok(entry);
    }
    Err(error::RESOURCE_LANG_NOT_FOUND)
}

fn found(result: Result<usize, u32>) -> usize {
    result.unwrap_or_else(|e| fail(e, 0))
}

unsafe extern "win64" fn FindResourceW(module: usize, name: *const u16, kind: *const u16) -> usize {
    // SAFETY: the title's ids or strings.
    found(find_resource(module, &unsafe { Key::wide(kind) }, &unsafe { Key::wide(name) }, 0))
}

unsafe extern "win64" fn FindResourceA(module: usize, name: *const c_char, kind: *const c_char) -> usize {
    // SAFETY: as above.
    found(find_resource(module, &unsafe { Key::narrow(kind) }, &unsafe { Key::narrow(name) }, 0))
}

unsafe extern "win64" fn FindResourceExW(module: usize, kind: *const u16, name: *const u16, lang: u16) -> usize {
    // SAFETY: as above.
    found(find_resource(module, &unsafe { Key::wide(kind) }, &unsafe { Key::wide(name) }, lang))
}

unsafe extern "win64" fn FindResourceExA(module: usize, kind: *const c_char, name: *const c_char, lang: u16) -> usize {
    // SAFETY: as above.
    found(find_resource(module, &unsafe { Key::narrow(kind) }, &unsafe { Key::narrow(name) }, lang))
}

/// The module a resource entry lies in.
fn module_of(module: usize, entry: usize) -> usize {
    crate::image::image_base_of(entry).unwrap_or(if module == 0 { super::module::image_base() } else { module })
}

/// The resource's data: what `LockResource` hands out.
unsafe extern "win64" fn LoadResource(module: usize, resource: usize) -> usize {
    if resource == 0 {
        return fail(error::INVALID_HANDLE, 0);
    }
    module_of(module, resource) + read_u32(resource) as usize
}

unsafe extern "win64" fn LockResource(data: usize) -> usize {
    data
}

unsafe extern "win64" fn SizeofResource(_module: usize, resource: usize) -> u32 {
    if resource == 0 {
        return fail(error::INVALID_HANDLE, 0);
    }
    read_u32(resource + 4)
}

/// Resources are part of their image: nothing to free.
unsafe extern "win64" fn FreeResource(_data: usize) -> i32 {
    0
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: FindResourceW, FindResourceA, FindResourceExW, FindResourceExA, LoadResource, LockResource,
        SizeofResource, FreeResource);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_go_from_the_asked_one_to_neutral() {
        assert_eq!(languages(0x0407), vec![0x0407, 0x0007, 0]);
        assert_eq!(languages(0), vec![0, 0x0409, 0x0009]);
        assert_eq!(languages(0x0400), vec![0x0400, 0, 0x0409, 0x0009]);
    }

    #[test]
    fn names_are_ids_or_upper_case() {
        assert_eq!(Key::from_text("#12".into()), Key::Id(12));
        assert_eq!(Key::from_text("Data".into()), Key::Name("DATA".encode_utf16().collect()));
    }
}
