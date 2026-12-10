//! Windows virtual memory over POSIX `mmap`.
//!
//! The title (and Mac-Loader's own `xmem`) works with the Windows model:
//! reservations at 64 KiB granularity, pages committed and decommitted
//! inside them, a protection per page, guard pages, write watching
//! (`MEM_WRITE_WATCH`, `GetWriteWatch`) and placeholders
//! (`MEM_RESERVE_PLACEHOLDER`). POSIX has address ranges and protections
//! only, so the model lives in a table here ([`Space`]) and each operation
//! becomes `mmap` / `mprotect` calls on the ranges it changes:
//!
//! - a reservation is an anonymous `PROT_NONE`, `MAP_NORESERVE` mapping:
//!   address space, no memory;
//! - committing changes the pages' protection; the kernel gives each page
//!   its memory, zeroed, at its first touch;
//! - decommitting maps fresh `PROT_NONE` pages over the range (macOS'
//!   `MADV_DONTNEED` does not promise zeros on the next touch);
//! - a guard page is mapped `PROT_NONE` until its first access, which the
//!   fault path ([`fault`]) reports once and then lets through;
//! - a watched page is mapped read-only until its first write, which the
//!   fault path records and lets through;
//! - a placeholder is a reservation the table marks as one: splitting and
//!   joining placeholders changes only the table, and a section view
//!   replaces one with a single `mmap(MAP_FIXED)` (`crate::section`).
//!
//! Addresses outside every allocation of this table read as free, though
//! the host process may use them (the Rust heap, system libraries): a fixed
//! reservation asks the kernel for exactly its range and fails rather than
//! take what it was not given.
//!
//! Pages are 4 KiB, as on Windows: Linux x86-64 has them, and Rosetta gives
//! x86-64 processes 4 KiB pages on Apple silicon.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

/// A page, as Windows and the title count them.
pub const PAGE: usize = 0x1000;
/// Where reservations start: Windows' allocation granularity.
pub const GRANULARITY: usize = 0x1_0000;
/// The last user address of a Windows x64 process (128 TiB).
pub const USER_LIMIT: usize = 0x7fff_ffff_ffff;

// Windows' page protections.
pub const PAGE_NOACCESS: u32 = 0x01;
pub const PAGE_READONLY: u32 = 0x02;
pub const PAGE_READWRITE: u32 = 0x04;
pub const PAGE_WRITECOPY: u32 = 0x08;
pub const PAGE_EXECUTE: u32 = 0x10;
pub const PAGE_EXECUTE_READ: u32 = 0x20;
pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
pub const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
pub const PAGE_GUARD: u32 = 0x100;
pub const PAGE_NOCACHE: u32 = 0x200;
pub const PAGE_WRITECOMBINE: u32 = 0x400;

// Windows' allocation types and states.
pub const MEM_COMMIT: u32 = 0x1000;
pub const MEM_RESERVE: u32 = 0x2000;
pub const MEM_REPLACE_PLACEHOLDER: u32 = 0x4000;
pub const MEM_DECOMMIT: u32 = 0x4000;
pub const MEM_RELEASE: u32 = 0x8000;
pub const MEM_FREE: u32 = 0x1_0000;
pub const MEM_PRIVATE: u32 = 0x2_0000;
pub const MEM_RESERVE_PLACEHOLDER: u32 = 0x4_0000;
pub const MEM_MAPPED: u32 = 0x4_0000;
pub const MEM_RESET: u32 = 0x8_0000;
pub const MEM_TOP_DOWN: u32 = 0x10_0000;
pub const MEM_WRITE_WATCH: u32 = 0x20_0000;
pub const MEM_RESET_UNDO: u32 = 0x100_0000;
pub const MEM_IMAGE: u32 = 0x100_0000;
pub const MEM_LARGE_PAGES: u32 = 0x2000_0000;
/// With `MEM_RELEASE`: joins placeholders that lie side by side.
pub const MEM_COALESCE_PLACEHOLDERS: u32 = 0x1;
/// With `MEM_RELEASE`: splits a placeholder, or turns memory back into one.
pub const MEM_PRESERVE_PLACEHOLDER: u32 = 0x2;

