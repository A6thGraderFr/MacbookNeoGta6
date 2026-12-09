//! Memory: `VirtualAlloc` and the rest over [`crate::vm`], heaps
//! (`HeapAlloc`), and the old `Local*`/`Global*` functions.
//!
//! Every heap block comes from the host's `malloc` with a 16-byte header in
//! front (its size and its heap), so blocks stay 16-byte aligned as
//! Windows' are and `HeapSize` answers the size asked for. A heap the title
//! creates keeps a list of its blocks, which `HeapDestroy` frees; the
//! process heap does not need one.

use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::{CURRENT_PROCESS, Object, Table, close_handle, error, fail, new_handle, object};
use crate::crt::exports;
use crate::vm;

// --- virtual memory ----------------------------------------------------------------

fn vm_fail<T>(e: vm::VmError, value: T) -> T {
    fail(e.win32(), value)
}

unsafe extern "win64" fn VirtualAlloc(at: usize, size: usize, flags: u32, protect: u32) -> usize {
    vm::allocate(at, size, flags, protect).unwrap_or_else(|e| vm_fail(e, 0))
}

unsafe extern "win64" fn VirtualAllocEx(process: usize, at: usize, size: usize, flags: u32, protect: u32) -> usize {
    if process != CURRENT_PROCESS {
        return fail(error::ACCESS_DENIED, 0);
    }
    vm::allocate(at, size, flags, protect).unwrap_or_else(|e| vm_fail(e, 0))
}

/// `MEM_EXTENDED_PARAMETER`: a type in its low 8 bits, then a value.
#[repr(C)]
struct ExtendedParameter {
    kind: u64,
    value: usize,
}

/// `MEM_ADDRESS_REQUIREMENTS`.
#[repr(C)]
struct AddressRequirements {
    lowest: usize,
    highest: usize,
    alignment: usize,
}

const MEM_EXTENDED_PARAMETER_ADDRESS_REQUIREMENTS: u64 = 1;

unsafe extern "win64" fn VirtualAlloc2(
    process: usize,
    at: usize,
    size: usize,
    flags: u32,
    protect: u32,
    parameters: *const ExtendedParameter,
    count: u32,
) -> usize {
    if process != CURRENT_PROCESS && process != 0 {
        return fail(error::ACCESS_DENIED, 0);
    }
    let params: &[ExtendedParameter] =
        // SAFETY: the caller's array of `count` parameters.
        if parameters.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(parameters, count as usize) } };
    for p in params {
        if p.kind & 0xff == MEM_EXTENDED_PARAMETER_ADDRESS_REQUIREMENTS && p.value != 0 && at == 0 {
            // SAFETY: the parameter's MEM_ADDRESS_REQUIREMENTS.
            let r = unsafe { &*(p.value as *const AddressRequirements) };
            let highest = if r.highest == 0 { vm::USER_LIMIT } else { r.highest };
            return vm::allocate_in(r.lowest, highest, r.alignment, size, flags, protect)
                .unwrap_or_else(|e| vm_fail(e, 0));
        }
    }
    vm::allocate(at, size, flags, protect).unwrap_or_else(|e| vm_fail(e, 0))
}

unsafe extern "win64" fn VirtualFree(at: usize, size: usize, flags: u32) -> i32 {
    vm::free(at, size, flags).map_or_else(|e| vm_fail(e, 0), |()| 1)
}

unsafe extern "win64" fn VirtualFreeEx(process: usize, at: usize, size: usize, flags: u32) -> i32 {
    if process != CURRENT_PROCESS {
        return fail(error::ACCESS_DENIED, 0);
    }
    vm::free(at, size, flags).map_or_else(|e| vm_fail(e, 0), |()| 1)
}

unsafe extern "win64" fn VirtualProtect(at: usize, size: usize, protect: u32, old: *mut u32) -> i32 {
    if old.is_null() {
        return fail(error::NOACCESS, 0);
    }
    match vm::protect(at, size, protect) {
        Ok(before) => {
            // SAFETY: the caller's out parameter.
            unsafe { *old = before };
            1
        }
        Err(e) => vm_fail(e, 0),
    }
}

