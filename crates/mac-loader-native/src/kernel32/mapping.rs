//! File mappings: `CreateFileMapping` (over a file, or over memory alone),
//! `OpenFileMapping`, `MapViewOfFile` and its variants (placeholders
//! included), `UnmapViewOfFile`, `FlushViewOfFile`, over
//! [`crate::section`].
//!
//! A view keeps its memory after the mapping's handles are closed, as on
//! Windows: the host keeps a mapped file or shared-memory object alive for
//! as long as it is mapped. Named mappings share memory between threads
//! here, and could between processes.

use std::os::fd::{FromRawFd, OwnedFd};

use super::object::{create, open};
use super::{CURRENT_PROCESS, INVALID_HANDLE_VALUE, Object, Table, error, fail, object, text_a, text_w};
use crate::crt::exports;
use crate::section::{self, Section};
use crate::vm;

pub(crate) struct Mapping {
    section: Section,
}

fn is_mapping(o: &Object) -> bool {
    matches!(o, Object::Mapping(_))
}

const SEC_IMAGE: u32 = 0x0100_0000;
const SEC_IMAGE_NO_EXECUTE: u32 = 0x1100_0000;
const ERROR_FILE_INVALID: u32 = 1006;
/// Views start on this boundary of the section.
const GRANULARITY: u64 = 0x1_0000;

fn create_mapping(file: usize, protect: u32, size: u64, name: Option<String>) -> usize {
    if protect & SEC_IMAGE != 0 || protect & SEC_IMAGE_NO_EXECUTE == SEC_IMAGE_NO_EXECUTE {
        // Images are mapped by the loader, not through a mapping.
        return fail(error::NOT_SUPPORTED, 0);
    }
    // The low byte is the page protection; SEC_COMMIT, SEC_RESERVE,
    // SEC_LARGE_PAGES and the cache bits change nothing here.
    let page = protect & 0xff;
    let made = if file == INVALID_HANDLE_VALUE || file == 0 {
        if size == 0 {
            return fail(error::INVALID_PARAMETER, 0);
        }
        Section::new(size, page)
    } else {
        let Some(f) = object(file).filter(|o| matches!(&**o, Object::File(_))) else {
            return fail(error::INVALID_HANDLE, 0);
        };
        let fd = super::file::fd_of(&f);
        // SAFETY: a copy of the file's descriptor, which the section owns.
        let copy = unsafe { libc::dup(fd) };
        if copy < 0 {
            super::set_error_from_host();
            return 0;
        }
        // SAFETY: the copy just made, owned by nothing else.
        let owned = unsafe { OwnedFd::from_raw_fd(copy) };
        if size == 0 && super::file::file_size(fd) == Some(0) {
            return fail(ERROR_FILE_INVALID, 0);
        }
        Section::from_file(owned, size, page)
    };
    match made {
        Ok(section) => create(name, move || Object::Mapping(Mapping { section }), is_mapping),
        Err(e) => fail(e.win32(), 0),
    }
}

