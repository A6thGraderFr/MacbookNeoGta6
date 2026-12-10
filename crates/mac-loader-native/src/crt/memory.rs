//! The heap (`malloc` and friends, `_aligned_malloc`) and the memory
//! functions of `vcruntime140` (`memcpy`, `memset`, ...).
//!
//! The heap is the host's `malloc`, which aligns to 16 bytes as Windows'
//! does. `_aligned_malloc` blocks carry a header below the pointer (the
//! block's start and size) as Windows' do, so `_aligned_free` and
//! `_aligned_msize` find them and offset alignments work.

use std::ffi::c_void;

use super::errno::{EINVAL, ENOMEM, ERANGE};
use super::{Table, exports, invalid_parameter, set_errno};

unsafe extern "win64" fn malloc(size: usize) -> *mut c_void {
    // SAFETY: plain allocation.
    let p = unsafe { libc::malloc(size.max(1)) };
    if p.is_null() {
        set_errno(ENOMEM);
    }
    p
}

unsafe extern "win64" fn free(p: *mut c_void) {
    // SAFETY: the title frees what this heap gave it.
    unsafe { libc::free(p) }
}

unsafe extern "win64" fn calloc(count: usize, size: usize) -> *mut c_void {
    if size != 0 && count > usize::MAX / size {
        set_errno(ENOMEM);
        return std::ptr::null_mut();
    }
    // SAFETY: plain allocation.
    let p = unsafe { libc::calloc(count.max(1), size.max(1)) };
    if p.is_null() {
        set_errno(ENOMEM);
    }
    p
}

unsafe extern "win64" fn realloc(p: *mut c_void, size: usize) -> *mut c_void {
    if size == 0 && !p.is_null() {
        // Windows frees and returns NULL (macOS would hand back a new block).
        // SAFETY: the title's block from this heap.
        unsafe { libc::free(p) };
        return std::ptr::null_mut();
    }
    // SAFETY: as above.
    let q = unsafe { libc::realloc(p, size.max(1)) };
    if q.is_null() {
        set_errno(ENOMEM);
    }
    q
}

/// The usable size of a block of this heap.
pub(crate) unsafe fn usable_size(p: *const c_void) -> usize {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_size(p: *const c_void) -> usize;
        }
        // SAFETY: a block of the host's malloc.
        unsafe { malloc_size(p) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        // SAFETY: a block of the host's malloc.
        unsafe { libc::malloc_usable_size(p.cast_mut()) }
    }
}

unsafe extern "win64" fn _msize(p: *mut c_void) -> usize {
    if p.is_null() {
        invalid_parameter("_msize");
        set_errno(EINVAL);
        return usize::MAX;
    }
    // SAFETY: the title's block from this heap.
    unsafe { usable_size(p) }
}

unsafe extern "win64" fn _expand(p: *mut c_void, size: usize) -> *mut c_void {
    // Blocks never grow in place here; shrinking keeps the block.
    // SAFETY: the title's block from this heap.
    if !p.is_null() && size <= unsafe { usable_size(p) } { p } else { std::ptr::null_mut() }
}

unsafe extern "win64" fn _recalloc(p: *mut c_void, count: usize, size: usize) -> *mut c_void {
    if size != 0 && count > usize::MAX / size {
        set_errno(ENOMEM);
        return std::ptr::null_mut();
    }
    let total = count * size;
    // SAFETY: the title's block from this heap, if any.
    unsafe {
        let old = if p.is_null() { 0 } else { usable_size(p) };
        let q = realloc(p, total);
        if !q.is_null() && total > old {
            std::ptr::write_bytes(q.cast::<u8>().add(old), 0, total - old);
        }
        q
    }
}

unsafe extern "win64" fn _callnewh(_size: usize) -> i32 {
    0 // no new handler: operator new reports the failure
}

unsafe extern "win64" fn _heapchk() -> i32 {
    -2 // _HEAPOK
}

unsafe extern "win64" fn _heapmin() -> i32 {
    0
}

unsafe extern "win64" fn _get_heap_handle() -> isize {
    1 // a non-null handle; the title only passes it back
}

// --- _aligned_malloc --------------------------------------------------------

/// Below an aligned block: where its allocation starts, and its size.
#[repr(C)]
struct AlignedHeader {
    raw: *mut c_void,
    size: usize,
}

const HEADER: usize = std::mem::size_of::<AlignedHeader>();