/// Why an operation was refused, with the codes Windows gives for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum VmError {
    #[error("the range conflicts with memory already there")]
    Conflict,
    #[error("the address is in no allocation")]
    NotAllocated,
    #[error("the address is not the start of its allocation")]
    NotAtBase,
    #[error("the pages are not committed")]
    NotCommitted,
    #[error("invalid parameter")]
    InvalidParameter,
    #[error("invalid page protection")]
    InvalidProtection,
    #[error("no memory or address space left")]
    NoMemory,
}

impl VmError {
    /// The `NTSTATUS` the `Nt*` call returns.
    pub fn ntstatus(self) -> u32 {
        match self {
            VmError::Conflict => 0xC000_0018,          // STATUS_CONFLICTING_ADDRESSES
            VmError::NotAllocated => 0xC000_00A0,      // STATUS_MEMORY_NOT_ALLOCATED
            VmError::NotAtBase => 0xC000_009F,         // STATUS_FREE_VM_NOT_AT_BASE
            VmError::NotCommitted => 0xC000_002D,      // STATUS_NOT_COMMITTED
            VmError::InvalidParameter => 0xC000_000D,  // STATUS_INVALID_PARAMETER
            VmError::InvalidProtection => 0xC000_0045, // STATUS_INVALID_PAGE_PROTECTION
            VmError::NoMemory => 0xC000_0017,          // STATUS_NO_MEMORY
        }
    }

    /// The Win32 error `GetLastError` reports after the kernel32 call.
    pub fn win32(self) -> u32 {
        match self {
            VmError::Conflict | VmError::NotAllocated | VmError::NotAtBase | VmError::NotCommitted => 487, // ERROR_INVALID_ADDRESS
            VmError::InvalidParameter | VmError::InvalidProtection => 87, // ERROR_INVALID_PARAMETER
            VmError::NoMemory => 8,                                         // ERROR_NOT_ENOUGH_MEMORY
        }
    }
}

/// What an allocation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Private memory (`VirtualAlloc`).
    Private,
    /// A placeholder: reserved, for a view or private memory to replace.
    Placeholder,
    /// A view of a section (`crate::section`).
    Mapped,
    /// A mapped executable image (`crate::image`).
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Reserved,
    Committed,
}

#[derive(Debug, Clone, Copy)]
struct Page {
    state: State,
    /// Windows protection, `PAGE_GUARD` included while the guard holds.
    protect: u32,
    /// Written since the last reset (write watching).
    dirty: bool,
}

struct Allocation {
    size: usize,
    protect: u32,
    kind: Kind,
    write_watch: bool,
    pages: Vec<Page>,
}

/// One region of like pages, as `VirtualQuery` reports it
/// (`MEMORY_BASIC_INFORMATION`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BasicInfo {
    pub base: usize,
    pub allocation_base: usize,
    pub allocation_protect: u32,
    pub size: usize,
    /// `MEM_COMMIT`, `MEM_RESERVE` or `MEM_FREE`.
    pub state: u32,
    /// 0 unless committed.
    pub protect: u32,
    /// `MEM_PRIVATE`, `MEM_MAPPED`, `MEM_IMAGE`, or 0 when free.
    pub kind: u32,
}

/// The table of every allocation, by base.
#[derive(Default)]
struct Space {
    allocations: BTreeMap<usize, Allocation>,
}

static SPACE: Mutex<Space> = Mutex::new(Space { allocations: BTreeMap::new() });

fn space() -> MutexGuard<'static, Space> {
    SPACE.lock().unwrap_or_else(|e| e.into_inner())
}

fn page_down(at: usize) -> usize {
    at & !(PAGE - 1)
}

fn page_up(at: usize) -> Option<usize> {
    at.checked_add(PAGE - 1).map(page_down)
}

/// `[at, at + size)` widened to whole pages, as Windows does.
fn pages_of(at: usize, size: usize) -> Result<(usize, usize), VmError> {
    let start = page_down(at);
    let end = at.checked_add(size).and_then(page_up).ok_or(VmError::InvalidParameter)?;
    if size == 0 || end > USER_LIMIT + 1 {
        return Err(VmError::InvalidParameter);
    }
    Ok((start, end))
}

/// Whether `protect` names exactly one base protection (and only the
/// modifiers Windows allows with it).
pub fn valid_protection(protect: u32) -> bool {
    let base = protect & 0xff;
    let modifiers = protect & !0xff;
    base.count_ones() == 1 && modifiers & !(PAGE_GUARD | PAGE_NOCACHE | PAGE_WRITECOMBINE) == 0
}

