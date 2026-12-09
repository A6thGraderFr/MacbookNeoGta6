//! `xmem.dll`: console memory, served from host memory. The GPU side works
//! from CPU addresses (unified memory), so memory types and bandwidth
//! classes change nothing here; what constrains addresses (alignment,
//! 2 MiB pages, address-bit limits) is honoured.
#![allow(non_snake_case)]
// Title code calls these through its import table, passing pointers the real
// API would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::{Layout, alloc, dealloc};
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_COMMITMENT_LIMIT, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_WRITE, MEM_ADDRESS_REQUIREMENTS, MEM_COMMIT, MEM_DECOMMIT,
    MEM_EXTENDED_PARAMETER, MEM_FREE, MEM_MAPPED, MEM_PRESERVE_PLACEHOLDER, MEM_PRIVATE, MEM_RELEASE,
    MEM_REPLACE_PLACEHOLDER, MEM_RESERVE, MEM_RESERVE_PLACEHOLDER, MEMORY_BASIC_INFORMATION,
    MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, MapViewOfFileEx, MemExtendedParameterAddressRequirements,
    PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, SEC_COMMIT, SEC_RESERVE, UnmapViewOfFile,
    VirtualAlloc, VirtualAlloc2, VirtualFree, VirtualProtect, VirtualQuery, VirtualQueryEx,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetPerformanceInfo, K32GetProcessMemoryInfo, PERFORMANCE_INFORMATION,
    PROCESS_MEMORY_COUNTERS,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::core::BOOL;

use crate::{HleModule, hle_export};

const MIB: usize = 1 << 20;

/// Standard memory the title has handed to the system.
static TRANSFERRED: AtomicUsize = AtomicUsize::new(0);

// Console additions to the host's flags.
/// 2 MiB pages; the host reads this bit as large pages, which need a
/// privilege.
const PAGES_2M: u32 = 0x2000_0000;
/// With `PAGES_2M`: 64 KiB pages; the host reads it as AWE memory.
const PAGES_64K_BIT: u32 = 0x40_0000;
const PAGES_64K: u32 = PAGES_2M | PAGES_64K_BIT;
/// The host's protection constants and `PAGE_GUARD`. Above them the console
/// adds GPU access bits (0x800-0x40000). Write-combining and uncached are
/// dropped too: our GPU side reads this memory through the CPU.
const HOST_PROTECTION: u32 = 0x1ff;
/// XMem flags of memory both processors reach: all of ours.
const GRAPHICS: u64 = 3;
/// XMem flag bit of 32-bit graphics memory.
const ADDRESS_32BIT: u64 = 4;
/// The host's write watching (not in windows-sys' memory module).
const MEM_WRITE_WATCH: u32 = 0x20_0000;
/// With `MEM_RELEASE`: joins placeholders that lie side by side (not in
/// windows-sys' memory module).
const MEM_COALESCE_PLACEHOLDERS: u32 = 0x1;

/// Virtual address space reserved below 4 GiB before `D3D12CreateDevice` runs,
/// so AMD's `amdxc64.dll` cannot exhaust the low 4 GiB before the title's
/// `ADDRESS_32BIT` `XMemVirtualAlloc` (185 MiB descriptor heap) runs.
static LOW4G_CUSHION: Mutex<Option<usize>> = Mutex::new(None);

/// Reserves a 512 MiB virtual-only (`MEM_RESERVE`, zero commit) cushion below
/// 4 GiB before the host D3D12 device is created. Released automatically if a
/// 32-bit `XMemVirtualAlloc` needs the space.
pub fn reserve_low4g_cushion() {
    let mut slot = LOW4G_CUSHION.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_some() {
        return;
    }
    let requirements = MEM_ADDRESS_REQUIREMENTS {
        LowestStartingAddress: std::ptr::null_mut(),
        HighestEndingAddress: u32::MAX as usize as *mut c_void,
        Alignment: 0,
    };
    for mb in [512usize, 384, 256] {
        // Reserves virtual address space only (no commit).
        let at = host_alloc(std::ptr::null_mut(), mb * MIB, MEM_RESERVE, PAGE_NOACCESS, Some(&requirements));
        if !at.is_null() {
            *slot = Some(at as usize);
            tracing::info!(
                at = format_args!("{at:p}"),
                size_mb = mb,
                "xmem: reserved low-4GiB cushion for 32-bit title allocations"
            );
            return;
        }
    }
}

fn release_low4g_cushion() -> bool {
    let mut slot = LOW4G_CUSHION.lock().unwrap_or_else(|e| e.into_inner());
    let Some(at) = slot.take() else {
        return false;
    };
    // SAFETY: address returned by `VirtualAlloc2(..., MEM_RESERVE, ...)` above.
    unsafe { VirtualFree(at as *mut c_void, 0, MEM_RELEASE) };
    tracing::info!(
        at = format_args!("{at:#x}"),
        "xmem: released low-4GiB cushion for 32-bit title allocation"
    );
    true
}

/// The addresses XMem `flags` allow, first and last: the low 4 GiB for
/// 32-bit memory; else from 4 GiB (kept for 32-bit requests, which the
/// title's big pools would otherwise crowd out) up to 46 down to 40 bits
/// from the field at bit 12, or 40 bits without one: the console keeps
/// title memory there, and its ray-tracing structures must be (
/// the title's BVH builder refuses one above; the title asks for its GPU heap
/// with no field). Decision 0001.
fn address_range(flags: u64) -> (usize, usize) {
    let bits = match (flags & ADDRESS_32BIT, flags >> 12 & 7) {
        (0, 0) => 40,
        (0, field) => 47 - field,
        _ => return (0, u32::MAX as usize),
    };
    (1 << 32, (1 << bits) - 1)
}

/// The host's placeholder calls, or `None` where it has no placeholders
/// (Wine before 9.0, such as the free Game Porting Toolkit build's 7.7, or
/// `LARP_PLACEHOLDERS=0`): a reservation that takes physical pages is then
/// a plain one, released and reserved again around each view mapped into
/// it ([`carve`]).
fn calls() -> Option<&'static larp_gpu::platform::Placeholders> {
    larp_gpu::platform::placeholder_calls()
}

/// `VirtualAlloc2`; with `requirements`, at an address of the host's choice
/// (`base` null) inside them. Wine before 9.0 ignores the requirements and
/// places the memory anywhere: memory placed outside them is given back
/// and the range searched for room here instead ([`search`]).
fn host_alloc(
    base: *mut c_void,
    size: usize,
    kind: u32,
    protect: u32,
    requirements: Option<&MEM_ADDRESS_REQUIREMENTS>,
) -> *mut c_void {
    let Some(&requirements) = requirements else {
        // SAFETY: the caller's arguments.
        return unsafe { VirtualAlloc2(GetCurrentProcess(), base, size, kind, protect, std::ptr::null_mut(), 0) };
    };
    let mut asked = requirements;
    let mut parameter = MEM_EXTENDED_PARAMETER::default();
    parameter.Anonymous1._bitfield = MemExtendedParameterAddressRequirements as u64;
    parameter.Anonymous2.Pointer = (&raw mut asked).cast();
    // SAFETY: the caller's arguments; the parameter points at `asked`,
    // which outlives the call.
    let at = unsafe { VirtualAlloc2(GetCurrentProcess(), base, size, kind, protect, &mut parameter, 1) };
    let (lowest, highest) = (requirements.LowestStartingAddress as usize, requirements.HighestEndingAddress as usize);
    let align = requirements.Alignment.max(PAGE);
    let inside = |at: usize| {
        at >= lowest && at.is_multiple_of(align) && at.checked_add(size.saturating_sub(1)).is_some_and(|last| last <= highest)
    };
    if at.is_null() || inside(at as usize) {
        return at;
    }
    // SAFETY: the reservation just made, nothing in it yet.
    unsafe { VirtualFree(at, 0, MEM_RELEASE) };
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::warn!(
            at = format_args!("{at:p}"),
            lowest = format_args!("{lowest:#x}"),
            highest = format_args!("{highest:#x}"),
            "XMemVirtualAlloc: the host placed memory outside the addresses asked for (Wine before 9.0 ignores \
             them); room is searched for here"
        );
    });
    search(lowest, highest, size, align, kind, protect)
}