fn header_of(p: *mut c_void) -> *mut AlignedHeader {
    ((p as usize & !7) - HEADER) as *mut AlignedHeader
}

unsafe extern "win64" fn _aligned_offset_malloc(size: usize, align: usize, offset: usize) -> *mut c_void {
    if !align.is_power_of_two() || (size != 0 && offset >= size) {
        invalid_parameter("_aligned_offset_malloc");
        set_errno(EINVAL);
        return std::ptr::null_mut();
    }
    let align = align.max(8);
    let Some(total) = size.checked_add(align + HEADER + 8) else {
        set_errno(ENOMEM);
        return std::ptr::null_mut();
    };
    // SAFETY: plain allocation.
    let raw = unsafe { libc::malloc(total) };
    if raw.is_null() {
        set_errno(ENOMEM);
        return std::ptr::null_mut();
    }
    // The first address past the header where `p + offset` is aligned.
    let lowest = raw as usize + HEADER + 8;
    let p = (lowest + offset).next_multiple_of(align) - offset;
    let header = header_of(p as *mut c_void);
    // SAFETY: inside the allocation, below `p`.
    unsafe { header.write(AlignedHeader { raw, size }) };
    p as *mut c_void
}

unsafe extern "win64" fn _aligned_malloc(size: usize, align: usize) -> *mut c_void {
    // SAFETY: as above.
    unsafe { _aligned_offset_malloc(size, align, 0) }
}

unsafe extern "win64" fn _aligned_free(p: *mut c_void) {
    if !p.is_null() {
        // SAFETY: an aligned block: its header is below it.
        unsafe { libc::free((*header_of(p)).raw) }
    }
}

unsafe extern "win64" fn _aligned_msize(p: *mut c_void, _align: usize, _offset: usize) -> usize {
    if p.is_null() {
        invalid_parameter("_aligned_msize");
        set_errno(EINVAL);
        return usize::MAX;
    }
    // SAFETY: as above.
    unsafe { (*header_of(p)).size }
}

unsafe extern "win64" fn _aligned_offset_realloc(p: *mut c_void, size: usize, align: usize, offset: usize) -> *mut c_void {
    // SAFETY: an aligned block of the title's, if any.
    unsafe {
        if p.is_null() {
            return _aligned_offset_malloc(size, align, offset);
        }
        if size == 0 {
            _aligned_free(p);
            return std::ptr::null_mut();
        }
        let q = _aligned_offset_malloc(size, align, offset);
        if !q.is_null() {
            let old = (*header_of(p)).size;
            std::ptr::copy_nonoverlapping(p.cast::<u8>(), q.cast::<u8>(), old.min(size));
            _aligned_free(p);
        }
        q
    }
}

unsafe extern "win64" fn _aligned_realloc(p: *mut c_void, size: usize, align: usize) -> *mut c_void {
    // SAFETY: as above.
    unsafe { _aligned_offset_realloc(p, size, align, 0) }
}

unsafe extern "win64" fn _aligned_offset_recalloc(
    p: *mut c_void,
    count: usize,
    size: usize,
    align: usize,
    offset: usize,
) -> *mut c_void {
    let Some(total) = count.checked_mul(size) else {
        set_errno(ENOMEM);
        return std::ptr::null_mut();
    };
    // SAFETY: as above.
    unsafe {
        let old = if p.is_null() { 0 } else { (*header_of(p)).size };
        let q = _aligned_offset_realloc(p, total, align, offset);
        if !q.is_null() && total > old {
            std::ptr::write_bytes(q.cast::<u8>().add(old), 0, total - old);
        }
        q
    }
}

unsafe extern "win64" fn _aligned_recalloc(p: *mut c_void, count: usize, size: usize, align: usize) -> *mut c_void {
    // SAFETY: as above.
    unsafe { _aligned_offset_recalloc(p, count, size, align, 0) }
}

// --- memory functions -------------------------------------------------------

unsafe extern "win64" fn memcpy(dest: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    // SAFETY: the title's buffers.
    unsafe { libc::memcpy(dest, src, n) }
}

unsafe extern "win64" fn memmove(dest: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    // SAFETY: the title's buffers.
    unsafe { libc::memmove(dest, src, n) }
}

unsafe extern "win64" fn memset(dest: *mut c_void, c: i32, n: usize) -> *mut c_void {
    // SAFETY: the title's buffer.
    unsafe { libc::memset(dest, c, n) }
}