/// Whether pages of `protect` can be written.
pub fn writable(protect: u32) -> bool {
    protect & (PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY) != 0
}

/// Whether pages of `protect` can be executed.
pub fn executable(protect: u32) -> bool {
    protect & (PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY) != 0
}

/// The POSIX protection of a Windows one (cache modifiers dropped).
pub fn posix_protection(protect: u32) -> libc::c_int {
    if protect & PAGE_GUARD != 0 {
        return libc::PROT_NONE;
    }
    match protect & 0xff {
        PAGE_READONLY => libc::PROT_READ,
        PAGE_READWRITE | PAGE_WRITECOPY => libc::PROT_READ | libc::PROT_WRITE,
        PAGE_EXECUTE | PAGE_EXECUTE_READ => libc::PROT_READ | libc::PROT_EXEC,
        PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY => libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
        _ => libc::PROT_NONE,
    }
}

/// What a page is mapped as now: its protection, less write while watched
/// and clean.
fn effective(page: &Page, watched: bool) -> libc::c_int {
    if page.state != State::Committed {
        return libc::PROT_NONE;
    }
    let prot = posix_protection(page.protect);
    if watched && !page.dirty && writable(page.protect) { prot & !libc::PROT_WRITE } else { prot }
}

// --- the kernel calls ------------------------------------------------------

/// Anonymous `PROT_NONE` address space: at `at` exactly (`fixed`, over our
/// own range), at `at` if the kernel agrees (a hint), or anywhere (0).
///
/// # Safety
/// With `fixed`, `[at, at + len)` must be address space this table owns:
/// what was mapped there is replaced.
unsafe fn map_none(at: usize, len: usize, fixed: bool) -> Option<usize> {
    let flags = libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_NORESERVE | if fixed { libc::MAP_FIXED } else { 0 };
    // SAFETY: anonymous memory; a fixed mapping only over our own range (the caller).
    let p = unsafe { libc::mmap(at as *mut libc::c_void, len, libc::PROT_NONE, flags, -1, 0) };
    if p == libc::MAP_FAILED {
        return None;
    }
    if !fixed && at != 0 && p as usize != at {
        // The kernel put it elsewhere: the range was not free.
        // SAFETY: the mapping just made.
        unsafe { libc::munmap(p, len) };
        return None;
    }
    Some(p as usize)
}

/// # Safety
/// `[at, at + len)` must be address space this table owns.
unsafe fn unmap(at: usize, len: usize) {
    // SAFETY: the caller's range.
    unsafe { libc::munmap(at as *mut libc::c_void, len) };
}

/// # Safety
/// `[at, at + len)` must be address space this table owns.
unsafe fn set_protection(at: usize, len: usize, prot: libc::c_int) -> bool {
    // SAFETY: the caller's range.
    unsafe { libc::mprotect(at as *mut libc::c_void, len, prot) == 0 }
}

/// Applies each page's effective protection to `[start, end)` of `alloc`
/// at `base`, in runs of like pages.
fn apply(base: usize, alloc: &Allocation, start: usize, end: usize) -> bool {
    let mut at = start;
    let mut ok = true;
    while at < end {
        let i = (at - base) / PAGE;
        let prot = effective(&alloc.pages[i], alloc.write_watch);
        let mut run_end = at + PAGE;
        while run_end < end && effective(&alloc.pages[(run_end - base) / PAGE], alloc.write_watch) == prot {
            run_end += PAGE;
        }
        // SAFETY: inside an allocation of the table.
        ok &= unsafe { set_protection(at, run_end - at, prot) };
        at = run_end;
    }
    ok
}

// --- the table -------------------------------------------------------------

impl Space {
    /// The allocation holding `at`: its base and itself.
    fn holding(&self, at: usize) -> Option<(usize, &Allocation)> {
        let (&base, alloc) = self.allocations.range(..=at).next_back()?;
        (at < base + alloc.size).then_some((base, alloc))
    }

    fn holding_mut(&mut self, at: usize) -> Option<(usize, &mut Allocation)> {
        let (&base, alloc) = self.allocations.range_mut(..=at).next_back()?;
        (at < base + alloc.size).then_some((base, alloc))
    }