/// The first free stretch of `size` bytes at `align` inside `[lowest,
/// highest]`, allocated with `kind` and `protect`; null if none is.
fn search(lowest: usize, highest: usize, size: usize, align: usize, kind: u32, protect: u32) -> *mut c_void {
    let mut at = lowest.max(PAGE);
    while at < highest {
        // SAFETY: MEMORY_BASIC_INFORMATION is plain data.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: queries the process's own address space into `info`.
        if unsafe { VirtualQuery(at as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        let end = (info.BaseAddress as usize).saturating_add(info.RegionSize);
        if end <= at {
            break;
        }
        let start = at.next_multiple_of(align);
        if info.State == MEM_FREE && start.checked_add(size).is_some_and(|past| past <= end && past - 1 <= highest) {
            // SAFETY: free address space, taken at its address.
            let got = unsafe {
                VirtualAlloc2(GetCurrentProcess(), start as *const c_void, size, kind, protect, std::ptr::null_mut(), 0)
            };
            if got as usize == start {
                return got;
            }
            if !got.is_null() {
                // SAFETY: what was just allocated, elsewhere.
                unsafe { VirtualFree(got, 0, MEM_RELEASE) };
            }
        }
        at = end;
    }
    std::ptr::null_mut()
}

pub extern "system" fn XMemVirtualAlloc(
    base: *mut c_void,
    size: usize,
    kind: u32,
    flags: u64,
    protect: u32,
) -> *mut c_void {
    let (asked_kind, asked_protect) = (kind, protect);
    let (lowest, highest) = address_range(flags);
    let requirements = MEM_ADDRESS_REQUIREMENTS {
        LowestStartingAddress: lowest as *mut c_void,
        HighestEndingAddress: highest as *mut c_void,
        Alignment: if kind & (PAGES_2M | PAGES_64K_BIT) == PAGES_2M {
            2 * MIB
        } else {
            0
        },
    };
    let mut protect = match protect & HOST_PROTECTION {
        0 => PAGE_NOACCESS,
        p => p,
    };
    // A reservation of 64 KiB pages takes physical pages later
    // (`XMemMapPhysicalPages`); on the host only a placeholder can.
    // shortcut: committing part of such a reservation later would fail
    // (the title's 23 calls never do); replace that part of the
    // placeholder then.
    let placeholder = kind & PAGES_64K == PAGES_64K && kind & MEM_COMMIT == 0;
    if placeholder {
        if kind & MEM_REPLACE_PLACEHOLDER != 0 {
            // Part of a placeholder the title split: it stays one.
            larp_gpu::regions::reserved(base as usize, size, asked_kind, flags, asked_protect, true);
            return base;
        }
        protect = PAGE_NOACCESS;
    }
    let mut kind = kind & !(PAGES_2M | PAGES_64K_BIT);
    // The write-combined heap is committed as the title allocates from it
    // (`larp_gpu::wcdemand`), where its allocator's entries are hooked.
    let on_demand = base.is_null() && larp_gpu::wcdemand::on_demand(asked_kind, flags, asked_protect);
    if on_demand {
        kind &= !MEM_COMMIT;
    }
    // Without the host's placeholders the reservation is a plain one
    // ([`calls`]).
    let placeholders = calls().is_some();
    if !placeholders {
        kind &= !MEM_RESERVE_PLACEHOLDER;
    }
    if placeholder {
        kind |= MEM_RESERVE;
        if placeholders {
            kind |= MEM_RESERVE_PLACEHOLDER;
        }
    }
    // Address requirements apply to reservations at an address of our choice.
    let constrained = base.is_null();
    if constrained {
        kind |= MEM_RESERVE;
        // The GPU side copies only the pages the title wrote since its last
        // copy (`larp_gpu`, decision 0007); placeholders cannot be
        // watched (their physical-page views are copied whole).
        if !placeholder && kind & MEM_RESERVE_PLACEHOLDER == 0 {
            kind |= MEM_WRITE_WATCH;
        }
    }
    // The title's own arguments, cleaned of console bits.
    let mut at = host_alloc(base, size, kind, protect, constrained.then_some(&requirements));
    if at.is_null() && constrained && flags & ADDRESS_32BIT != 0 && release_low4g_cushion() {
        // Same arguments, retrying into the freshly freed low-4GiB cushion.
        at = host_alloc(base, size, kind, protect, Some(&requirements));
    }
    if at.is_null() {
        let error = std::io::Error::last_os_error();
        tracing::warn!(
            base = format_args!("{base:p}"),
            size,
            size_mb = size / MIB,
            asked_kind = format_args!("{asked_kind:#x}"),
            kind = format_args!("{kind:#x}"),
            flags = format_args!("{flags:#x}"),
            lowest = format_args!("{lowest:#x}"),
            highest = format_args!("{highest:#x}"),
            %error,
            "XMemVirtualAlloc: failed"
        );
        if base.is_null() && flags & ADDRESS_32BIT != 0 {
            log_low4g_map();
        }
    } else if base.is_null() {
        tracing::debug!(
            size,
            kind = format_args!("{kind:#x}"),
            flags = format_args!("{flags:#x}"),
            at = format_args!("{at:p}"),
            "XMemVirtualAlloc: placed by the host"
        );
    }
    if !at.is_null() {
        larp_gpu::regions::reserved(at as usize, size, asked_kind, flags, asked_protect, !base.is_null());
    }
    if on_demand && !at.is_null() {
        larp_gpu::wcdemand::reserved(at as usize, size, protect);
    }
    // What physical pages are mapped into, for their places
    // (`Physical::wanted`).
    if (placeholder || kind & MEM_RESERVE_PLACEHOLDER != 0) && !at.is_null() {
        let mut physical = physical();
        physical.reservations.insert(at as usize, size);
        if !placeholders {
            physical.pieces.insert(at as usize, size);
        }
    }
    at
}

/// Logs the largest free gap and large occupied regions (>= 32 MiB) below 4 GiB
/// when a 32-bit `XMemVirtualAlloc` fails.
fn log_low4g_map() {
    let mut addr: usize = 0;
    let limit: usize = 1usize << 32;
    let mut max_free: usize = 0;
    let mut total_free: usize = 0;
    let mut busy = Vec::new();
    while addr < limit {
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: querying our own process.
        let got = unsafe {
            VirtualQueryEx(
                GetCurrentProcess(),
                addr as *const c_void,
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if got == 0 || info.RegionSize == 0 {
            break;
        }
        let end = addr.saturating_add(info.RegionSize).min(limit);
        let span = end.saturating_sub(addr);
        if info.State == MEM_FREE {
            max_free = max_free.max(span);
            total_free += span;
        } else if span >= 32 * MIB {
            busy.push(format!(
                "{addr:#x}..{end:#x} ({} MiB, state={:#x}, type={:#x})",
                span / MIB,
                info.State,
                info.Type
            ));
        }
        addr = end;
    }
    tracing::warn!(
        max_free_mb = max_free / MIB,
        total_free_mb = total_free / MIB,
        large_regions = ?busy,
        "XMemVirtualAlloc: low 4 GiB address space map"
    );
}

/// `MEMORY_BASIC_INFORMATION` (the console's first 0x30 bytes are the
/// same), then the XMem flags and tag.
#[repr(C)]
pub struct BasicInformation {
    host: MEMORY_BASIC_INFORMATION,
    flags: u64,
    tag_code: u32,
    tag: [u8; 4],
}

// shortcut: every committed page reports graphics memory and no tag, since
// all of it is GPU-reachable here (the title's BVH builder, the
// only caller, wants graphics memory); remember the flags of
// `XMemVirtualAlloc` regions if a title tells CPU-only memory apart.
pub extern "system" fn XMemVirtualQuery(
    process: HANDLE,
    address: *const c_void,
    out: *mut BasicInformation,
) -> BOOL {
    let size = size_of::<MEMORY_BASIC_INFORMATION>();
    // SAFETY: the title passes room for the whole structure; the host
    // fails on a null one.
    unsafe {
        if VirtualQueryEx(process, address, out.cast(), size) == 0 {
            return 0;
        }
        let info = &mut *out;
        info.flags = if info.host.State == MEM_COMMIT {
            GRAPHICS
        } else {
            0
        };
        // A physical page kept in private memory (`private_pages`) reads
        // as the mapped page it stands for.
        if info.host.Type == MEM_PRIVATE && info.host.State == MEM_COMMIT && larp_gpu::private_page(address as usize) {
            info.host.Type = MEM_MAPPED;
        }
        info.tag_code = 0;
        info.tag = [0; 4];
    }
    1
}

// `XMemAlloc` attributes: alignment as log2 (5 bits at 24, 4 bytes and up
// from 2), then the memory type, then bit 33: a 32-bit address.
const ALIGNMENT_SHIFT: u64 = 24;
const ALLOC_32BIT: u64 = 1 << 33;
/// Our block header: the block's size and alignment, just below the
/// pointer handed out.
const HEADER: usize = 2 * size_of::<usize>();

fn layout(size: usize, attributes: u64) -> Option<Layout> {
    // An alignment of at least 16 leaves room for the header.
    let align = 1usize << (attributes >> ALIGNMENT_SHIFT & 0x1f).max(4);
    Layout::from_size_align(size.checked_add(align)?, align).ok()
}

type AllocRoutine = extern "system" fn(usize, u64) -> *mut c_void;
type FreeRoutine = extern "system" fn(*mut c_void, u64);

/// The allocation and free routines the title's exe exports as
/// `__XMemAllocationHooks__` (the title does): `XMemAlloc` and
/// `XMemFree` call them, for the title's own calls and its middleware's;
/// the `…Default` exports do not.
fn hooks() -> [usize; 2] {
    static AT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let at = match AT.get() {
        Some(&at) => at,
        // Looked up once the title is mapped, which is before it runs.
        None => match crate::runtime::main_image() {
            Some(base) => *AT.get_or_init(|| {
                use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
                // SAFETY: a mapped image and a NUL-terminated name.
                let at = unsafe {
                    GetProcAddress(base as _, c"__XMemAllocationHooks__".as_ptr().cast())
                }
                .map_or(0, |f| f as usize);
                tracing::debug!(found = at != 0, "xmem allocation hooks: looked up");
                at
            }),
            None => 0,
        },
    };
    if at == 0 {
        return [0; 2];
    }
    // SAFETY: the export is two routine pointers.
    unsafe { (at as *const [usize; 2]).read() }
}

/// The title's general allocator, for middleware too: its hook if it has
/// one, else [`XMemAllocDefault`].
pub extern "system" fn XMemAlloc(size: usize, attributes: u64) -> *mut c_void {
    match hooks()[0] {
        0 => XMemAllocDefault(size, attributes),
        hook => {
            // SAFETY: the title's own routine of this type.
            let alloc: AllocRoutine = unsafe { std::mem::transmute(hook) };
            alloc(size, attributes)
        }
    }
}

/// See [`XMemAlloc`].
pub extern "system" fn XMemFree(address: *mut c_void, attributes: u64) {
    match hooks()[1] {
        0 => XMemFreeDefault(address, attributes),
        hook => {
            // SAFETY: the title's own routine of this type.
            let free: FreeRoutine = unsafe { std::mem::transmute(hook) };
            free(address, attributes)
        }
    }
}

/// The system allocator behind [`XMemAlloc`].
pub extern "system" fn XMemAllocDefault(size: usize, attributes: u64) -> *mut c_void {
    if attributes & ALLOC_32BIT != 0 {
        return XMemVirtualAlloc(
            std::ptr::null_mut(),
            size,
            MEM_RESERVE | MEM_COMMIT,
            GRAPHICS | ADDRESS_32BIT,
            PAGE_READWRITE,
        );
    }
    let Some(layout) = layout(size, attributes) else {
        return std::ptr::null_mut();
    };
    // shortcut: the host heap's addresses lie above 2^40, unlike the
    // console's; nothing seen builds ray-tracing structures in this memory
    // (the title uses its GPU heap). Sub-allocate from a
    // reservation below 2^40 if one does.
    // SAFETY: the layout has a non-zero size.
    let block = unsafe { alloc(layout) };
    if block.is_null() {
        return block.cast();
    }
    // SAFETY: the block holds the alignment (at least the header) and then
    // `size` bytes.
    unsafe {
        let user = block.add(layout.align());
        user.sub(HEADER)
            .cast::<[usize; 2]>()
            .write([layout.size(), layout.align()]);
        user.cast()
    }
}

/// Frees what [`XMemAllocDefault`] returned, given the same attributes.
pub extern "system" fn XMemFreeDefault(address: *mut c_void, attributes: u64) {
    if address.is_null() {
        return;
    }
    // SAFETY: the address came from `XMemAlloc` with these attributes: a
    // whole reservation, or a header-prefixed block.
    unsafe {
        if attributes & ALLOC_32BIT != 0 {
            VirtualFree(address, 0, MEM_RELEASE);
            return;
        }
        let user = address.cast::<u8>();
        let [size, align] = user.sub(HEADER).cast::<[usize; 2]>().read();
        dealloc(
            user.sub(align),
            Layout::from_size_align_unchecked(size, align),
        );
    }
}

/// A retail console has no tools memory.
pub extern "system" fn XMemIsToolsMemAvailable() -> BOOL {
    0
}

// Physical pages: on the console, 64 KiB frames a title maps into its own
// reservations, at more than one address if it likes. Here each allocation
// is a pagefile-backed section, its pages are 64 KiB slices of it, and a
// mapping is a view of consecutive slices in place of a host placeholder.
//
// On a Mac (`private_pages`) a page lives in private memory instead, while
// one address at most shows it ([`Held`]). Wine on macOS backs a section
// with an unlinked file in the wine server's folder, on the disk: its pages
// are the file's, which the system writes out to the disk under memory
// pressure and never compresses, and every view mapped or taken away is a
// round trip to the wine server, which walks its list of all views (0.3 to
// 0.4 ms each with the world loaded). The title keeps 6.2 GB of pages
// there and changes 650 to 1,100 mappings a frame while the world streams
// in. Private memory is compressed by the system like any other, and is
// committed and given back inside the process. A page's bytes move with
// copies: kept in its section's twin while no address shows it ([`park`]),
// copied in where it is shown next. A page shown at two addresses at once
// (Bink's video planes) moves to its place in its section for good
// ([`share`]): only a section can be shown twice.

const PAGE: usize = 64 << 10;

/// Whether physical pages live in private memory while one address at
/// most shows them (see above): under Wine with the Mac defaults, or as
/// `LARP_PRIVATE_PAGES` says (`0` off, `1` on); never where the host has
/// no placeholders ([`calls`]: Wine before 9.0), which private memory takes
/// the place of. Decided at the title's first allocation of pages and kept
/// for the run.
fn private_pages() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let asked = match std::env::var("LARP_PRIVATE_PAGES").as_deref().map(str::trim) {
            Ok("0") => false,
            Ok("1") => true,
            _ => crate::platform::on_wine() && crate::platform::mac_defaults(),
        };
        let on = asked && calls().is_some();
        tracing::info!(
            on,
            placeholders = calls().is_some(),
            "physical pages: kept in private memory, which the system can compress, while one address shows them \
             (LARP_PRIVATE_PAGES; needs the host's placeholders)"
        );
        on
    })
}

/// Where a physical page's bytes are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// In its section, at its place: views show it. Every page on the
    /// section path and the alias pool's, and for good a page that was
    /// to be shown at two addresses at once (or for which private memory
    /// could not be had).
    Section,
    /// Nowhere: zero bytes. A page never shown, or taken away with nothing
    /// written in it.
    Blank,
    /// Private memory at this address shows it, and no other address does.
    At(usize),
    /// Taken away: its bytes are in its section's twin, at its place
    /// ([`Section::twin`]), until it is shown again or freed.
    Parked,
}