unsafe extern "win64" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    // SAFETY: the title's buffers.
    unsafe { libc::memcmp(a, b, n) }
}

unsafe extern "win64" fn memchr(s: *const c_void, c: i32, n: usize) -> *mut c_void {
    // SAFETY: the title's buffer.
    unsafe { libc::memchr(s, c, n) }
}

unsafe extern "win64" fn _memicmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    // SAFETY: the title's buffers.
    let (a, b) = unsafe { (std::slice::from_raw_parts(a.cast::<u8>(), n), std::slice::from_raw_parts(b.cast::<u8>(), n)) };
    for (&x, &y) in a.iter().zip(b) {
        let (x, y) = (x.to_ascii_lowercase(), y.to_ascii_lowercase());
        if x != y {
            return i32::from(x) - i32::from(y);
        }
    }
    0
}

unsafe extern "win64" fn _memccpy(dest: *mut c_void, src: *const c_void, c: i32, n: usize) -> *mut c_void {
    let (dest, src) = (dest.cast::<u8>(), src.cast::<u8>());
    for i in 0..n {
        // SAFETY: the title's buffers, `n` bytes each.
        unsafe {
            let b = *src.add(i);
            *dest.add(i) = b;
            if b == c as u8 {
                return dest.add(i + 1).cast();
            }
        }
    }
    std::ptr::null_mut()
}

/// `memcpy_s`/`memmove_s`: checked copies of `count` units of `unit` bytes.
unsafe fn copy_checked(dest: *mut c_void, size: usize, src: *const c_void, count: usize, unit: usize, name: &str) -> i32 {
    if count == 0 {
        return 0;
    }
    if dest.is_null() {
        invalid_parameter(name);
        set_errno(EINVAL);
        return EINVAL;
    }
    if src.is_null() || size < count {
        // SAFETY: the title's buffer of `size` units.
        unsafe { std::ptr::write_bytes(dest.cast::<u8>(), 0, size * unit) };
        invalid_parameter(name);
        let e = if src.is_null() { EINVAL } else { ERANGE };
        set_errno(e);
        return e;
    }
    // SAFETY: both buffers hold `count` units (checked above).
    unsafe { std::ptr::copy(src.cast::<u8>(), dest.cast::<u8>(), count * unit) };
    0
}

unsafe extern "win64" fn memcpy_s(dest: *mut c_void, size: usize, src: *const c_void, count: usize) -> i32 {
    // SAFETY: as `copy_checked`.
    unsafe { copy_checked(dest, size, src, count, 1, "memcpy_s") }
}

unsafe extern "win64" fn memmove_s(dest: *mut c_void, size: usize, src: *const c_void, count: usize) -> i32 {
    // SAFETY: as `copy_checked`.
    unsafe { copy_checked(dest, size, src, count, 1, "memmove_s") }
}

unsafe extern "win64" fn wmemcpy_s(dest: *mut c_void, size: usize, src: *const c_void, count: usize) -> i32 {
    // SAFETY: as `copy_checked`.
    unsafe { copy_checked(dest, size, src, count, 2, "wmemcpy_s") }
}

unsafe extern "win64" fn wmemmove_s(dest: *mut c_void, size: usize, src: *const c_void, count: usize) -> i32 {
    // SAFETY: as `copy_checked`.
    unsafe { copy_checked(dest, size, src, count, 2, "wmemmove_s") }
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: malloc, free, calloc, realloc, _msize, _expand, _recalloc, _callnewh, _heapchk, _heapmin,
        _get_heap_handle, _aligned_malloc, _aligned_offset_malloc, _aligned_free, _aligned_msize, _aligned_realloc,
        _aligned_offset_realloc, _aligned_recalloc, _aligned_offset_recalloc, memcpy, memmove, memset, memcmp, memchr,
        _memicmp, _memccpy, memcpy_s, memmove_s, wmemcpy_s, wmemmove_s);
    t.insert("_malloc_base", malloc as *const () as usize);
    t.insert("_free_base", free as *const () as usize);
    t.insert("_calloc_base", calloc as *const () as usize);
    t.insert("_realloc_base", realloc as *const () as usize);
    t.insert("_msize_base", _msize as *const () as usize);
    t.insert("_expand_base", _expand as *const () as usize);
    t.insert("_recalloc_base", _recalloc as *const () as usize);
    t.insert("_memicmp_l", _memicmp as *const () as usize);
}