    /// Whether `[start, end)` meets no allocation.
    fn free(&self, start: usize, end: usize) -> bool {
        if let Some((&base, alloc)) = self.allocations.range(..end).next_back()
            && base + alloc.size > start
        {
            return false;
        }
        true
    }

    fn insert(&mut self, base: usize, size: usize, protect: u32, kind: Kind, write_watch: bool, state: State) {
        let page = Page { state, protect, dirty: false };
        self.allocations.insert(base, Allocation { size, protect, kind, write_watch, pages: vec![page; size / PAGE] });
    }
}

/// Reserves `size` bytes of address space: at `at` (rounded down to 64
/// KiB) if given, else where the kernel finds room, on a 64 KiB boundary.
fn reserve_range(space: &Space, at: Option<usize>, size: usize) -> Result<(usize, usize), VmError> {
    match at {
        Some(at) => {
            let start = at & !(GRANULARITY - 1);
            let end = at.checked_add(size).and_then(page_up).ok_or(VmError::InvalidParameter)?;
            if end > USER_LIMIT + 1 {
                return Err(VmError::InvalidParameter);
            }
            if !space.free(start, end) {
                return Err(VmError::Conflict);
            }
            // SAFETY: a hint; the kernel's answer is checked.
            let got = unsafe { map_none(start, end - start, false) }.ok_or(VmError::Conflict)?;
            Ok((got, end - start))
        }
        None => {
            let len = page_up(size).ok_or(VmError::InvalidParameter)?;
            let over = len.checked_add(GRANULARITY).ok_or(VmError::NoMemory)?;
            // SAFETY: anywhere; trimmed to a 64 KiB boundary below.
            let got = unsafe { map_none(0, over, false) }.ok_or(VmError::NoMemory)?;
            let start = got.next_multiple_of(GRANULARITY);
            // SAFETY: the parts of our own mapping before and after the range kept.
            unsafe {
                if start > got {
                    unmap(got, start - got);
                }
                if got + over > start + len {
                    unmap(start + len, got + over - start - len);
                }
            }
            Ok((start, len))
        }
    }
}

/// Reserves (and with `MEM_COMMIT`, commits) memory, as `VirtualAlloc`
/// does: `at` 0 for an address of the system's choice. Returns the base.
///
/// `flags`: `MEM_RESERVE`, `MEM_COMMIT`, `MEM_RESERVE_PLACEHOLDER`,
/// `MEM_REPLACE_PLACEHOLDER`, `MEM_WRITE_WATCH`, `MEM_RESET`,
/// `MEM_RESET_UNDO`; `MEM_TOP_DOWN` and `MEM_LARGE_PAGES` are accepted and
/// change nothing.
pub fn allocate(at: usize, size: usize, flags: u32, protect: u32) -> Result<usize, VmError> {
    if flags & MEM_RESET != 0 {
        return reset(at, size).map(|()| page_down(at));
    }
    if flags & MEM_RESET_UNDO != 0 {
        // The contents were kept (`reset` frees nothing it cannot give back).
        return Ok(page_down(at));
    }
    if flags & MEM_REPLACE_PLACEHOLDER != 0 && flags & MEM_RESERVE != 0 {
        return replace_placeholder(at, size, flags, protect);
    }
    if !valid_protection(protect) {
        return Err(VmError::InvalidProtection);
    }
    let placeholder = flags & MEM_RESERVE_PLACEHOLDER != 0;
    if placeholder && (flags & MEM_COMMIT != 0 || protect != PAGE_NOACCESS) {
        return Err(VmError::InvalidParameter);
    }
    let reserving = flags & MEM_RESERVE != 0 || (flags & MEM_COMMIT != 0 && at == 0);
    if !reserving {
        if flags & MEM_COMMIT == 0 {
            return Err(VmError::InvalidParameter);
        }
        return commit(at, size, protect).map(|()| page_down(at));
    }
    if size == 0 {
        return Err(VmError::InvalidParameter);
    }
    let mut space = space();
    let (base, len) = reserve_range(&space, (at != 0).then_some(at), size)?;
    let kind = if placeholder { Kind::Placeholder } else { Kind::Private };
    space.insert(base, len, protect, kind, flags & MEM_WRITE_WATCH != 0, State::Reserved);
    drop(space);
    if flags & MEM_COMMIT != 0 {
        commit(base, len, protect).inspect_err(|_| {
            let _ = release(base);
        })?;
    }
    Ok(base)
}