/// A section, and which of its pages are committed (a bit each, in order;
/// `commit`; all of them from the start in a section committed whole): once
/// committed through any view, a page is committed for all.
/// Then its bytes, which of its places hold a page, and whether it is the
/// alias pool's ([`alias_pool_pages`]): a view of such a section is not
/// committed when it is mapped. Last its twin, once made ([`Section::twin`]).
struct Section(HANDLE, Box<[std::sync::atomic::AtomicU64]>, usize, Mutex<Places>, bool, std::sync::OnceLock<usize>);

/// The count of pages the title asks for its alias pool, 0 when not known
/// ([`alias_pool_pages`]).
static ALIAS_POOL_PAGES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Pages of the alias pool committed for an access of title memory there.
static ALIAS_POOL_TOUCHED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The title's alias pool is the allocation of `count` physical pages (the
/// count the build's hooks gave the title in place of the console's). The
/// pool's targets and buffers live on the card only and neither the title
/// nor the layer reads or writes their bytes in title memory
/// (`larp_gpu::regions`), so its pages are a reserved section whose
/// views stay uncommitted: addresses for the title to place resources at,
/// and no memory. An access there all the same commits its page, with a
/// warning that counts them. Call before the title runs.
pub fn alias_pool_pages(count: usize) {
    ALIAS_POOL_PAGES.store(count, std::sync::atomic::Ordering::Relaxed);
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn touched(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched.
        let r = unsafe { &*(*info).ExceptionRecord };
        if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS || r.NumberParameters < 2 || r.ExceptionInformation[0] > 1 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let at = r.ExceptionInformation[1];
        // Whether the page is the pool's is read from the host's own record
        // of it, with no lock: the mapping table is held across a whole
        // change of mapping, a wait for readers included, and a fault passed
        // on while it is held is one no later handler serves: the process
        // dies. A reserved page of a mapped view, outside a change of
        // mapping, is a page of the pool:
        // - only this module of the layer makes sections
        //   (`XMemAllocatePhysicalPages`), so a mapped view of ours is a
        //   view of physical pages (a reserved page of a mapped view made
        //   by another library in the process is committed as well, and
        //   warned of below as the pool's: the address it names tells);
        // - a section committed whole has no reserved page;
        // - a section made reserved because it could not be committed whole
        //   has every page of a view committed (`commit`) before the change
        //   that maps it ends, or the view is taken away again;
        // - during a change, a fault inside it is waited out by
        //   `larp_gpu::title_memory_remapping`'s handler, which is registered
        //   after this one (at the first change; this one before the title
        //   runs) and so is called first.
        // The state test also keeps a committed page, whatever protection
        // another part of the layer set on it, from being committed again
        // read-write: its fault is not this handler's.
        use windows_sys::Win32::System::Memory::{MEM_MAPPED, VirtualQuery};
        let page = at & !0xFFF;
        // SAFETY: MEMORY_BASIC_INFORMATION is plain data.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: queries the process's own address space into `info`.
        let known = unsafe { VirtualQuery(page as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0;
        if !known || info.Type != MEM_MAPPED || info.State != MEM_RESERVE {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // SAFETY: a reserved page of a view of the pool's reserved section.
        // The pool's pages are never marked in `Section`'s committed bits
        // (`commit` returns at once for the pool), so none is left unset here
        // for a later `commit` to trust.
        if unsafe { VirtualAlloc(page as *const c_void, 0x1000, MEM_COMMIT, PAGE_READWRITE) }.is_null() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let n = ALIAS_POOL_TOUCHED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            tracing::warn!(
                n,
                at = format_args!("{at:#x}"),
                code = format_args!("{:#x}", r.ExceptionAddress as usize),
                write = r.ExceptionInformation[0] == 1,
                "alias pool: the title accessed its memory, the page committed"
            );
        }
        EXCEPTION_CONTINUE_EXECUTION
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: a handler that reads the record it is given and commits
    // memory of a view of ours.
    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(touched));
    });
}


/// Which places of a section (64 KiB each, in order) hold a page, a bit
/// each, and where the search for a free one starts.
#[derive(Default)]
struct Places {
    taken: Vec<u64>,
    next: usize,
}

impl Section {
    /// Takes a place for a page: `wanted` if it is in the section and
    /// free, else the first free one. There is one for every page of the
    /// allocation, and none is given back.
    fn take(&self, wanted: Option<usize>) -> usize {
        let n = self.2 / PAGE;
        let mut places = self.3.lock().unwrap_or_else(|e| e.into_inner());
        if places.taken.is_empty() {
            places.taken = vec![0; n.div_ceil(64)];
        }
        let free = |places: &Places, i: usize| places.taken[i / 64] >> (i % 64) & 1 == 0;
        let at = match wanted.filter(|&i| i < n && free(&places, i)) {
            Some(i) => i,
            None => {
                while places.next < n && !free(&places, places.next) {
                    places.next += 1;
                }
                places.next.min(n.saturating_sub(1))
            }
        };
        places.taken[at / 64] |= 1 << (at % 64);
        at
    }
}

// SAFETY: a section handle may be used from any thread.
unsafe impl Send for Section {}
// SAFETY: as above.
unsafe impl Sync for Section {}

impl Drop for Section {
    fn drop(&mut self) {
        // SAFETY: our handle; views keep the section alive on their own.
        unsafe { CloseHandle(self.0) };
        if let Some(&twin) = self.5.get()
            && twin != 0
        {
            // SAFETY: our reservation; no page is parked in it any longer
            // (a parked page holds its section).
            unsafe { VirtualFree(twin as *mut c_void, 0, MEM_RELEASE) };
        }
    }
}

impl Section {
    /// Where the bytes of pages taken away from private memory are kept
    /// ([`park`]): a private reservation the size of the section, made at
    /// the first parking, a page at each place, committed while that
    /// place's page is parked. 0 if it could not be reserved.
    fn twin(&self) -> usize {
        *self.5.get_or_init(|| {
            // SAFETY: address space only.
            let at = unsafe { VirtualAlloc(std::ptr::null(), self.2, MEM_RESERVE, PAGE_NOACCESS) } as usize;
            if at == 0 {
                tracing::warn!(
                    bytes = self.2,
                    error = %std::io::Error::last_os_error(),
                    "physical pages: no room to keep pages taken away; they move to their section"
                );
            }
            at
        })
    }
}

/// Where a page lives, or what a view starts with: a section and a page
/// index in it.
#[derive(Clone)]
struct Slice {
    section: Arc<Section>,
    index: usize,
}

/// A page the title holds: its section, its place in it once it has one
/// ([`Physical::slice`]), and where its bytes are.
struct Page {
    section: Arc<Section>,
    place: Option<usize>,
    held: Held,
}

#[derive(Default)]
struct Physical {
    next_page: usize,
    pages: HashMap<usize, Page>,
    /// The title's reservations that take physical pages, by base: their
    /// length ([`Physical::wanted`]).
    reservations: BTreeMap<usize, usize>,
    /// Mapped views by address: their length and what they show.
    views: BTreeMap<usize, (usize, Slice)>,
    /// Pages shown from private memory ([`Held::At`]), by address: the
    /// page's number and its slice, which is what the GPU side knows its
    /// bytes by (and where they go if it is ever shown twice).
    private: BTreeMap<usize, (usize, Slice)>,
    /// The placeholders known to cover exactly a range (`map` needs no
    /// split there).
    placeholders: Placeholders,
    /// Without the host's placeholders ([`calls`]): the plain reservations
    /// of ours the title's physical-page reservations are made of, by
    /// start: their length. Views lie between them ([`carve`]).
    pieces: BTreeMap<usize, usize>,
}

/// Placeholders known to cover exactly `[start, start + len)`, by start:
/// what our own calls left behind. A view taken away with its placeholder
/// kept leaves one of exactly its range, and a split one of exactly the
/// range split out (and, if the placeholder split was known, one of exactly
/// each part left over on either side). The system never joins
/// placeholders on its own, and we never ask it to. A mapping, or anything
/// that makes a belief doubtful, forgets every placeholder it touches.
/// Belief is never trusted: a view mapped where a placeholder is believed
/// to be, and failing, is mapped again after the split the belief spared.
#[derive(Default)]
struct Placeholders(BTreeMap<usize, usize>);

impl Placeholders {
    /// Whether `[base, base + len)` is known to be exactly one placeholder.
    fn exact(&self, base: usize, len: usize) -> bool {
        self.0.get(&base) == Some(&len)
    }

    /// Forgets the placeholders known to meet `[base, base + len)`.
    fn forget(&mut self, base: usize, len: usize) {
        let end = base + len;
        if let Some((&at, &size)) = self.0.range(..base).next_back()
            && at + size > base
        {
            self.0.remove(&at);
        }
        let inside: Vec<usize> = self.0.range(base..end).map(|(&at, _)| at).collect();
        for at in inside {
            self.0.remove(&at);
        }
    }