unsafe extern "win64" fn VirtualProtectEx(process: usize, at: usize, size: usize, protect: u32, old: *mut u32) -> i32 {
    if process != CURRENT_PROCESS {
        return fail(error::ACCESS_DENIED, 0);
    }
    // SAFETY: as above.
    unsafe { VirtualProtect(at, size, protect, old) }
}

/// `MEMORY_BASIC_INFORMATION`.
#[repr(C)]
pub(crate) struct MemoryBasicInformation {
    pub base: usize,
    pub allocation_base: usize,
    pub allocation_protect: u32,
    pub partition_id: u16,
    pub region_size: usize,
    pub state: u32,
    pub protect: u32,
    pub kind: u32,
}

const _: () = assert!(std::mem::size_of::<MemoryBasicInformation>() == 48);

unsafe extern "win64" fn VirtualQuery(at: usize, info: *mut MemoryBasicInformation, length: usize) -> usize {
    if length < std::mem::size_of::<MemoryBasicInformation>() {
        return fail(error::BAD_LENGTH, 0);
    }
    let Some(q) = vm::query(at) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    // SAFETY: the caller's structure, of the length checked.
    unsafe {
        info.write(MemoryBasicInformation {
            base: q.base,
            allocation_base: q.allocation_base,
            allocation_protect: q.allocation_protect,
            partition_id: 0,
            region_size: q.size,
            state: q.state,
            protect: q.protect,
            kind: q.kind,
        });
    }
    std::mem::size_of::<MemoryBasicInformation>()
}

unsafe extern "win64" fn VirtualQueryEx(
    process: usize,
    at: usize,
    info: *mut MemoryBasicInformation,
    length: usize,
) -> usize {
    if process != CURRENT_PROCESS {
        return fail(error::ACCESS_DENIED, 0);
    }
    // SAFETY: as above.
    unsafe { VirtualQuery(at, info, length) }
}

const WRITE_WATCH_FLAG_RESET: u32 = 1;

unsafe extern "win64" fn GetWriteWatch(
    flags: u32,
    base: usize,
    size: usize,
    addresses: *mut usize,
    count: *mut usize,
    granularity: *mut u32,
) -> u32 {
    if addresses.is_null() || count.is_null() {
        return error::INVALID_PARAMETER;
    }
    match vm::written(base, size, flags & WRITE_WATCH_FLAG_RESET != 0) {
        Ok(pages) => {
            // SAFETY: the caller's array of `*count` addresses, and its
            // out parameters.
            unsafe {
                let n = pages.len().min(*count);
                std::ptr::copy_nonoverlapping(pages.as_ptr(), addresses, n);
                *count = n;
                if !granularity.is_null() {
                    *granularity = vm::PAGE as u32;
                }
            }
            0
        }
        Err(e) => e.win32(),
    }
}

unsafe extern "win64" fn ResetWriteWatch(base: usize, size: usize) -> u32 {
    vm::reset_written(base, size).map_or_else(|e| e.win32(), |()| 0)
}

/// Every page stays resident anyway (the host decides), and code is
/// coherent on x86: these change nothing.
unsafe extern "win64" fn VirtualLock(_at: usize, _size: usize) -> i32 {
    1
}

unsafe extern "win64" fn VirtualUnlock(_at: usize, _size: usize) -> i32 {
    1
}

unsafe extern "win64" fn FlushInstructionCache(_process: usize, _at: usize, _size: usize) -> i32 {
    1
}

unsafe extern "win64" fn FlushProcessWriteBuffers() {
    std::sync::atomic::fence(Ordering::SeqCst);
}

unsafe extern "win64" fn PrefetchVirtualMemory(_process: usize, _count: usize, _ranges: usize, _flags: u32) -> i32 {
    1
}

unsafe extern "win64" fn DiscardVirtualMemory(_at: usize, _size: usize) -> u32 {
    0
}

unsafe extern "win64" fn OfferVirtualMemory(_at: usize, _size: usize, _priority: u32) -> u32 {
    0
}

unsafe extern "win64" fn ReclaimVirtualMemory(_at: usize, _size: usize) -> u32 {
    0
}

unsafe extern "win64" fn GetLargePageMinimum() -> usize {
    // Large pages are accepted and given as normal ones.
    0x20_0000
}

// --- heaps ------------------------------------------------------------------------