/// `allocate` inside `[lowest, highest]` at `align` (0: 64 KiB): Windows'
/// address requirements (`MemExtendedParameterAddressRequirements`). The
/// range is searched from its start, around what the table and the kernel
/// already hold.
pub fn allocate_in(
    lowest: usize,
    highest: usize,
    align: usize,
    size: usize,
    flags: u32,
    protect: u32,
) -> Result<usize, VmError> {
    let align = align.max(GRANULARITY);
    if !align.is_power_of_two() || size == 0 {
        return Err(VmError::InvalidParameter);
    }
    let len = page_up(size).ok_or(VmError::InvalidParameter)?;
    let mut at = lowest.max(GRANULARITY).next_multiple_of(align);
    // Each refusal moves on by a step: the size, or 1 MiB for small ones,
    // past whatever the kernel holds there.
    let step = len.next_multiple_of(align).max(1 << 20);
    while at.checked_add(len).is_some_and(|end| end - 1 <= highest.min(USER_LIMIT)) {
        let blocked = {
            let space = space();
            space.allocations.range(..at + len).next_back().and_then(|(&base, alloc)| {
                (base + alloc.size > at).then_some(base + alloc.size)
            })
        };
        if let Some(past) = blocked {
            at = past.next_multiple_of(align);
            continue;
        }
        match allocate(at, len, flags | MEM_RESERVE, protect) {
            Ok(base) => return Ok(base),
            Err(VmError::Conflict) => at += step,
            Err(e) => return Err(e),
        }
    }
    Err(VmError::NoMemory)
}

/// Commits `[at, at + size)` (whole pages) with `protect`: every page must
/// lie in one reserved allocation. Pages committed already keep their
/// contents and take the new protection.
pub fn commit(at: usize, size: usize, protect: u32) -> Result<(), VmError> {
    if !valid_protection(protect) {
        return Err(VmError::InvalidProtection);
    }
    let (start, end) = pages_of(at, size)?;
    let mut space = space();
    let (base, alloc) = space.holding_mut(start).ok_or(VmError::NotAllocated)?;
    if end > base + alloc.size {
        return Err(VmError::NotAllocated);
    }
    if alloc.kind == Kind::Placeholder {
        return Err(VmError::InvalidParameter);
    }
    for page in &mut alloc.pages[(start - base) / PAGE..(end - base) / PAGE] {
        if page.state != State::Committed {
            page.dirty = false; // as on Windows, a fresh page has not been written
        }
        page.state = State::Committed;
        page.protect = protect;
    }
    if !apply(base, alloc, start, end) {
        return Err(VmError::NoMemory);
    }
    Ok(())
}

/// Decommits `[at, at + size)`: the pages go back to reserved, their
/// memory to the system; committed again, they read as zeros.
pub fn decommit(at: usize, size: usize) -> Result<(), VmError> {
    let mut space = space();
    let (base, alloc) = space.holding_mut(at).ok_or(VmError::NotAllocated)?;
    let (start, end) = if size == 0 {
        if page_down(at) != base {
            return Err(VmError::InvalidParameter);
        }
        (base, base + alloc.size)
    } else {
        pages_of(at, size)?
    };
    if end > base + alloc.size {
        return Err(VmError::NotAllocated);
    }
    if alloc.kind != Kind::Private {
        return Err(VmError::InvalidParameter);
    }
    // SAFETY: inside our allocation: fresh PROT_NONE pages replace the old.
    if unsafe { map_none(start, end - start, true) }.is_none() {
        return Err(VmError::NoMemory);
    }
    for page in &mut alloc.pages[(start - base) / PAGE..(end - base) / PAGE] {
        *page = Page { state: State::Reserved, protect: alloc.protect, dirty: false };
    }
    Ok(())
}