fn size_of(high: u32, low: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

unsafe extern "win64" fn CreateFileMappingW(
    file: usize,
    _attributes: usize,
    protect: u32,
    size_high: u32,
    size_low: u32,
    name: *const u16,
) -> usize {
    // SAFETY: the title's name, if any.
    create_mapping(file, protect, size_of(size_high, size_low), unsafe { text_w(name) })
}

unsafe extern "win64" fn CreateFileMappingA(
    file: usize,
    _attributes: usize,
    protect: u32,
    size_high: u32,
    size_low: u32,
    name: *const std::ffi::c_char,
) -> usize {
    // SAFETY: as above.
    create_mapping(file, protect, size_of(size_high, size_low), unsafe { text_a(name) })
}

unsafe extern "win64" fn CreateFileMappingFromApp(
    file: usize,
    _attributes: usize,
    protect: u32,
    size: u64,
    name: *const u16,
) -> usize {
    // SAFETY: as above.
    create_mapping(file, protect, size, unsafe { text_w(name) })
}

unsafe extern "win64" fn CreateFileMapping2(
    file: usize,
    _attributes: usize,
    _access: u32,
    protect: u32,
    _allocation: u32,
    size: u64,
    name: *const u16,
    _parameters: usize,
    _count: u32,
) -> usize {
    // SAFETY: as above.
    create_mapping(file, protect, size, unsafe { text_w(name) })
}

unsafe extern "win64" fn CreateFileMappingNumaW(
    file: usize,
    attributes: usize,
    protect: u32,
    size_high: u32,
    size_low: u32,
    name: *const u16,
    _node: u32,
) -> usize {
    // SAFETY: as CreateFileMappingW.
    unsafe { CreateFileMappingW(file, attributes, protect, size_high, size_low, name) }
}

unsafe extern "win64" fn OpenFileMappingW(_access: u32, _inherit: i32, name: *const u16) -> usize {
    // SAFETY: the title's name.
    open(unsafe { text_w(name) }, is_mapping)
}

unsafe extern "win64" fn OpenFileMappingA(_access: u32, _inherit: i32, name: *const std::ffi::c_char) -> usize {
    // SAFETY: as above.
    open(unsafe { text_a(name) }, is_mapping)
}

// --- views ------------------------------------------------------------------------

const FILE_MAP_COPY: u32 = 0x1;
const FILE_MAP_WRITE: u32 = 0x2;
const FILE_MAP_READ: u32 = 0x4;
const FILE_MAP_EXECUTE: u32 = 0x20;
const MEM_REPLACE_PLACEHOLDER: u32 = 0x4000;
const MEM_PRESERVE_PLACEHOLDER: u32 = 0x2;

/// The page protection of a view a `FILE_MAP_*` access asks for.
/// (`FILE_MAP_ALL_ACCESS` has the write bit, and the copy bit too.)
fn view_protection(access: u32) -> u32 {
    let execute = access & FILE_MAP_EXECUTE != 0;
    if access & FILE_MAP_WRITE != 0 {
        if execute { vm::PAGE_EXECUTE_READWRITE } else { vm::PAGE_READWRITE }
    } else if access & FILE_MAP_COPY != 0 {
        if execute { vm::PAGE_EXECUTE_WRITECOPY } else { vm::PAGE_WRITECOPY }
    } else if access & FILE_MAP_READ != 0 {
        if execute { vm::PAGE_EXECUTE_READ } else { vm::PAGE_READONLY }
    } else if execute {
        vm::PAGE_EXECUTE
    } else {
        vm::PAGE_NOACCESS
    }
}

/// Maps a view of the mapping `handle`; its base, or 0.
fn map_view(handle: usize, protect: u32, offset: u64, size: usize, at: usize, replace: bool) -> usize {
    let Some(o) = object(handle) else { return fail(error::INVALID_HANDLE, 0) };
    let Object::Mapping(m) = &*o else { return fail(error::INVALID_HANDLE, 0) };
    if !offset.is_multiple_of(GRANULARITY) {
        return fail(error::MAPPED_ALIGNMENT, 0);
    }
    if offset >= m.section.size() || size as u64 > m.section.size() - offset {
        return fail(error::ACCESS_DENIED, 0);
    }
    let at = (at != 0).then_some(at);
    m.section.map(at, offset, size, protect, replace).unwrap_or_else(|e| fail(e.win32(), 0))
}

unsafe extern "win64" fn MapViewOfFile(handle: usize, access: u32, off_high: u32, off_low: u32, size: usize) -> usize {
    map_view(handle, view_protection(access), size_of(off_high, off_low), size, 0, false)
}

unsafe extern "win64" fn MapViewOfFileEx(
    handle: usize,
    access: u32,
    off_high: u32,
    off_low: u32,
    size: usize,
    at: usize,
) -> usize {
    map_view(handle, view_protection(access), size_of(off_high, off_low), size, at, false)
}

unsafe extern "win64" fn MapViewOfFileExNuma(
    handle: usize,
    access: u32,
    off_high: u32,
    off_low: u32,
    size: usize,
    at: usize,
    _node: u32,
) -> usize {
    map_view(handle, view_protection(access), size_of(off_high, off_low), size, at, false)
}

unsafe extern "win64" fn MapViewOfFileFromApp(handle: usize, access: u32, offset: u64, size: usize) -> usize {
    map_view(handle, view_protection(access), offset, size, 0, false)
}

unsafe extern "win64" fn MapViewOfFile3(
    handle: usize,
    process: usize,
    at: usize,
    offset: u64,
    size: usize,
    allocation: u32,
    protect: u32,
    _parameters: usize,
    _count: u32,
) -> usize {
    if process != CURRENT_PROCESS {
        return fail(error::ACCESS_DENIED, 0);
    }
    map_view(handle, protect, offset, size, at, allocation & MEM_REPLACE_PLACEHOLDER != 0)
}

unsafe extern "win64" fn MapViewOfFileNuma2(
    handle: usize,
    process: usize,
    offset: u64,
    at: usize,
    size: usize,
    allocation: u32,
    protect: u32,
    _node: u32,
) -> usize {
    if process != CURRENT_PROCESS {
        return fail(error::ACCESS_DENIED, 0);
    }
    map_view(handle, protect, offset, size, at, allocation & MEM_REPLACE_PLACEHOLDER != 0)
}

fn unmap(base: usize, flags: u32) -> i32 {
    match section::unmap(base, flags & MEM_PRESERVE_PLACEHOLDER != 0) {
        Ok(()) => 1,
        Err(e) => fail(e.win32(), 0),
    }
}

unsafe extern "win64" fn UnmapViewOfFile(base: usize) -> i32 {
    unmap(base, 0)
}

unsafe extern "win64" fn UnmapViewOfFileEx(base: usize, flags: u32) -> i32 {
    unmap(base, flags)
}

unsafe extern "win64" fn UnmapViewOfFile2(process: usize, base: usize, flags: u32) -> i32 {
    if process != CURRENT_PROCESS {
        return fail(error::ACCESS_DENIED, 0);
    }
    unmap(base, flags)
}

/// Writes a view's changed pages to its file (size 0: to the view's end).
unsafe extern "win64" fn FlushViewOfFile(at: usize, size: usize) -> i32 {
    let Some(info) = vm::query(at).filter(|i| i.kind == 0x40000) else {
        return fail(error::INVALID_ADDRESS, 0);
    };
    // SAFETY: plain query of the host's page size.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as usize;
    let start = at & !(page - 1);
    let end = if size == 0 { info.base + info.size } else { at + size };
    // SAFETY: pages of one of the process's views.
    if unsafe { libc::msync(start as *mut libc::c_void, end - start, libc::MS_ASYNC) } != 0 {
        super::set_error_from_host();
        return 0;
    }
    1
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: CreateFileMappingW, CreateFileMappingA, CreateFileMappingFromApp, CreateFileMapping2,
        CreateFileMappingNumaW, OpenFileMappingW, OpenFileMappingA, MapViewOfFile, MapViewOfFileEx,
        MapViewOfFileExNuma, MapViewOfFileFromApp, MapViewOfFile3, MapViewOfFileNuma2, UnmapViewOfFile,
        UnmapViewOfFileEx, UnmapViewOfFile2, FlushViewOfFile);
    t.insert("OpenFileMappingFromApp", OpenFileMappingW as *const () as usize);
}