/// A heap: the process heap, or one the title made, which tracks its
/// blocks so that `HeapDestroy` frees them.
pub(crate) struct Heap {
    blocks: Option<Mutex<HashSet<usize>>>,
}

const HEADER: usize = 16;
const HEAP_GENERATE_EXCEPTIONS: u32 = 0x4;
const HEAP_ZERO_MEMORY: u32 = 0x8;
const HEAP_REALLOC_IN_PLACE_ONLY: u32 = 0x10;
const STATUS_NO_MEMORY: u32 = 0xC000_0017;

static PROCESS_HEAP: AtomicUsize = AtomicUsize::new(0);

/// The process heap's handle (`GetProcessHeap`, the PEB's `ProcessHeap`).
pub(crate) fn process_heap() -> usize {
    match PROCESS_HEAP.load(Ordering::Acquire) {
        0 => {
            static MADE: Mutex<()> = Mutex::new(());
            let _guard = MADE.lock().unwrap_or_else(|e| e.into_inner());
            match PROCESS_HEAP.load(Ordering::Acquire) {
                0 => {
                    let handle = new_handle(Arc::new(Object::Heap(Heap { blocks: None })));
                    PROCESS_HEAP.store(handle, Ordering::Release);
                    handle
                }
                handle => handle,
            }
        }
        handle => handle,
    }
}

/// The heap behind a handle: `None` for the process heap, which needs no
/// lookup (and for a handle that is no heap, which Windows would crash on).
fn heap(handle: usize) -> Option<Arc<Object>> {
    if handle == PROCESS_HEAP.load(Ordering::Relaxed) {
        return None;
    }
    object(handle).filter(|o| matches!(&**o, Object::Heap(_)))
}

fn track(heap: &Option<Arc<Object>>, block: usize, add: bool) {
    if let Some(Object::Heap(Heap { blocks: Some(blocks) })) = heap.as_deref() {
        let mut blocks = blocks.lock().unwrap_or_else(|e| e.into_inner());
        if add {
            blocks.insert(block)
        } else {
            blocks.remove(&block)
        };
    }
}

/// The size a block was given.
unsafe fn block_size(p: *mut c_void) -> usize {
    // SAFETY: a block of ours, its header below it.
    unsafe { *p.cast::<u8>().sub(HEADER).cast::<usize>() }
}

/// A new block of `size` bytes, zeroed if asked; null without memory.
pub(crate) fn allocate(size: usize, zero: bool) -> *mut c_void {
    let Some(total) = size.checked_add(HEADER) else {
        return std::ptr::null_mut();
    };
    // SAFETY: a fresh host block, its header written before it is used.
    unsafe {
        let raw = if zero { libc::calloc(1, total) } else { libc::malloc(total) };
        if raw.is_null() {
            return raw;
        }
        *raw.cast::<usize>() = size;
        raw.cast::<u8>().add(HEADER).cast()
    }
}

/// Frees a block of [`allocate`] (null is nothing).
pub(crate) fn release(p: *mut c_void) {
    if !p.is_null() {
        // SAFETY: a block of ours: its host block starts at the header.
        unsafe { libc::free(p.cast::<u8>().sub(HEADER).cast()) };
    }
}

/// A copy of a wide string (NUL added) that `LocalFree` frees.
pub(crate) fn local_copy(text: &[u16]) -> *mut u16 {
    let p = allocate((text.len() + 1) * 2, false).cast::<u16>();
    if !p.is_null() {
        // SAFETY: room for the text and its NUL.
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
            *p.add(text.len()) = 0;
        }
    }
    p
}

fn out_of_memory(flags: u32) -> *mut c_void {
    if flags & HEAP_GENERATE_EXCEPTIONS != 0 {
        // SAFETY: raises a Windows exception for the title's handlers.
        unsafe { crate::exception::raise_exception(STATUS_NO_MEMORY, 0, 0, std::ptr::null()) };
    }
    std::ptr::null_mut()
}

unsafe extern "win64" fn GetProcessHeap() -> usize {
    process_heap()
}

unsafe extern "win64" fn GetProcessHeaps(count: u32, heaps: *mut usize) -> u32 {
    if count >= 1 && !heaps.is_null() {
        // SAFETY: the caller's array of `count` handles.
        unsafe { *heaps = process_heap() };
    }
    1
}