/// `MEM_RESET`: the contents of committed pages may go; they stay committed.
fn reset(at: usize, size: usize) -> Result<(), VmError> {
    let (start, end) = pages_of(at, size)?;
    let space = space();
    let (base, alloc) = space.holding(start).ok_or(VmError::NotAllocated)?;
    if end > base + alloc.size {
        return Err(VmError::NotAllocated);
    }
    let i = (start - base) / PAGE;
    if alloc.pages[i..(end - base) / PAGE].iter().any(|p| p.state != State::Committed) {
        return Err(VmError::NotCommitted);
    }
    // Advice only: the pages keep what they hold until the system needs them.
    // SAFETY: committed pages of our allocation.
    unsafe { libc::madvise(start as *mut libc::c_void, end - start, libc::MADV_DONTNEED) };
    Ok(())
}

/// Releases the allocation at `base` whole (`VirtualFree`, `MEM_RELEASE`,
/// size 0).
pub fn release(base: usize) -> Result<(), VmError> {
    let mut space = space();
    let (start, alloc) = space.holding(base).ok_or(VmError::NotAllocated)?;
    if start != base {
        return Err(VmError::NotAtBase);
    }
    if alloc.kind == Kind::Mapped || alloc.kind == Kind::Image {
        return Err(VmError::InvalidParameter); // views go with UnmapViewOfFile
    }
    let size = alloc.size;
    space.allocations.remove(&base);
    // SAFETY: the allocation just removed from the table.
    unsafe { unmap(base, size) };
    Ok(())
}

/// `VirtualFree`: `MEM_DECOMMIT`, `MEM_RELEASE`, and with it
/// `MEM_PRESERVE_PLACEHOLDER` (split a placeholder, or turn private
/// reserved memory back into one) and `MEM_COALESCE_PLACEHOLDERS`.
pub fn free(at: usize, size: usize, flags: u32) -> Result<(), VmError> {
    match flags {
        MEM_DECOMMIT => decommit(at, size),
        MEM_RELEASE if size == 0 => release(at),
        MEM_RELEASE => {
            // A whole allocation given with its size is released too.
            let whole = space().holding(at).is_some_and(|(base, alloc)| base == at && alloc.size == size);
            if whole { release(at) } else { Err(VmError::InvalidParameter) }
        }
        f if f == MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER => split_placeholder(at, size),
        f if f == MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS => join_placeholders(at, size),
        _ => Err(VmError::InvalidParameter),
    }
}

/// Splits `[at, at + size)` out of the placeholder holding it, or turns
/// private reserved memory of exactly that range back into a placeholder.
fn split_placeholder(at: usize, size: usize) -> Result<(), VmError> {
    if !at.is_multiple_of(GRANULARITY) || size == 0 || !size.is_multiple_of(GRANULARITY) {
        return Err(VmError::InvalidParameter);
    }
    let mut space = space();
    let (base, alloc) = space.holding(at).ok_or(VmError::NotAllocated)?;
    let end = at + size;
    if end > base + alloc.size {
        return Err(VmError::InvalidParameter);
    }
    match alloc.kind {
        Kind::Placeholder if base == at && alloc.size == size => Err(VmError::InvalidParameter), // nothing to split
        Kind::Placeholder => {
            let whole = base + alloc.size;
            space.allocations.remove(&base);
            for (from, to) in [(base, at), (at, end), (end, whole)] {
                if to > from {
                    space.insert(from, to - from, PAGE_NOACCESS, Kind::Placeholder, false, State::Reserved);
                }
            }
            Ok(())
        }
        Kind::Private if base == at && alloc.size == size => {
            // SAFETY: our allocation, made reserved again whole.
            if unsafe { map_none(at, size, true) }.is_none() {
                return Err(VmError::NoMemory);
            }
            space.allocations.remove(&base);
            space.insert(at, size, PAGE_NOACCESS, Kind::Placeholder, false, State::Reserved);
            Ok(())
        }
        _ => Err(VmError::InvalidParameter),
    }
}

/// Joins the placeholders lying side by side over exactly `[at, at + size)`.
fn join_placeholders(at: usize, size: usize) -> Result<(), VmError> {
    let end = at.checked_add(size).ok_or(VmError::InvalidParameter)?;
    let mut space = space();
    let mut next = at;
    let mut parts = Vec::new();
    while next < end {
        let alloc = space.allocations.get(&next).ok_or(VmError::InvalidParameter)?;
        if alloc.kind != Kind::Placeholder {
            return Err(VmError::InvalidParameter);
        }
        parts.push(next);
        next += alloc.size;
    }
    if next != end || parts.len() < 2 {
        return Err(VmError::InvalidParameter);
    }
    for part in parts {
        space.allocations.remove(&part);
    }
    space.insert(at, size, PAGE_NOACCESS, Kind::Placeholder, false, State::Reserved);
    Ok(())
}