    /// `[base, base + len)` is now exactly one placeholder: a view of it
    /// taken away with its placeholder kept.
    fn one(&mut self, base: usize, len: usize) {
        self.forget(base, len);
        self.0.insert(base, len);
    }

    /// `[base, base + len)` was split out of the placeholder holding it.
    fn split(&mut self, base: usize, len: usize) {
        let end = base + len;
        let holder = self
            .0
            .range(..=base)
            .next_back()
            .map(|(&at, &size)| (at, at + size))
            .filter(|&(_, past)| past >= end);
        self.one(base, len);
        if let Some((at, past)) = holder {
            if at < base {
                self.0.insert(at, base - at);
            }
            if past > end {
                self.0.insert(end, past - end);
            }
        }
    }
}

impl Physical {
    /// Where `page` lives. A page gets its place in its section the first
    /// time it is asked for: `wanted` if that place is free, else the
    /// first free one. The title chooses which of an allocation's pages go
    /// where, and maps one allocation over a whole reservation in an order
    /// of its own (its graphics heap: the fourth region first); with the
    /// place taken from the address ([`Physical::wanted`]) the section
    /// follows the addresses, and memory that is consecutive for the
    /// title is consecutive in the section.
    fn slice(&mut self, page: usize, wanted: Option<usize>) -> Option<Slice> {
        let p = self.pages.get_mut(&page)?;
        let index = match p.place {
            Some(index) => index,
            None => {
                let index = p.section.take(wanted);
                p.place = Some(index);
                index
            }
        };
        Some(Slice { section: p.section.clone(), index })
    }

    /// Where `page` lives, if it has a place yet.
    fn placed(&self, page: usize) -> Option<Slice> {
        let p = self.pages.get(&page)?;
        Some(Slice { section: p.section.clone(), index: p.place? })
    }

    /// The place that keeps a page mapped at `address` in the order of
    /// the addresses: its distance in pages from the start of the
    /// reservation it is mapped into.
    fn wanted(&self, address: usize) -> Option<usize> {
        let (&base, &len) = self.reservations.range(..=address).next_back()?;
        (address < base + len).then(|| (address - base) / PAGE)
    }
}

static PHYSICAL: LazyLock<Mutex<Physical>> = LazyLock::new(|| {
    Mutex::new(Physical {
        // Page numbers are opaque to titles; 0 stays unused.
        next_page: 0x10_0000,
        ..Default::default()
    })
});

fn physical() -> MutexGuard<'static, Physical> {
    PHYSICAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// `count` is in and out (pages wanted, pages given); all or nothing here.
pub extern "system" fn XMemAllocatePhysicalPages(
    flags: u64,
    count: *mut usize,
    pages: *mut usize,
) -> BOOL {
    if count.is_null() || pages.is_null() {
        return 0;
    }
    // SAFETY: checked non-null.
    let n = unsafe { *count };
    let Some(size) = n.checked_mul(PAGE).filter(|&s| s > 0) else {
        return 0;
    };
    // A pagefile-backed section of `size` bytes, committed whole. Under
    // Wine it is a sparse file, free until touched; on Windows it is
    // charged to the commit limit at once, and the title asks for 6.1 GiB
    // at a time, which a busy host may not have (errors 1450, 1455): then a
    // reserved section, its pages committed when first mapped or written
    // (`commit`).
    let make = |kind| {
        // SAFETY: plain section creation.
        unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE | kind,
                (size as u64 >> 32) as u32,
                size as u32,
                std::ptr::null(),
            )
        }
    };
    let pool = n == ALIAS_POOL_PAGES.load(std::sync::atomic::Ordering::Relaxed);
    let mut handle = if pool { make(SEC_RESERVE) } else { make(SEC_COMMIT) };
    let whole = !pool && !handle.is_null();
    if !whole && !pool {
        let error = std::io::Error::last_os_error();
        tracing::warn!(
            n,
            %error,
            "physical pages: a section could not be committed whole, made reserved with its pages committed as they are mapped"
        );
        handle = make(SEC_RESERVE);
    }
    if handle.is_null() {
        let error = std::io::Error::last_os_error();
        tracing::warn!(n, %error, "XMemAllocatePhysicalPages: failed");
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
        return 0;
    }
    tracing::debug!(
        n,
        flags = format_args!("{flags:#x}"),
        "XMemAllocatePhysicalPages: allocated"
    );
    // Every page of a section committed whole is committed.
    let committed = (0..n.div_ceil(64)).map(|_| std::sync::atomic::AtomicU64::new(if whole { u64::MAX } else { 0 })).collect();
    let section = Arc::new(Section(handle, committed, size, Mutex::default(), pool, std::sync::OnceLock::new()));
    // The alias pool's pages are views that stay uncommitted: never private.
    let held = if pool || !private_pages() { Held::Section } else { Held::Blank };
    let mut physical = physical();
    let first = physical.next_page;
    physical.next_page += n * FRAMES;
    for index in 0..n {
        let number = first + index * FRAMES;
        physical.pages.insert(number, Page { section: section.clone(), place: None, held });
        // SAFETY: the title passes room for `n` page numbers.
        unsafe { pages.add(index).write(number) };
    }
    1
}

/// Page numbers count 4 KiB frames, so a 64 KiB page's is a multiple of
/// 16: the title keeps them as 21-bit `number >> 4` and rebuilds
/// them with `<< 4` (128 GiB of pages at most).
const FRAMES: usize = PAGE >> 12;

/// Pages still mapped stay readable through their views until unmapped
/// (a page shown from private memory too: its bytes go with the memory).
/// A parked page's bytes go at once.
pub extern "system" fn XMemFreePhysicalPages(n: usize, pages: *const usize) -> BOOL {
    if pages.is_null() {
        return 0;
    }
    let mut physical = physical();
    for i in 0..n {
        // SAFETY: the title passes `n` page numbers.
        let Some(page) = physical.pages.remove(&unsafe { *pages.add(i) }) else {
            continue;
        };
        if let (Held::Parked, Some(place)) = (page.held, page.place) {
            discard(&page.section, place);
        }
    }
    1
}

/// Maps `n` pages at `address`, in place of what is mapped there; null
/// `pages` unmaps. Returns `address`, or null if a page or the host fails.
pub extern "system" fn XMemMapPhysicalPages(
    address: *mut c_void,
    n: usize,
    pages: *const usize,
) -> *mut c_void {
    let base = address as usize;
    #[cfg(feature = "diagnostics")]
    count_change(n, !pages.is_null());
    let mut physical = physical();
    // Pages already shown where the title maps them are left as they are.
    // Each change of mapping takes whole views away and maps them again,
    // and under Wine each of those holds the lock over the process's memory
    // map across wineserver requests, which every write-watch asking and
    // protection change of ours waits for. Pages that stay where they are
    // show the same bytes: nothing is told to the GPU side either.
    if !pages.is_null() && n > 0 {
        // SAFETY: the title passes `n` page numbers.
        let wanted = unsafe { std::slice::from_raw_parts(pages, n) };
        if shown_already(&physical, base, wanted) {
            larp_gpu::mapping_note(3, n as u64);
            return address;
        }
    }
    // Until the pages are mapped again: `unmap` takes whole views away and
    // maps what stays of them again, and a mapped view is a reservation
    // until it is committed. A read of title memory in place must not fall
    // into that gap (`larp_gpu::title_memory_remapping`); reads of other
    // bytes go on.
    //
    // The table is held across that wait, so a change that waits for a
    // reader in place stops every other mapping call (and `mapped_pages`
    // gives nothing) until the read ends. What that costs is the log's
    // "ms of them waiting for reads in place" on the line of changes of
    // title memory's mapping. No exception handler needs the table
    // (`alias_pool_pages`), so a fault never waits on it. When
    // that figure is no longer zero, the steps that lift it: under the table,
    // compute the range and whether it is shown already; let the table go;
    // wait for the readers holding nothing; take the table again and compute
    // the range again; go on if it lies inside the range waited for, else
    // wait again over the union of the two. The lock order is then the
    // spans' wait before the table, never the table and then the wait.
    let (from, to) = reach(&physical, base, n * PAGE);
    let (from, to) = if pages.is_null() { (from, to) } else { joins(&physical, from, to) };
    let _changing = larp_gpu::title_memory_remapping(from, to - from);
    unmap(&mut physical, base, n * PAGE);
    if pages.is_null() {
        return address;
    }
    // SAFETY: the title passes `n` page numbers.
    let pages = unsafe { std::slice::from_raw_parts(pages, n) };
    // Pages mapped for the first time take their places by their
    // addresses (`Physical::slice`).
    let wanted = physical.wanted(base);
    for (k, page) in pages.iter().enumerate() {
        physical.slice(*page, wanted.map(|w| w + k));
    }
    let mut i = 0;
    while i < n {
        if physical.placed(pages[i]).is_none() {
            tracing::warn!(page = pages[i], "XMemMapPhysicalPages: unknown page");
            return std::ptr::null_mut();
        }
        // Pages that live in private memory while one address shows them
        // (`private_pages`): a run of them at consecutive addresses, in
        // memory committed in one go.
        let run = private_run(&physical, &pages[i..]);
        if run > 0 {
            if show_private(&mut physical, base + i * PAGE, &pages[i..i + run]) {
                i += run;
                continue;
            }
            // No private memory for them: they move to their section, and
            // views show them (below).
            for &page in &pages[i..i + run] {
                if !to_section(&mut physical, page, None) {
                    return std::ptr::null_mut();
                }
            }
        }
        // A page private memory shows at another address: shown at two
        // addresses from now on, from its section.
        if let Some(Held::At(other)) = physical.pages.get(&pages[i]).map(|p| p.held)
            && !share(&mut physical, pages[i], other, (from, to))
        {
            return std::ptr::null_mut();
        }
        let Some(first) = physical.placed(pages[i]) else {
            return std::ptr::null_mut();
        };
        // One view per run of consecutive slices of one section, of pages
        // held there (the others go to private memory, or move first).
        let on_section = |page: &usize| physical.pages.get(page).is_some_and(|p| p.held == Held::Section);
        let run = 1 + pages[i + 1..]
            .iter()
            .zip(1..)
            .take_while(|&(page, k)| {
                on_section(page)
                    && physical.placed(*page).is_some_and(|s| {
                        Arc::ptr_eq(&s.section, &first.section) && s.index == first.index + k
                    })
            })
            .count();
        if let Some(next) = pages.get(i + run).filter(|page| on_section(page)).and_then(|page| physical.placed(*page)) {
            let why = if Arc::ptr_eq(&next.section, &first.section) {
                larp_gpu::ViewShort::Place
            } else {
                larp_gpu::ViewShort::Section
            };
            larp_gpu::title_memory_view_short(why, 1);
        }
        if !map_joined(&mut physical, base + i * PAGE, run * PAGE, first) {
            return std::ptr::null_mut();
        }
        i += run;
    }
    address
}