unsafe extern "win64" fn HeapCreate(_options: u32, _initial: usize, _maximum: usize) -> usize {
    new_handle(Arc::new(Object::Heap(Heap { blocks: Some(Mutex::new(HashSet::new())) })))
}

unsafe extern "win64" fn HeapDestroy(handle: usize) -> i32 {
    if handle == PROCESS_HEAP.load(Ordering::Relaxed) {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let Some(o) = heap(handle) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    if let Object::Heap(Heap { blocks: Some(blocks) }) = &*o {
        for block in std::mem::take(&mut *blocks.lock().unwrap_or_else(|e| e.into_inner())) {
            release(block as *mut c_void);
        }
    }
    close_handle(handle);
    1
}

unsafe extern "win64" fn HeapAlloc(handle: usize, flags: u32, size: usize) -> *mut c_void {
    let h = heap(handle);
    let p = allocate(size, flags & HEAP_ZERO_MEMORY != 0);
    if p.is_null() {
        return out_of_memory(flags);
    }
    track(&h, p as usize, true);
    p
}

unsafe extern "win64" fn HeapFree(handle: usize, _flags: u32, p: *mut c_void) -> i32 {
    if !p.is_null() {
        track(&heap(handle), p as usize, false);
        release(p);
    }
    1
}

unsafe extern "win64" fn HeapReAlloc(handle: usize, flags: u32, p: *mut c_void, size: usize) -> *mut c_void {
    if p.is_null() {
        return fail(error::INVALID_PARAMETER, std::ptr::null_mut());
    }
    // SAFETY: a block of ours.
    let old = unsafe { block_size(p) };
    if flags & HEAP_REALLOC_IN_PLACE_ONLY != 0 {
        if size > old {
            return fail(error::NOT_ENOUGH_MEMORY, std::ptr::null_mut());
        }
        // SAFETY: as above; the block only shrinks.
        unsafe { *p.cast::<u8>().sub(HEADER).cast::<usize>() = size };
        return p;
    }
    let h = heap(handle);
    let Some(total) = size.checked_add(HEADER) else {
        return out_of_memory(flags);
    };
    // SAFETY: the host block behind ours, moved by realloc.
    let raw = unsafe { libc::realloc(p.cast::<u8>().sub(HEADER).cast(), total) };
    if raw.is_null() {
        return out_of_memory(flags);
    }
    // SAFETY: the new host block, `total` bytes.
    let q = unsafe {
        *raw.cast::<usize>() = size;
        let q = raw.cast::<u8>().add(HEADER);
        if flags & HEAP_ZERO_MEMORY != 0 && size > old {
            std::ptr::write_bytes(q.add(old), 0, size - old);
        }
        q.cast::<c_void>()
    };
    if q != p {
        track(&h, p as usize, false);
        track(&h, q as usize, true);
    }
    q
}

unsafe extern "win64" fn HeapSize(_handle: usize, _flags: u32, p: *const c_void) -> usize {
    if p.is_null() {
        return usize::MAX;
    }
    // SAFETY: a block of ours.
    unsafe { block_size(p.cast_mut()) }
}

unsafe extern "win64" fn HeapValidate(_handle: usize, _flags: u32, _p: *const c_void) -> i32 {
    1
}

unsafe extern "win64" fn HeapCompact(_handle: usize, _flags: u32) -> usize {
    // The largest block the heap could hand out: as good as unbounded.
    0x7fff_ffff
}

unsafe extern "win64" fn HeapLock(_handle: usize) -> i32 {
    1
}

unsafe extern "win64" fn HeapUnlock(_handle: usize) -> i32 {
    1
}

unsafe extern "win64" fn HeapSetInformation(_handle: usize, _class: u32, _info: *const c_void, _length: usize) -> i32 {
    1
}

unsafe extern "win64" fn HeapQueryInformation(
    _handle: usize,
    class: u32,
    info: *mut c_void,
    length: usize,
    returned: *mut usize,
) -> i32 {
    // HeapCompatibilityInformation: 2, the low-fragmentation heap.
    if class != 0 {
        return fail(error::NOT_SUPPORTED, 0);
    }
    if !returned.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *returned = 4 };
    }
    if length < 4 || info.is_null() {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    // SAFETY: the caller's buffer of `length` bytes.
    unsafe { *info.cast::<u32>() = 2 };
    1
}