/// Private memory in place of the placeholder that is exactly `[at, at +
/// size)` (`VirtualAlloc2`, `MEM_RESERVE | MEM_REPLACE_PLACEHOLDER`).
fn replace_placeholder(at: usize, size: usize, flags: u32, protect: u32) -> Result<usize, VmError> {
    if !valid_protection(protect) {
        return Err(VmError::InvalidProtection);
    }
    {
        let mut space = space();
        let alloc = space.allocations.get(&at).ok_or(VmError::InvalidParameter)?;
        if alloc.kind != Kind::Placeholder || alloc.size != size {
            return Err(VmError::InvalidParameter);
        }
        space.allocations.remove(&at);
        space.insert(at, size, protect, Kind::Private, flags & MEM_WRITE_WATCH != 0, State::Reserved);
    }
    if flags & MEM_COMMIT != 0 {
        commit(at, size, protect)?;
    }
    Ok(at)
}

/// Changes the protection of `[at, at + size)` (whole pages, all
/// committed, in one allocation). Returns the first page's old protection.
pub fn protect(at: usize, size: usize, protect: u32) -> Result<u32, VmError> {
    if !valid_protection(protect) {
        return Err(VmError::InvalidProtection);
    }
    let (start, end) = pages_of(at, size)?;
    let mut space = space();
    let (base, alloc) = space.holding_mut(start).ok_or(VmError::NotAllocated)?;
    if end > base + alloc.size {
        return Err(VmError::NotAllocated);
    }
    let range = (start - base) / PAGE..(end - base) / PAGE;
    if alloc.pages[range.clone()].iter().any(|p| p.state != State::Committed) {
        return Err(VmError::NotCommitted);
    }
    let old = alloc.pages[range.start].protect;
    for page in &mut alloc.pages[range] {
        page.protect = protect;
    }
    if !apply(base, alloc, start, end) {
        return Err(VmError::NoMemory);
    }
    Ok(old)
}

/// What `VirtualQuery` reports for `at`: the run of like pages from it, or
/// the free range up to the next allocation. `None` past user space.
pub fn query(at: usize) -> Option<BasicInfo> {
    if at > USER_LIMIT {
        return None;
    }
    let at = page_down(at);
    let space = space();
    let Some((base, alloc)) = space.holding(at) else {
        let next = space.allocations.range(at..).next().map_or(USER_LIMIT + 1, |(&b, _)| b);
        return Some(BasicInfo {
            base: at,
            allocation_base: 0,
            allocation_protect: 0,
            size: next - at,
            state: MEM_FREE,
            protect: PAGE_NOACCESS,
            kind: 0,
        });
    };
    let first = (at - base) / PAGE;
    let page = alloc.pages[first];
    let same = |p: &Page| p.state == page.state && (p.state == State::Reserved || p.protect == page.protect);
    let run = alloc.pages[first..].iter().take_while(|p| same(p)).count();
    Some(BasicInfo {
        base: at,
        allocation_base: base,
        allocation_protect: alloc.protect,
        size: run * PAGE,
        state: if page.state == State::Committed { MEM_COMMIT } else { MEM_RESERVE },
        protect: if page.state == State::Committed { page.protect } else { 0 },
        kind: match alloc.kind {
            Kind::Private | Kind::Placeholder => MEM_PRIVATE,
            Kind::Mapped => MEM_MAPPED,
            Kind::Image => MEM_IMAGE,
        },
    })
}

/// The pages of `[at, at + size)` written since their last reset
/// (`GetWriteWatch`), in order; with `reset`, they are watched again
/// (`WRITE_WATCH_FLAG_RESET`). The allocation must be watched.
pub fn written(at: usize, size: usize, reset: bool) -> Result<Vec<usize>, VmError> {
    let (start, end) = pages_of(at, size)?;
    let mut space = space();
    let (base, alloc) = space.holding_mut(start).ok_or(VmError::NotAllocated)?;
    if !alloc.write_watch || end > base + alloc.size {
        return Err(VmError::InvalidParameter);
    }
    let mut out = Vec::new();
    for (k, page) in alloc.pages[(start - base) / PAGE..(end - base) / PAGE].iter_mut().enumerate() {
        if page.dirty {
            out.push(start + k * PAGE);
            if reset {
                page.dirty = false;
            }
        }
    }
    if reset && !out.is_empty() && !apply(base, alloc, start, end) {
        return Err(VmError::NoMemory);
    }
    Ok(out)
}