#[cfg(feature = "diagnostics")]
thread_local! {
    /// Whether the thread is in `XMemMapPhysicalPagesScatter`.
    static IN_SCATTER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Diagnostics: an `XMemMapPhysicalPages` call of `n` pages, mapping them
/// (`map`) or clearing them, counted by who called: the scattered mapping,
/// or the title from where it returns to (taken from the stack; first frame
/// skipped is this function, the second `XMemMapPhysicalPages`).
#[cfg(feature = "diagnostics")]
#[inline(never)]
fn count_change(n: usize, map: bool) {
    let origin = if IN_SCATTER.get() {
        larp_gpu::MappingOrigin::Scatter
    } else {
        use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
        let mut frame = std::ptr::null_mut();
        // SAFETY: room for one frame.
        let found = unsafe { RtlCaptureStackBackTrace(2, 1, &mut frame, std::ptr::null_mut()) } == 1;
        larp_gpu::MappingOrigin::Title {
            at: if found { frame as usize } else { 0 },
            image: crate::runtime::main_image().unwrap_or(0),
        }
    };
    larp_gpu::mapping_change(origin, map, n as u64);
}

/// For the alias pool's layout on the host and its diagnostics line
/// (`larp_gpu::regions::pool_pages`, `log_pool`): each 64 KiB page of `[from, to)` a view shows now, as its address and
/// the physical page it shows, named by its section and its place there
/// ([`Physical::slice`]: one place for each page, kept while the page
/// lives). The views are what is mapped, so nothing more is kept for it.
/// `false`, with nothing listed, while a mapping call holds the table: the
/// askers hold locks of `larp_gpu`'s and do not wait for one (a mapping
/// call waits for the title memory's readers under the table's lock).
fn mapped_pages(from: usize, to: usize, out: &mut Vec<(usize, [usize; 2])>) -> bool {
    let physical = match PHYSICAL.try_lock() {
        Ok(physical) => physical,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return false,
    };
    let first = physical
        .views
        .range(..=from)
        .next_back()
        .filter(|(base, (len, _))| **base + len > from)
        .map_or(from, |(&base, _)| base);
    for (&base, (len, slice)) in physical.views.range(first..to) {
        let section = Arc::as_ptr(&slice.section) as usize;
        let mut at = if base < from { base + (from - base).next_multiple_of(PAGE) } else { base };
        while at < (base + len).min(to) {
            out.push((at, [section, slice.index + (at - base) / PAGE]));
            at += PAGE;
        }
    }
    // Pages shown from private memory, named by their places as views'.
    let shown = out.len();
    for (&at, (_, slice)) in physical.private.range(from.next_multiple_of(PAGE)..to) {
        out.push((at, [Arc::as_ptr(&slice.section) as usize, slice.index]));
    }
    if out.len() > shown {
        out.sort_unstable_by_key(|page| page.0);
    }
    true
}

/// Whether every page of `pages` is shown at `base` on, page after page, by
/// the views mapped now: mapping them there again changes nothing.
fn shown_already(physical: &Physical, base: usize, pages: &[usize]) -> bool {
    pages.iter().enumerate().all(|(k, page)| {
        let at = base + k * PAGE;
        // Private memory there shows a page (`Held::At`): this one, or not.
        if let Some((shown, _)) = physical.private.get(&at) {
            return shown == page && physical.pages.get(page).is_some_and(|p| p.held == Held::At(at));
        }
        let Some(want) = physical.placed(*page) else {
            return false;
        };
        physical
            .views
            .range(..=at)
            .next_back()
            .filter(|(start, (size, _))| at < *start + size)
            .is_some_and(|(start, (_, slice))| {
                Arc::ptr_eq(&slice.section, &want.section) && slice.index + (at - start) / PAGE == want.index
            })
    })
}

/// One page at each address; null `pages`, or a page number 0, unmaps
/// (the title passes 0 for addresses to clear).
pub extern "system" fn XMemMapPhysicalPagesScatter(
    addresses: *const *mut c_void,
    n: usize,
    pages: *const usize,
) -> BOOL {
    if addresses.is_null() {
        return 0;
    }
    // Addresses that follow one another and are all mapped or all cleared
    // go to `XMemMapPhysicalPages` as one run: one view for the pages that
    // also follow one another in their section, one call to take a run
    // away. A view per page made tens of thousands of views, and under
    // Wine every view mapped or taken away costs a walk of the server's
    // list of them all, under the lock over the process's memory map (0.3
    // to 0.4 ms each with the world loaded). Windows cannot cut
    // a mapped view, so a later change of one page of a run takes its view
    // away whole and maps the rest again; a title thread touching the rest
    // in that moment faults, waits and goes on
    // (`larp_gpu::title_memory_remapping`'s handler).
    #[cfg(feature = "diagnostics")]
    {
        // SAFETY: the title passes `n` addresses and, unless null, `n` pages.
        let (addresses, pages) = unsafe {
            (std::slice::from_raw_parts(addresses, n), (!pages.is_null()).then(|| std::slice::from_raw_parts(pages, n)))
        };
        let clear = |i: usize| pages.is_none_or(|p| p[i] == 0);
        let runs = (0..n)
            .filter(|&i| i == 0 || addresses[i] as usize != addresses[i - 1] as usize + PAGE || clear(i) != clear(i - 1))
            .count();
        larp_gpu::mapping_note(0, 1);
        larp_gpu::mapping_note(1, n as u64);
        larp_gpu::mapping_note(2, runs as u64);
    }
    // The runs' calls below are counted as the scattered mapping's.
    #[cfg(feature = "diagnostics")]
    let _scattering = {
        struct Scattering;
        impl Drop for Scattering {
            fn drop(&mut self) {
                IN_SCATTER.set(false);
            }
        }
        IN_SCATTER.set(true);
        Scattering
    };
    // SAFETY: the title passes `n` addresses and, unless null, `n` pages.
    let address = |i: usize| unsafe { *addresses.add(i) };
    // SAFETY: as above.
    let clear = |i: usize| pages.is_null() || unsafe { *pages.add(i) } == 0;
    // Pages shown already where the title maps them stay out of the runs
    // (a run with one of them inside would be taken away and mapped again
    // whole, a gap over a page that does not change).
    let shown: Vec<bool> = {
        let physical = physical();
        (0..n)
            .map(|i| {
                // SAFETY: inside the title's `n` pages.
                !clear(i) && shown_already(&physical, address(i) as usize, unsafe { std::slice::from_raw_parts(pages.add(i), 1) })
            })
            .collect()
    };
    let mut i = 0;
    while i < n {
        if shown[i] {
            larp_gpu::mapping_note(3, 1);
            i += 1;
            continue;
        }
        let mut run = 1;
        while i + run < n
            && !shown[i + run]
            && address(i + run) as usize == address(i) as usize + run * PAGE
            && clear(i + run) == clear(i)
        {
            run += 1;
        }
        // SAFETY: inside the title's `n` pages.
        let page = if clear(i) { std::ptr::null() } else { unsafe { pages.add(i) } };
        if XMemMapPhysicalPages(address(i), run, page).is_null() {
            return 0;
        }
        i += run;
    }
    1
}

/// The most a view grows to by joining its neighbours ([`map_joined`]). A
/// view is taken away and mapped again whole for every page that joins it
/// and for every page of it the title changes, and for that moment none of
/// it is mapped.
const VIEW_MOST: usize = 64 * PAGE;

/// [`map`], after joining the view to its neighbours: where the view that
/// ends at `base` shows the places just before `slice`'s in the same
/// section, or the view that starts at the range's end those just after,
/// that view is taken away and one view is mapped over both, up to
/// [`VIEW_MOST`]. So the views follow the places whatever the order the
/// title maps its pages in: its pool at start-up goes page by page, 47,380
/// calls, and one view a page left as many views for the system to keep,
/// which under Wine every later change of mapping walks (the server's list
/// of a process's views: 0.3 to 0.4 ms a call with 50,000 of them,
/// in two runs). The caller's change of mapping holds the neighbours
/// too ([`joins`]).
fn map_joined(physical: &mut Physical, mut base: usize, mut len: usize, mut slice: Slice) -> bool {
    let fresh = (base, base + len);
    let mut joined = 0;
    if let Some((&at, (size, s))) = physical.views.range(..base).next_back()
        && at + size == base
        && size + len <= VIEW_MOST
        && Arc::ptr_eq(&s.section, &slice.section)
        && s.index + size / PAGE == slice.index
    {
        let (size, s) = (*size, s.clone());
        lift(physical, at);
        (base, len, slice) = (at, len + size, s);
        joined += 1;
    }
    if let Some((size, s)) = physical.views.get(&(base + len))
        && size + len <= VIEW_MOST
        && Arc::ptr_eq(&s.section, &slice.section)
        && s.index == slice.index + len / PAGE
    {
        let size = *size;
        lift(physical, base + len);
        len += size;
        joined += 1;
    }
    if joined > 0 {
        larp_gpu::title_memory_view_short(larp_gpu::ViewShort::Joined, joined);
        // One placeholder under the view to be: `map` then maps at once.
        join(physical, base, len);
    }
    map(physical, base, len, slice, fresh)
}

/// The bytes a mapping of `[from, to)` changes with the neighbours
/// [`map_joined`] may join: the view ending at `from` and the one starting
/// at `to`, where they could still grow.
fn joins(physical: &Physical, from: usize, to: usize) -> (usize, usize) {
    let mut reach = (from, to);
    if let Some((&at, &(size, _))) = physical.views.range(..from).next_back()
        && at + size == from
        && size < VIEW_MOST
    {
        reach.0 = at;
    }
    if let Some(&(size, _)) = physical.views.get(&to)
        && size < VIEW_MOST
    {
        reach.1 = to + size;
    }
    reach
}

/// Takes the whole view at `at` away, to be mapped again at once as part
/// of a longer one: what it shows does not change, and the GPU side is
/// told so (`larp_gpu::title_memory_view_again`: as for what stays of a
/// view `unmap` cuts).
fn lift(physical: &mut Physical, at: usize) {
    let Some((size, _)) = physical.views.remove(&at) else {
        return;
    };
    larp_gpu::title_memory_view_again(at, size);
    unmap_view(physical, at, size);
    larp_gpu::title_memory_view_call(false, size / PAGE, physical.views.len());
}

/// Takes the view of `size` bytes at `at` away, its range left reserved: a
/// placeholder of exactly it, or without the host's placeholders a plain
/// reservation of its own ([`Physical::pieces`]). Whether it went.
fn unmap_view(physical: &mut Physical, at: usize, size: usize) -> bool {
    let view = MEMORY_MAPPED_VIEW_ADDRESS { Value: at as *mut c_void };
    match calls() {
        Some(calls) => {
            // SAFETY: a view we mapped; it becomes a placeholder again.
            let unmapped = larp_gpu::mapping_call(true, || unsafe {
                (calls.unmap_view)(GetCurrentProcess(), view, MEM_PRESERVE_PLACEHOLDER)
            }) != 0;
            if unmapped {
                physical.placeholders.one(at, size);
            }
            unmapped
        }
        None => {
            // SAFETY: a view we mapped.
            let unmapped = larp_gpu::mapping_call(true, || unsafe { UnmapViewOfFile(view) }) != 0;
            if unmapped {
                reserve_piece(physical, at, size);
            }
            unmapped
        }
    }
}

/// Without the host's placeholders: frees `[base, base + len)` for a view.
/// Each reservation of ours meeting the range is released whole (only a
/// whole reservation can be) and its parts outside the range are reserved
/// again at once. Until the view is mapped the range is free address
/// space: an allocation of another thread landing there in that moment
/// makes the mapping fail (and the title see a failed call).
fn carve(physical: &mut Physical, base: usize, len: usize) {
    if len == 0 {
        return;
    }
    let end = base + len;
    let first = physical.pieces.range(..=base).next_back().filter(|&(&at, &size)| at + size > base).map(|(&at, _)| at);
    let hit: Vec<usize> = first.into_iter().chain(physical.pieces.range(base + 1..end).map(|(&at, _)| at)).collect();
    for at in hit {
        let Some(size) = physical.pieces.remove(&at) else {
            continue;
        };
        // SAFETY: a reservation of ours, which holds no view (views lie
        // between them).
        unsafe { VirtualFree(at as *mut c_void, 0, MEM_RELEASE) };
        if at < base {
            reserve_piece(physical, at, base - at);
        }
        if at + size > end {
            reserve_piece(physical, end, at + size - end);
        }
    }
}

/// Without the host's placeholders: reserves `[at, at + len)`, a
/// reservation of its own ([`Physical::pieces`]); lost if something else
/// took the range in the moment it was free.
fn reserve_piece(physical: &mut Physical, at: usize, len: usize) -> bool {
    // SAFETY: address space of the title's reservation, free just now.
    let got = unsafe { VirtualAlloc(at as *const c_void, len, MEM_RESERVE, PAGE_NOACCESS) };
    if got as usize == at {
        physical.pieces.insert(at, len);
        return true;
    }
    if !got.is_null() {
        // SAFETY: what was just reserved, elsewhere.
        unsafe { VirtualFree(got, 0, MEM_RELEASE) };
    }
    tracing::debug!(at = format_args!("{at:#x}"), len, "physical pages: a stretch of a reservation could not be reserved again");
    false
}

/// Joins the placeholders `[base, base + len)` lies over into one of
/// exactly that range: its first and last page are split out of the
/// placeholders that hold them, which makes the range's ends placeholder
/// ends, and those between are joined. Whether it is one now. None of that
/// asks the server anything under Wine.
fn join(physical: &mut Physical, base: usize, len: usize) -> bool {
    // Without placeholders `map` releases whatever reservations lie under
    // the range ([`carve`]).
    if calls().is_none() {
        return true;
    }
    if physical.placeholders.exact(base, len) {
        return true;
    }
    for edge in [base, base + len - PAGE] {
        // SAFETY: splits a placeholder around one page (failing harmlessly
        // when the page is the whole placeholder); acts only on
        // placeholders.
        let split = larp_gpu::mapping_call_of(
            larp_gpu::MappingCall::Split,
            || unsafe { VirtualFree(edge as *mut c_void, PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) != 0 },
            |&split| split,
        );
        if split {
            physical.placeholders.split(edge, PAGE);
        }
    }
    // SAFETY: joins placeholders that lie side by side over exactly the
    // range; fails and changes nothing otherwise.
    let joined = larp_gpu::mapping_call_of(
        larp_gpu::MappingCall::Split,
        || unsafe { VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS) != 0 },
        |&joined| joined,
    );
    if joined {
        physical.placeholders.one(base, len);
    }
    joined
}