unsafe extern "win64" fn HeapWalk(_handle: usize, _entry: *mut c_void) -> i32 {
    fail(error::NO_MORE_ITEMS, 0)
}

// --- Local and Global ----------------------------------------------------------------

/// `LMEM_ZEROINIT`, `GMEM_ZEROINIT`. Moveable memory is fixed here: its
/// handle is its address, and locking gives it back.
const ZEROINIT: u32 = 0x40;
const MODIFY: u32 = 0x80;

unsafe extern "win64" fn LocalAlloc(flags: u32, size: usize) -> *mut c_void {
    let p = allocate(size, flags & ZEROINIT != 0);
    if p.is_null() { fail(error::NOT_ENOUGH_MEMORY, p) } else { p }
}

unsafe extern "win64" fn LocalFree(p: *mut c_void) -> *mut c_void {
    release(p);
    std::ptr::null_mut()
}

unsafe extern "win64" fn LocalReAlloc(p: *mut c_void, size: usize, flags: u32) -> *mut c_void {
    if flags & MODIFY != 0 {
        return p;
    }
    let heap = process_heap();
    let zero = if flags & ZEROINIT != 0 { HEAP_ZERO_MEMORY } else { 0 };
    // SAFETY: a block of ours.
    let q = unsafe { HeapReAlloc(heap, zero, p, size) };
    if q.is_null() { fail(error::NOT_ENOUGH_MEMORY, q) } else { q }
}

unsafe extern "win64" fn LocalSize(p: *mut c_void) -> usize {
    // SAFETY: a block of ours.
    if p.is_null() { 0 } else { unsafe { block_size(p) } }
}

unsafe extern "win64" fn LocalLock(p: *mut c_void) -> *mut c_void {
    p
}

unsafe extern "win64" fn LocalUnlock(_p: *mut c_void) -> i32 {
    // Not locked any more: 0 with no error.
    super::set_error(error::SUCCESS);
    0
}

unsafe extern "win64" fn LocalHandle(p: *mut c_void) -> *mut c_void {
    p
}

unsafe extern "win64" fn LocalFlags(_p: *mut c_void) -> u32 {
    0
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: VirtualAlloc, VirtualAllocEx, VirtualAlloc2, VirtualFree, VirtualFreeEx, VirtualProtect, VirtualProtectEx,
        VirtualQuery, VirtualQueryEx, GetWriteWatch, ResetWriteWatch, VirtualLock, VirtualUnlock, FlushInstructionCache,
        FlushProcessWriteBuffers, PrefetchVirtualMemory, DiscardVirtualMemory, OfferVirtualMemory, ReclaimVirtualMemory,
        GetLargePageMinimum, GetProcessHeap, GetProcessHeaps, HeapCreate, HeapDestroy, HeapAlloc, HeapFree, HeapReAlloc,
        HeapSize, HeapValidate, HeapCompact, HeapLock, HeapUnlock, HeapSetInformation, HeapQueryInformation, HeapWalk,
        LocalAlloc, LocalFree, LocalReAlloc, LocalSize, LocalLock, LocalUnlock, LocalHandle, LocalFlags);
    // The Global functions are the Local ones.
    let same: &[(&'static str, &str)] = &[
        ("GlobalAlloc", "LocalAlloc"),
        ("GlobalFree", "LocalFree"),
        ("GlobalReAlloc", "LocalReAlloc"),
        ("GlobalSize", "LocalSize"),
        ("GlobalLock", "LocalLock"),
        ("GlobalUnlock", "LocalUnlock"),
        ("GlobalHandle", "LocalHandle"),
        ("GlobalFlags", "LocalFlags"),
        ("VirtualAllocFromApp", "VirtualAlloc"),
        ("VirtualProtectFromApp", "VirtualProtect"),
        ("RtlAllocateHeap", "HeapAlloc"),
        ("RtlFreeHeap", "HeapFree"),
        ("RtlReAllocateHeap", "HeapReAlloc"),
        ("RtlSizeHeap", "HeapSize"),
    ];
    for &(alias, name) in same {
        let at = t[name];
        t.insert(alias, at);
    }
}