/// `ResetWriteWatch`: every page of the range watched again.
pub fn reset_written(at: usize, size: usize) -> Result<(), VmError> {
    written(at, size, true).map(drop)
}

/// What the fault path makes of an access fault at `at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// A watched page's first write, recorded: run the access again.
    Watched,
    /// A guard page's first access: the guard is gone; Windows raises
    /// `STATUS_GUARD_PAGE_VIOLATION` once.
    Guard,
    /// Not ours to explain: an access violation.
    Violation,
}

/// Called by the fault handler for an access fault at `at` (`write` when
/// the access wrote).
pub fn fault(at: usize, write: bool) -> Fault {
    let mut space = space();
    let Some((base, alloc)) = space.holding_mut(at) else {
        return Fault::Violation;
    };
    let page_at = page_down(at);
    let i = (page_at - base) / PAGE;
    let page = alloc.pages[i];
    if page.state != State::Committed {
        return Fault::Violation;
    }
    if page.protect & PAGE_GUARD != 0 {
        alloc.pages[i].protect &= !PAGE_GUARD;
        apply(base, alloc, page_at, page_at + PAGE);
        return Fault::Guard;
    }
    if write && alloc.write_watch && !page.dirty && writable(page.protect) {
        alloc.pages[i].dirty = true;
        apply(base, alloc, page_at, page_at + PAGE);
        return Fault::Watched;
    }
    Fault::Violation
}

// --- for sections and images -----------------------------------------------

/// Records a view or image mapped over `[base, base + size)` by the
/// section or image code, its pages committed with `protect`. `base` must
/// be free in the table, or exactly a placeholder (which the view replaced).
pub(crate) fn adopt(base: usize, size: usize, kind: Kind, protect: u32) -> Result<(), VmError> {
    let mut space = space();
    if let Some(alloc) = space.allocations.get(&base)
        && alloc.kind == Kind::Placeholder
        && alloc.size == size
    {
        space.allocations.remove(&base);
    } else if !space.free(base, base + size) {
        return Err(VmError::Conflict);
    }
    space.insert(base, size, protect, kind, false, State::Committed);
    Ok(())
}

/// Whether `[base, base + size)` is exactly a placeholder.
pub(crate) fn is_placeholder(base: usize, size: usize) -> bool {
    space().allocations.get(&base).is_some_and(|a| a.kind == Kind::Placeholder && a.size == size)
}

/// Whether `[base, base + size)` meets no allocation.
pub(crate) fn is_free(base: usize, size: usize) -> bool {
    space().free(base, base + size)
}

/// Takes the view or image at `base` out of the table: its range becomes a
/// placeholder (`keep_placeholder`, mapped `PROT_NONE` again) or is
/// unmapped. Returns its size.
pub(crate) fn drop_view(base: usize, keep_placeholder: bool) -> Result<usize, VmError> {
    let mut space = space();
    let alloc = space.allocations.get(&base).ok_or(VmError::NotAllocated)?;
    if alloc.kind != Kind::Mapped && alloc.kind != Kind::Image {
        return Err(VmError::InvalidParameter);
    }
    let size = alloc.size;
    space.allocations.remove(&base);
    if keep_placeholder {
        // SAFETY: the view's own range, reserved again in one call.
        if unsafe { map_none(base, size, true) }.is_none() {
            return Err(VmError::NoMemory);
        }
        space.insert(base, size, PAGE_NOACCESS, Kind::Placeholder, false, State::Reserved);
    } else {
        // SAFETY: the view's range, out of the table.
        unsafe { unmap(base, size) };
    }
    Ok(size)
}

/// Sets the protection of pages of an image or view (the image mapper's
/// section protections), with no check of the old one.
pub(crate) fn set_image_protection(at: usize, size: usize, protect: u32) -> Result<(), VmError> {
    self::protect(at, size, protect).map(drop)
}

#[cfg(test)]
pub(crate) mod tests;