/// Maps `slice` and the slices after it over `[base, base + len)`, which
/// must lie in one placeholder. `fresh` (start, end) is the part of the
/// range that shows the title something new; the rest showed the same
/// pages a moment ago in a view taken away for this one (what stays of a
/// view cut, a neighbour joined), and the GPU side is told nothing of it
/// but the view.
fn map(physical: &mut Physical, base: usize, len: usize, slice: Slice, fresh: (usize, usize)) -> bool {
    let Some(calls) = calls() else {
        return map_without_placeholders(physical, base, len, slice, fresh);
    };
    // SAFETY: maps the section in place of the placeholder that is exactly
    // the range; changes nothing where there is none.
    // (Timed with larp_gpu's memory-map calls in diagnostics builds.)
    let replace = || {
        larp_gpu::mapping_call(false, || unsafe {
            (calls.map_view)(
                slice.section.0,
                GetCurrentProcess(),
                base as *const c_void,
                (slice.index * PAGE) as u64,
                len,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                std::ptr::null_mut(),
                0,
            )
        })
    };
    // Where the range is known to be exactly one placeholder (a page mapped
    // before and taken away since: every mapping of it after the first), a
    // split would fail and change nothing: the view is mapped without one.
    // If that fails the belief was wrong; it is forgotten and the mapping
    // goes on as it would have: split, map.
    let mut view = MEMORY_MAPPED_VIEW_ADDRESS { Value: std::ptr::null_mut() };
    if physical.placeholders.exact(base, len) {
        larp_gpu::mapping_note(4, 1);
        view = replace();
        if view.Value as usize != base {
            larp_gpu::mapping_note(5, 1);
            physical.placeholders.forget(base, len);
        }
    }
    if view.Value as usize != base {
        // SAFETY: splits the placeholder around the range (failing
        // harmlessly when the range is the whole placeholder or lies over
        // several); acts only on placeholders.
        let split = larp_gpu::mapping_call_of(
            larp_gpu::MappingCall::Split,
            || unsafe { VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) != 0 },
            |&split| split,
        );
        if split {
            physical.placeholders.split(base, len);
        }
        view = replace();
    }
    // A range of several pages may lie over several placeholders (pages
    // taken away one by one leave one each, and the split above only works
    // inside one): they are joined into one, which the view replaces.
    if view.Value as usize != base && len > PAGE && join(physical, base, len) {
        view = replace();
    }
    // Still not: page by page, each inside the placeholder that holds it.
    if view.Value as usize != base && len > PAGE {
        larp_gpu::title_memory_view_short(larp_gpu::ViewShort::Placeholders, len / PAGE);
        return (0..len / PAGE).all(|k| {
            let slice = Slice { index: slice.index + k, section: slice.section.clone() };
            map(physical, base + k * PAGE, PAGE, slice, fresh)
        });
    }
    if view.Value as usize != base {
        tracing::warn!(
            address = format_args!("{base:#x}"),
            len,
            error = %std::io::Error::last_os_error(),
            "physical pages: mapping failed"
        );
        return false;
    }
    // A view now: no placeholder there.
    physical.placeholders.forget(base, len);
    shown(physical, base, len, slice, fresh)
}

/// [`map`] without the host's placeholders: the reservations under the
/// range are released, what of them lies outside it reserved again
/// ([`carve`]), and the view mapped in the gap.
fn map_without_placeholders(physical: &mut Physical, base: usize, len: usize, slice: Slice, fresh: (usize, usize)) -> bool {
    carve(physical, base, len);
    let offset = (slice.index * PAGE) as u64;
    // SAFETY: maps our section at an address of the title's reservation,
    // free just now.
    let view = larp_gpu::mapping_call(false, || unsafe {
        MapViewOfFileEx(slice.section.0, FILE_MAP_WRITE, (offset >> 32) as u32, offset as u32, len, base as *const c_void)
    });
    if view.Value as usize != base {
        let error = std::io::Error::last_os_error();
        if !view.Value.is_null() {
            // SAFETY: the view just mapped, elsewhere.
            unsafe { UnmapViewOfFile(view) };
        }
        reserve_piece(physical, base, len);
        tracing::warn!(address = format_args!("{base:#x}"), len, %error, "physical pages: mapping failed (no placeholders)");
        return false;
    }
    shown(physical, base, len, slice, fresh)
}

/// What follows the view of `slice` mapped over `[base, base + len)`: its
/// pages committed, the GPU side told, the view recorded.
fn shown(physical: &mut Physical, base: usize, len: usize, slice: Slice, fresh: (usize, usize)) -> bool {
    if !commit(base, len, &slice) {
        unmap_view(physical, base, len);
        return false;
    }
    // New contents, read-write: the GPU side's copies no longer guard it.
    let (from, to) = (fresh.0.clamp(base, base + len), fresh.1.clamp(base, base + len));
    if from < to {
        larp_gpu::title_memory_remapped(from, to - from);
    }
    // What the range shows now: what the GPU side reads in place, and the
    // addresses that show the same bytes (`larp_gpu` `titleviews`).
    larp_gpu::title_memory_view(base, len, slice.section.0 as usize, (slice.index * PAGE) as u64);
    physical.views.insert(base, (len, slice));
    larp_gpu::title_memory_view_call(true, len / PAGE, physical.views.len());
    true
}

/// Commits the section pages a view shows, `slice` and those after it (once
/// per page, whichever view: a page committed through one view is committed
/// in the section, for all).
fn commit(base: usize, len: usize, slice: &Slice) -> bool {
    use std::sync::atomic::Ordering::{Acquire, Release};
    let pages = slice.index..slice.index + len.div_ceil(PAGE);
    if slice.section.4 {
        return true;
    }
    let committed = &slice.section.1;
    if pages.clone().all(|i| committed[i / 64].load(Acquire) >> (i % 64) & 1 != 0) {
        return true;
    }
    // SAFETY: `[base, base + len)` is a view of a reserved section.
    if !unsafe { VirtualAlloc(base as *const c_void, len, MEM_COMMIT, PAGE_READWRITE) }.is_null() {
        for i in pages {
            committed[i / 64].fetch_or(1 << (i % 64), Release);
        }
        return true;
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_COMMITMENT_LIMIT as i32) {
        let mut info = PERFORMANCE_INFORMATION {
            cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        // SAFETY: the buffer and size describe a writable PERFORMANCE_INFORMATION.
        let queried = unsafe { K32GetPerformanceInfo(&mut info, info.cb) } != 0;
        larp_loader::log_crash(&commit_limit_message(len, &error, queried.then_some(&info)));
    } else {
        tracing::warn!(len, %error, "physical pages: committing failed");
    }
    false
}

fn commit_limit_message(
    len: usize,
    error: &std::io::Error,
    info: Option<&PERFORMANCE_INFORMATION>,
) -> String {
    let mut message = format!(
        "larp: Windows commit limit reached while committing {len} bytes of physical pages: {error}.\n"
    );
    if let Some(info) = info {
        use std::fmt::Write;

        let committed = info.CommitTotal * info.PageSize / MIB;
        let limit = info.CommitLimit * info.PageSize / MIB;
        let _ = writeln!(
            message,
            "System commit: {committed} MiB of {limit} MiB in use."
        );
    }
    message.push_str(
        "Close other applications or increase the Windows paging file size, then retry.\n",
    );
    message
}

/// Start and end of the bytes whose mapping `unmap(physical, base, len)`
/// and mapping `[base, base + len)` again change: the range, and the whole
/// of the views reaching out of it (`unmap` takes them away and maps what
/// stays of them again).
fn reach(physical: &Physical, base: usize, len: usize) -> (usize, usize) {
    let end = base.saturating_add(len);
    if len == 0 {
        return (base, end); // `unmap` changes nothing
    }
    let mut reach = (base, end);
    // As `unmap` finds them: the view holding `base`, the last starting
    // inside (views do not overlap).
    if let Some((&at, &(size, _))) = physical.views.range(..=base).next_back()
        && at + size > base
    {
        reach = (at, end.max(at + size));
    }
    if let Some((&at, &(size, _))) = physical.views.range(base + 1..end).next_back() {
        reach.1 = reach.1.max(at + size);
    }
    reach
}

/// Returns `[base, base + len)` to placeholders; views reaching past it
/// are mapped again outside it.
fn unmap(physical: &mut Physical, base: usize, len: usize) {
    // No bytes: no view to return. The search below would still find the
    // view holding `base` and cut it in two there, and its range of views
    // starting inside would run backwards (which `BTreeMap` panics on).
    if len == 0 {
        return;
    }
    let end = base + len;
    // Views do not overlap: the one holding `base`, then those starting
    // inside.
    let first = physical
        .views
        .range(..=base)
        .next_back()
        .filter(|(at, (size, _))| *at + size > base)
        .map(|(at, _)| *at);
    let hit: Vec<usize> = first
        .into_iter()
        .chain(physical.views.range(base + 1..end).map(|(at, _)| *at))
        .collect();
    for at in hit {
        let Some((size, slice)) = physical.views.remove(&at) else {
            continue;
        };
        // The part that goes shows nothing from here on; the rest is mapped
        // again below at the same addresses and shows what it showed: the
        // GPU side gives up its guards there (the new views are read-write)
        // and is told nothing else, so that no page the title still uses
        // reads as gone for a moment (a placed texture looked at again).
        let (gone, gone_end) = (at.max(base), (at + size).min(end));
        larp_gpu::title_memory_remapped(gone, gone_end - gone);
        if at < gone {
            larp_gpu::title_memory_view_again(at, gone - at);
        }
        if gone_end < at + size {
            larp_gpu::title_memory_view_again(gone_end, at + size - gone_end);
        }
        // A placeholder (or a reservation) of exactly the view's range (what
        // is mapped again of it below splits it).
        unmap_view(physical, at, size);
        larp_gpu::title_memory_view_call(false, size / PAGE, physical.views.len());
        let again = base.saturating_sub(at) + (at + size).saturating_sub(end);
        if again > 0 {
            larp_gpu::title_memory_view_cut(again / PAGE);
        }
        if at < base {
            map(physical, at, base - at, slice.clone(), (at, at));
        }
        if at + size > end {
            let index = slice.index + (end - at) / PAGE;
            map(physical, end, at + size - end, Slice { index, ..slice }, (end, end));
        }
    }
    unmap_private(physical, base, end);
}

/// How many of `pages`, from the first on, go to private memory together
/// at consecutive addresses: pages held nowhere or parked, each once (a
/// page twice in one call is shown at two addresses: [`share`]). None on
/// the section path, where every page is held in its section.
fn private_run(physical: &Physical, pages: &[usize]) -> usize {
    // Most calls map a page or a few: those are looked for among the pages
    // before them, with no set made.
    const FEW: usize = 16;
    let mut seen = std::collections::HashSet::new();
    pages
        .iter()
        .enumerate()
        .take_while(|&(k, &number)| {
            physical
                .pages
                .get(&number)
                .is_some_and(|p| matches!(p.held, Held::Blank | Held::Parked) && p.place.is_some())
                && if pages.len() <= FEW { !pages[..k].contains(&number) } else { seen.insert(number) }
        })
        .count()
}

/// Shows `pages` from private memory at `at` on, one after another: their
/// bytes (zero, or parked) in memory committed in place of the placeholders
/// there. False if no private memory could be had there: nothing changed.
fn show_private(physical: &mut Physical, at: usize, pages: &[usize]) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let len = pages.len() * PAGE;
    // View memory to the GPU side before it can find it committed.
    larp_gpu::title_memory_private(at, len, true);
    if !commit_private(physical, at, len) {
        larp_gpu::title_memory_private(at, len, false);
        tracing::warn!(
            address = format_args!("{at:#x}"),
            len,
            error = %std::io::Error::last_os_error(),
            "physical pages: no private memory to show them in; they move to their section"
        );
        return false;
    }
    for (k, &number) in pages.iter().enumerate() {
        let address = at + k * PAGE;
        let Some(page) = physical.pages.get_mut(&number) else {
            continue;
        };
        let Some(place) = page.place else {
            continue;
        };
        if page.held == Held::Parked {
            unpark(&page.section, place, address);
        }
        page.held = Held::At(address);
        let slice = Slice { section: page.section.clone(), index: place };
        physical.private.insert(address, (number, slice));
    }
    larp_gpu::PRIVATE_PAGES.shown.fetch_add(pages.len() as u64, Relaxed);
    // New contents, read-write.
    larp_gpu::title_memory_remapped(at, len);
    // What the GPU side reads in place, by the bytes it shows (as for a
    // view), a page at a time: each page is taken away on its own, and
    // what the GPU side forgets then is every view told of that touches it.
    for k in 0..pages.len() {
        let address = at + k * PAGE;
        if let Some((_, slice)) = physical.private.get(&address) {
            larp_gpu::title_memory_view(address, PAGE, slice.section.0 as usize, (slice.index * PAGE) as u64);
        }
    }
    true
}

/// Commits private memory over `[at, at + len)` in place of the
/// placeholders there, made one first as [`map`] does for a view; page by
/// page where they will not join, and always off Wine, where a private
/// allocation can only be given back whole. All or nothing.
fn commit_private(physical: &mut Physical, at: usize, len: usize) -> bool {
    // SAFETY: replaces a placeholder that is exactly the range, and
    // changes nothing where there is none.
    let replace = |at: usize, len: usize| {
        larp_gpu::mapping_call(false, || unsafe {
            VirtualAlloc2(
                GetCurrentProcess(),
                at as *const c_void,
                len,
                MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                std::ptr::null_mut(),
                0,
            )
        }) as usize
            == at
    };
    let whole = |physical: &mut Physical, at: usize, len: usize| {
        if physical.placeholders.exact(at, len) {
            larp_gpu::mapping_note(4, 1);
            if replace(at, len) {
                physical.placeholders.forget(at, len);
                return true;
            }
            larp_gpu::mapping_note(5, 1);
            physical.placeholders.forget(at, len);
        }
        // SAFETY: splits the placeholder around the range (failing
        // harmlessly when the range is the whole placeholder or lies over
        // several); acts only on placeholders.
        let split = larp_gpu::mapping_call_of(
            larp_gpu::MappingCall::Split,
            || unsafe { VirtualFree(at as *mut c_void, len, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) != 0 },
            |&split| split,
        );
        if split {
            physical.placeholders.split(at, len);
        }
        if replace(at, len) || (len > PAGE && join(physical, at, len) && replace(at, len)) {
            physical.placeholders.forget(at, len);
            return true;
        }
        false
    };
    if crate::platform::on_wine() && whole(physical, at, len) {
        return true;
    }
    let mut done = 0;
    while done < len {
        if !whole(physical, at + done, PAGE) {
            if done > 0 {
                release_private(physical, at, done);
            }
            return false;
        }
        done += PAGE;
    }
    true
}

/// Gives `[at, at + len)`, private memory of ours, back to placeholders;
/// page by page where one call cannot (the range lies over several
/// allocations).
fn release_private(physical: &mut Physical, at: usize, len: usize) {
    // SAFETY: private memory of ours; it becomes a placeholder again.
    let release = |at: usize, len: usize| {
        larp_gpu::mapping_call(true, || unsafe {
            VirtualFree(at as *mut c_void, len, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) != 0
        })
    };
    if release(at, len) {
        physical.placeholders.one(at, len);
        return;
    }
    for k in 0..len / PAGE {
        let page = at + k * PAGE;
        if release(page, PAGE) {
            physical.placeholders.one(page, PAGE);
        } else {
            physical.placeholders.forget(page, PAGE);
            tracing::warn!(
                address = format_args!("{page:#x}"),
                error = %std::io::Error::last_os_error(),
                "physical pages: private memory could not be given back"
            );
        }
    }
}

/// Takes away the private memory that shows pages in `[from, to)`, each
/// page's bytes kept first ([`park`]) unless the title freed it.
fn unmap_private(physical: &mut Physical, from: usize, to: usize) {
    use std::sync::atomic::Ordering::Relaxed;
    if physical.private.is_empty() {
        return;
    }
    let hit: Vec<(usize, usize)> = physical.private.range(from..to).map(|(&at, &(number, _))| (at, number)).collect();
    let mut k = 0;
    while k < hit.len() {
        // A run of pages at consecutive addresses, given back in one call.
        let run = 1 + hit[k + 1..].iter().zip(1..).take_while(|&(&(at, _), j)| at == hit[k].0 + j * PAGE).count();
        let (at, len) = (hit[k].0, run * PAGE);
        // What it showed is gone (and its guards with it).
        larp_gpu::title_memory_remapped(at, len);
        for &(address, number) in &hit[k..k + run] {
            let Some((_, slice)) = physical.private.remove(&address) else {
                continue;
            };
            larp_gpu::PRIVATE_PAGES.shown.fetch_sub(1, Relaxed);
            // A page the title freed: its bytes go with the memory.
            if physical.pages.get(&number).is_none_or(|p| p.held != Held::At(address)) {
                continue;
            }
            match park(&slice.section, slice.index, address) {
                Some(held) => {
                    if let Some(page) = physical.pages.get_mut(&number) {
                        page.held = held;
                    }
                }
                // Nowhere to keep them: into its section.
                None => {
                    if !to_section(physical, number, Some(address)) {
                        tracing::warn!(page = number, "physical pages: the bytes of a page taken away are lost");
                        if let Some(page) = physical.pages.get_mut(&number) {
                            page.held = Held::Blank;
                        }
                    }
                }
            }
        }
        release_private(physical, at, len);
        larp_gpu::title_memory_private(at, len, false);
        k += run;
    }
}

/// Whether all of `bytes` are zero.
fn is_zero(bytes: &[u8]) -> bool {
    bytes.chunks_exact(16).all(|c| u128::from_ne_bytes(c.try_into().unwrap_or_default()) == 0)
        && bytes.chunks_exact(16).remainder().iter().all(|&b| b == 0)
}

/// Keeps the bytes of the page that private memory at `at` shows (at
/// `place` in `section`) before the memory goes: in the section's twin, or
/// nowhere if they are all zero. What holds them then; `None` if there is
/// no twin to keep them in.
fn park(section: &Section, place: usize, at: usize) -> Option<Held> {
    use std::sync::atomic::Ordering::Relaxed;
    // Committed read-write by us, read-only at most by the guards; but the
    // title's own protection calls go to the host, and one could have left
    // a page of it unreadable (as with a view). It is given back next.
    if !larp_gpu::title_memory_readable(at, PAGE) {
        let mut old = 0;
        // SAFETY: committed private memory of ours; only its protection
        // changes.
        if unsafe { VirtualProtect(at as *const c_void, PAGE, PAGE_READONLY, &mut old) } == 0 {
            tracing::warn!(
                address = format_args!("{at:#x}"),
                error = %std::io::Error::last_os_error(),
                "physical pages: a page taken away could not be read; its bytes are lost"
            );
            return Some(Held::Blank);
        }
    }
    // SAFETY: committed private memory of ours, readable (above).
    let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, PAGE) };
    if is_zero(bytes) {
        larp_gpu::PRIVATE_PAGES.blank.fetch_add(1, Relaxed);
        return Some(Held::Blank);
    }
    let twin = section.twin();
    if twin == 0 {
        return None;
    }
    let slot = twin + place * PAGE;
    // SAFETY: a page of the twin, our reservation.
    if unsafe { VirtualAlloc(slot as *const c_void, PAGE, MEM_COMMIT, PAGE_READWRITE) }.is_null() {
        return None;
    }
    // SAFETY: a page each, apart.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), slot as *mut u8, PAGE) };
    larp_gpu::PRIVATE_PAGES.parks.fetch_add(1, Relaxed);
    larp_gpu::PRIVATE_PAGES.parked.fetch_add(1, Relaxed);
    Some(Held::Parked)
}

/// Copies the bytes of the page parked at `place` of `section` to `at`
/// (private memory just committed for it), and gives its place in the twin
/// back.
fn unpark(section: &Section, place: usize, at: usize) {
    let slot = section.twin() + place * PAGE;
    // SAFETY: a page parked in the twin (committed), and a committed page
    // of ours.
    unsafe { std::ptr::copy_nonoverlapping(slot as *const u8, at as *mut u8, PAGE) };
    discard(section, place);
}

/// Gives back the twin's page that holds the parked page at `place` of
/// `section`: its bytes are no longer wanted there.
fn discard(section: &Section, place: usize) {
    let twin = section.twin();
    if twin != 0 {
        // SAFETY: a page of the twin, our reservation.
        unsafe { VirtualFree((twin + place * PAGE) as *mut c_void, PAGE, MEM_DECOMMIT) };
    }
    larp_gpu::PRIVATE_PAGES.parked.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
}

/// Moves page `number`'s bytes to its place in its section, so that views
/// show it from now on: from private memory at `from` if given, else from
/// where they are kept (parked; or nowhere, and the place is zero already:
/// nothing but views of this page ever wrote it). Whether they are there.
fn to_section(physical: &mut Physical, number: usize, from: Option<usize>) -> bool {
    let Some(page) = physical.pages.get_mut(&number) else {
        return false;
    };
    let Some(place) = page.place else {
        return false;
    };
    let source = match (page.held, from) {
        (Held::Section, _) => return true,
        (_, Some(at)) | (Held::At(at), None) => Some(at),
        (Held::Parked, None) => match page.section.twin() {
            0 => return false,
            twin => Some(twin + place * PAGE),
        },
        (Held::Blank, None) => None,
    };
    if let Some(source) = source {
        let offset = (place * PAGE) as u64;
        // A view of the place of its own, for the copy.
        // SAFETY: a view of our section, of a page inside it.
        let view = unsafe { MapViewOfFile(page.section.0, FILE_MAP_WRITE, (offset >> 32) as u32, offset as u32, PAGE) };
        if view.Value.is_null() {
            tracing::warn!(
                page = number,
                error = %std::io::Error::last_os_error(),
                "physical pages: no view of a page's place in its section"
            );
            return false;
        }
        let slice = Slice { section: page.section.clone(), index: place };
        let committed = commit(view.Value as usize, PAGE, &slice);
        if committed {
            // SAFETY: a readable page of ours, and the view's page.
            unsafe { std::ptr::copy_nonoverlapping(source as *const u8, view.Value.cast::<u8>(), PAGE) };
        }
        // SAFETY: the view just mapped.
        unsafe { UnmapViewOfFile(view) };
        if !committed {
            return false;
        }
    }
    if page.held == Held::Parked {
        discard(&page.section, place);
    }
    page.held = Held::Section;
    larp_gpu::PRIVATE_PAGES.moved.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    true
}

/// Page `number`, which private memory at `at` shows, is to be shown at
/// another address as well: its bytes go to its place in its section, and
/// `at` shows them through a view from now on, as the other address will.
/// `span` is the change of mapping under way, whose bytes need no other
/// hold (pages lie wholly inside it or outside). The view is not joined
/// to its neighbours: that would take them away for a moment, and only
/// this page is held.
fn share(physical: &mut Physical, number: usize, at: usize, span: (usize, usize)) -> bool {
    let _changing = (at < span.0 || at + PAGE > span.1).then(|| larp_gpu::title_memory_remapping(at, PAGE));
    // The same bytes through a view from now on, read-write: the guards
    // there are given up (and none is set while the change holds them).
    larp_gpu::title_memory_view_again(at, PAGE);
    // The title's writers fault and wait until the view is there
    // (`larp_gpu::title_memory_remapping`'s handler): a write let through
    // after the copy would be lost.
    let mut old = 0;
    // SAFETY: committed private memory of ours; only its protection changes.
    let stopped = unsafe { VirtualProtect(at as *const c_void, PAGE, PAGE_READONLY, &mut old) } != 0;
    if !stopped || !to_section(physical, number, Some(at)) {
        tracing::warn!(
            page = number,
            address = format_args!("{at:#x}"),
            error = %std::io::Error::last_os_error(),
            "physical pages: a page could not move to its section to be shown twice"
        );
        if stopped {
            // SAFETY: as above.
            unsafe { VirtualProtect(at as *const c_void, PAGE, PAGE_READWRITE, &mut old) };
        }
        return false;
    }
    physical.private.remove(&at);
    larp_gpu::PRIVATE_PAGES.shown.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    release_private(physical, at, PAGE);
    larp_gpu::title_memory_private(at, PAGE, false);
    let Some(slice) = physical.placed(number) else {
        return false;
    };
    map(physical, at, PAGE, slice, (at, at))
}

/// The oldest layout we know; newer titles pass other flag values (Minecraft
/// 0x20000001) and read the same leading fields.
#[repr(C)]
#[derive(Debug, Default)]
pub struct WorkingSet {
    pub title_limit: usize,
    pub title_used: usize,
    pub tools_limit: usize,
    pub tools_used: usize,
    pub stack_used: u32,
    pub physical_pages: u32,
    pub gpu_optimal_limit: usize,
    pub gpu_optimal_used: usize,
    pub tools_gpu_optimal_limit: usize,
    pub tools_gpu_optimal_used: usize,
    pub kernel_pool_used: u32,
    pub kernel_pool_limit: u32,
}

/// The title's budget and our process's commit as what it uses. No tools
/// memory: a retail console.
// shortcut: all fields are filled whatever the flags ask for, and use is
// not split by bandwidth class (GPU-optimal use reads 0); track
// allocations per class if a title budgets from that field.
pub extern "system" fn XMemGetWorkingSetStatistics(_which: u32, out: *mut WorkingSet) -> BOOL {
    if out.is_null() {
        return 0;
    }
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: our own process and a sized structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    let (gpu_optimal, standard) = larp_gpu::console::current().title_memory();
    let stats = WorkingSet {
        title_limit: gpu_optimal + standard - TRANSFERRED.load(Ordering::Relaxed),
        title_used: counters.PagefileUsage,
        gpu_optimal_limit: gpu_optimal,
        ..Default::default()
    };
    // What the title is told, logged at the first asking and at every
    // 1,024th: "used" is all the process has committed, the layer's own
    // memory and the card's included (27 GB in one run's gameplay against a
    // limit of 13.5 GB). A title that budgets its streaming from these two
    // figures believes it is far over its limit.
    // shortcut: the figure is not yet the title's own memory alone (its
    // heaps and the pages it mapped); count those if this line shows the
    // title asking.
    static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let asked = ASKED.fetch_add(1, Ordering::Relaxed);
    if asked.is_multiple_of(1024) {
        tracing::debug!(
            asked = asked + 1,
            which = _which,
            limit_mb = stats.title_limit >> 20,
            used_mb = stats.title_used >> 20,
            "title memory: the title asked how much it uses"
        );
    }
    // SAFETY: checked non-null; the title passes room for the structure.
    unsafe { out.write(stats) };
    1
}

/// Hands title memory (standard, in 2 MiB pages) to the system. The other
/// transfers involve tools memory, which a retail console has none of.
pub extern "system" fn XMemTransferMemory(kind: u32, size: usize) -> BOOL {
    const TITLE_TO_SYSTEM: u32 = 0;
    tracing::debug!(kind, size, "XMemTransferMemory: called");
    if size == 0 {
        return 1;
    }
    let Some(size) = size.checked_next_multiple_of(2 * MIB) else {
        return 0;
    };
    let standard = larp_gpu::console::current().title_memory().1;
    let moved = kind == TITLE_TO_SYSTEM
        && TRANSFERRED
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |t| {
                t.checked_add(size).filter(|&t| t <= standard)
            })
            .is_ok();
    moved.into()
}

pub(crate) fn module() -> HleModule {
    larp_gpu::regions::mapped_pages_from(mapped_pages);
    HleModule {
        name: "xmem",
        dlls: &["xmem.dll"],
        exports: vec![
            hle_export!(XMemAlloc),
            hle_export!(XMemFree),
            hle_export!(XMemAllocDefault),
            hle_export!(XMemFreeDefault),
            hle_export!(XMemIsToolsMemAvailable),
            hle_export!(XMemAllocatePhysicalPages),
            hle_export!(XMemFreePhysicalPages),
            hle_export!(XMemMapPhysicalPages),
            hle_export!(XMemMapPhysicalPagesScatter),
            hle_export!(XMemVirtualAlloc),
            hle_export!(XMemVirtualQuery),
            hle_export!(XMemGetWorkingSetStatistics),
            hle_export!(XMemTransferMemory),
        ],
    }
}

#[cfg(test)]
mod private_tests {
    use super::is_zero;

    #[test]
    fn zero_pages_are_told_from_written_ones() {
        let mut page = vec![0u8; super::PAGE];
        assert!(is_zero(&page));
        for at in [0, 15, 16, super::PAGE / 2, super::PAGE - 1] {
            page[at] = 1;
            assert!(!is_zero(&page), "a byte at {at}");
            page[at] = 0;
        }
        // A length that is not a multiple of 16: the bytes past the last
        // whole chunk count too.
        let mut odd = vec![0u8; 37];
        assert!(is_zero(&odd));
        odd[36] = 7;
        assert!(!is_zero(&odd));
        assert!(is_zero(&[]));
    }
}
