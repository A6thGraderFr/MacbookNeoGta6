//! Each title thread's TEB and static TLS, the process' PEB, and title
//! threads.
//!
//! Windows x64 code finds its thread through `gs`: `gs:[0x30]` is the TEB's
//! own address (`NtCurrentTeb`), `gs:[0x58]` the thread's array of static
//! TLS blocks, one per image with a TLS directory (`__declspec(thread)`
//! compiles to `mov rcx, gs:[0x58]` then `[rcx + _tls_index * 8]`). How
//! `gs` gets there differs:
//!
//! - Linux leaves `gs` unused in user space: [`install`] points its base at
//!   the TEB (`arch_prctl(ARCH_SET_GS)`), and every TEB field is reachable
//!   through it;
//! - macOS points `gs` at the thread's pthread TSD slots and keeps it there,
//!   but reserves two slots for Windows code, at exactly the offsets it
//!   reads directly: [`install`] stores the TEB's address in the slot at
//!   `gs:[0x30]` and the TLS array in the one at `gs:[0x58]`, as Wine does.
//!   Code reaching any other TEB field goes through `gs:[0x30]` first, which
//!   is how MSVC writes it. (`__chkstk` reads the stack limit at
//!   `gs:[0x10]` directly; what it finds there only makes it skip its
//!   probes, which macOS stacks, mapped whole, do not need.)
//!
//! Rosetta gives x86-64 processes the same `gs` and TSD on Apple silicon.
//!
//! The title's images register their TLS templates here
//! ([`register_tls`]): the first (the executable, mapped first) takes index
//! 0, as an exe does on Windows. Each title thread ([`spawn`], or a thread
//! taken over with [`attach`]) gets a TEB, its blocks copied from the
//! templates, and the images' TLS callbacks with `DLL_THREAD_ATTACH`.

use std::cell::Cell;
use std::sync::{Mutex, MutexGuard};

use crate::image::TlsTemplate;
use crate::vm::{self, MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VmError};

/// TEB field offsets (x64).
pub mod offsets {
    pub const EXCEPTION_LIST: usize = 0x00;
    pub const STACK_BASE: usize = 0x08;
    pub const STACK_LIMIT: usize = 0x10;
    pub const SELF: usize = 0x30;
    pub const PROCESS_ID: usize = 0x40;
    pub const THREAD_ID: usize = 0x48;
    pub const TLS_POINTER: usize = 0x58;
    pub const PEB: usize = 0x60;
    pub const LAST_ERROR: usize = 0x68;
    pub const DEALLOCATION_STACK: usize = 0x1478;
    pub const TLS_SLOTS: usize = 0x1480;
    pub const TLS_EXPANSION_SLOTS: usize = 0x1780;
    pub const FLS_DATA: usize = 0x17c8;

    /// PEB field offsets (x64).
    pub const PEB_BEING_DEBUGGED: usize = 0x02;
    pub const PEB_IMAGE_BASE: usize = 0x10;
    pub const PEB_PROCESS_HEAP: usize = 0x30;
    pub const PEB_NUMBER_OF_PROCESSORS: usize = 0xb8;
    pub const PEB_OS_MAJOR: usize = 0x118;
    pub const PEB_OS_MINOR: usize = 0x11c;
    pub const PEB_OS_BUILD: usize = 0x120;
    pub const PEB_OS_PLATFORM: usize = 0x124;
}

/// The TEB's size on Windows 10 x64 is 0x1838; two pages hold it.
const TEB_SIZE: usize = 0x2000;
const PEB_SIZE: usize = 0x1000;
/// `TlsAlloc` slots in the TEB, and in its expansion array.
pub const TLS_MINIMUM_AVAILABLE: usize = 64;
pub const TLS_EXPANSION_SLOTS: usize = 1024;

pub const DLL_PROCESS_DETACH: u32 = 0;
pub const DLL_PROCESS_ATTACH: u32 = 1;
pub const DLL_THREAD_ATTACH: u32 = 2;
pub const DLL_THREAD_DETACH: u32 = 3;

/// A TLS callback (`PIMAGE_TLS_CALLBACK`).
pub type TlsCallback = extern "win64" fn(module: usize, reason: u32, reserved: usize);
/// A thread's start routine (`LPTHREAD_START_ROUTINE`).
pub type ThreadStart = extern "win64" fn(parameter: usize) -> u32;

/// One image's static TLS.
#[derive(Debug, Clone)]
struct Module {
    base: usize,
    template: TlsTemplate,
}

#[derive(Default)]
struct Process {
    peb: usize,
    /// By TLS index; `None` once the image is unmapped (indices stay).
    modules: Vec<Option<Module>>,
    /// `TlsAlloc` slots in use: 64 in the TEB, then the expansion slots.
    slots: Vec<bool>,
}

static PROCESS: Mutex<Process> = Mutex::new(Process { peb: 0, modules: Vec::new(), slots: Vec::new() });

fn process() -> MutexGuard<'static, Process> {
    PROCESS.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    /// This thread's TEB, 0 if it has none.
    static CURRENT: Cell<usize> = const { Cell::new(0) };
}

fn put<T>(at: usize, value: T) {
    // SAFETY: callers write fields of a TEB or PEB of ours.
    unsafe { (at as *mut T).write_unaligned(value) }
}

fn get<T: Copy>(at: usize) -> T {
    // SAFETY: callers read fields of a TEB or PEB of ours.
    unsafe { (at as *const T).read_unaligned() }
}

/// What the PEB tells the title about the process.
#[derive(Debug, Clone, Copy)]
pub struct ProcessInfo {
    pub image_base: usize,
    pub processors: u32,
    pub heap: usize,
}

/// Makes the PEB (once; later calls update it). Returns its address.
pub fn init_process(info: ProcessInfo) -> Result<usize, VmError> {
    let mut process = process();
    if process.peb == 0 {
        process.peb = vm::allocate(0, PEB_SIZE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE)?;
    }
    let peb = process.peb;
    use offsets::*;
    put::<u8>(peb + PEB_BEING_DEBUGGED, 0);
    put(peb + PEB_IMAGE_BASE, info.image_base);
    put(peb + PEB_PROCESS_HEAP, info.heap);
    put(peb + PEB_NUMBER_OF_PROCESSORS, info.processors);
    // What the console reports: Windows 10, build 19041 (Mac-Loader's HLE answers
    // the version calls the same way).
    put::<u32>(peb + PEB_OS_MAJOR, 10);
    put::<u32>(peb + PEB_OS_MINOR, 0);
    put::<u16>(peb + PEB_OS_BUILD, 19041);
    put::<u32>(peb + PEB_OS_PLATFORM, 2);
    Ok(peb)
}

/// The PEB, 0 before [`init_process`].
pub fn peb() -> usize {
    process().peb
}

/// Registers an image's static TLS: it takes the next index, written to
/// the image's `_tls_index`. Threads made from now on get a block of it;
/// threads already running do not (on Windows, too, an image with static
/// TLS loaded late is only seen by new threads). Returns the index.
pub fn register_tls(module_base: usize, template: &TlsTemplate) -> u32 {
    let mut process = process();
    let index = process.modules.len() as u32;
    // SAFETY: the image's `_tls_index`, in the mapped image (read-write data).
    unsafe { (template.index_slot as *mut u32).write_unaligned(index) };
    process.modules.push(Some(Module { base: module_base, template: template.clone() }));
    index
}

/// Forgets the TLS of the image at `module_base` (it is being unmapped):
/// threads made from now on get no block of it. Its index is not reused.
pub fn unregister_tls(module_base: usize) {
    for module in process().modules.iter_mut() {
        if module.as_ref().is_some_and(|m| m.base == module_base) {
            *module = None;
        }
    }
}

/// A title thread's TEB and TLS blocks, freed when it is dropped.
#[derive(Debug)]
pub struct Teb {
    address: usize,
    tls_array: usize,
    blocks: Vec<usize>,
}

impl Teb {
    /// A TEB for a thread whose stack is `[stack_limit, stack_base)`, with
    /// a block of every registered image's TLS.
    pub fn new(stack_base: usize, stack_limit: usize) -> Result<Teb, VmError> {
        // Held throughout: an image is not unmapped while its template is
        // copied (lock order: this, then the memory table).
        let process = process();
        let (peb, modules) = (process.peb, &process.modules);
        let address = vm::allocate(0, TEB_SIZE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE)?;
        let mut teb = Teb { address, tls_array: 0, blocks: Vec::new() };
        use offsets::*;
        put(address + EXCEPTION_LIST, usize::MAX); // the end of an empty frame chain
        put(address + STACK_BASE, stack_base);
        put(address + STACK_LIMIT, stack_limit);
        put(address + DEALLOCATION_STACK, stack_limit);
        put(address + SELF, address);
        put(address + PROCESS_ID, std::process::id() as usize);
        put(address + THREAD_ID, thread_id());
        put(address + PEB, peb);

        if !modules.is_empty() {
            let array_len = (modules.len() * 8).next_multiple_of(vm::PAGE);
            teb.tls_array = vm::allocate(0, array_len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE)?;
            for (i, module) in modules.iter().enumerate() {
                let Some(module) = module else { continue };
                let block = new_block(&module.template)?;
                teb.blocks.push(block);
                put(teb.tls_array + i * 8, block);
            }
            put(address + TLS_POINTER, teb.tls_array);
        }
        Ok(teb)
    }

    /// The TEB's address.
    pub fn address(&self) -> usize {
        self.address
    }

    /// The thread's array of static TLS blocks (`gs:[0x58]`).
    pub fn tls_array(&self) -> usize {
        self.tls_array
    }
}

impl Drop for Teb {
    fn drop(&mut self) {
        if CURRENT.with(Cell::get) == self.address {
            uninstall();
        }
        for &block in &self.blocks {
            let _ = vm::release(block);
        }
        if self.tls_array != 0 {
            let _ = vm::release(self.tls_array);
        }
        if let Some(expansion) = std::num::NonZeroUsize::new(get(self.address + offsets::TLS_EXPANSION_SLOTS)) {
            let _ = vm::release(expansion.get());
        }
        let _ = vm::release(self.address);
    }
}

/// A thread's block of an image's TLS: the template's data, then zeros.
fn new_block(template: &TlsTemplate) -> Result<usize, VmError> {
    let len = template.size().max(1).next_multiple_of(vm::PAGE);
    let block = vm::allocate(0, len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE)?;
    // SAFETY: the template lies in the mapped image; the block is ours and
    // large enough (fresh pages are zeros, so the zero fill is there).
    unsafe {
        std::ptr::copy_nonoverlapping(template.start as *const u8, block as *mut u8, template.end - template.start);
    }
    Ok(block)
}

/// The calling thread's id, as Windows hands them out: unique in the
/// process, a multiple of 4, never 0 (`GetCurrentThreadId`, the TEB's
/// `ClientId`). The kernel's ids do not fit: macOS's are 64-bit.
pub fn thread_id() -> usize {
    THREAD_ID.with(|id| match id.get() {
        0 => {
            let new = new_thread_id();
            id.set(new);
            new
        }
        id => id,
    })
}

static NEXT_THREAD_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x100);

thread_local! {
    static THREAD_ID: Cell<usize> = const { Cell::new(0) };
}

/// An id for a thread about to start (`CreateThread` returns it before the
/// thread runs); the thread takes it with [`adopt_thread_id`].
pub fn new_thread_id() -> usize {
    NEXT_THREAD_ID.fetch_add(4, std::sync::atomic::Ordering::Relaxed)
}

/// Gives the calling thread `id`, from [`new_thread_id`], before anything
/// asked for its id.
pub fn adopt_thread_id(id: usize) {
    THREAD_ID.with(|cell| cell.set(id));
}

/// Makes `teb` the calling thread's: from now on, the title's code finds
/// it through `gs`.
///
/// # Safety
/// `teb` must outlive its use on this thread (drop it, or [`uninstall`],
/// before it goes). On Linux nothing else of the process may use `gs`.
pub unsafe fn install(teb: &Teb) {
    // Title code faults into the signal handlers, which need the room.
    if let Err(e) = crate::exception::signal::ensure_alt_stack() {
        tracing::warn!("no signal stack for a title thread: {e}");
    }
    set_gs(teb.address, teb.tls_array);
    CURRENT.with(|c| c.set(teb.address));
}

/// The calling thread no longer has a TEB.
pub fn uninstall() {
    set_gs(0, 0);
    CURRENT.with(|c| c.set(0));
}

#[cfg(target_os = "linux")]
fn set_gs(teb: usize, _tls_array: usize) {
    const ARCH_SET_GS: libc::c_int = 0x1001;
    // SAFETY: sets this thread's gs base; Linux user space leaves gs unused.
    unsafe { libc::syscall(libc::SYS_arch_prctl, ARCH_SET_GS, teb) };
}

#[cfg(target_os = "macos")]
fn set_gs(teb: usize, tls_array: usize) {
    // SAFETY: the two TSD slots macOS reserves for Windows code (slots 6
    // and 11, `_PTHREAD_TSD_SLOT_RESERVED_WIN64`), at the offsets Windows
    // code reads.
    unsafe {
        std::arch::asm!(
            "mov qword ptr gs:[0x30], {teb}",
            "mov qword ptr gs:[0x58], {tls}",
            teb = in(reg) teb,
            tls = in(reg) tls_array,
            options(nostack, preserves_flags),
        );
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn set_gs(_teb: usize, _tls_array: usize) {}

/// The calling thread's TEB, 0 if it has none.
pub fn current() -> usize {
    CURRENT.with(Cell::get)
}

/// `GetLastError`: the calling thread's last error (0 without a TEB).
pub fn last_error() -> u32 {
    match current() {
        0 => 0,
        teb => get(teb + offsets::LAST_ERROR),
    }
}

/// `SetLastError`.
pub fn set_last_error(code: u32) {
    if let teb @ 1.. = current() {
        put(teb + offsets::LAST_ERROR, code);
    }
}

// --- TlsAlloc / TlsGetValue -------------------------------------------------

/// `TlsAlloc`: a free slot (`None`: `TLS_OUT_OF_INDEXES`). Every thread's
/// value of it starts at 0.
pub fn tls_alloc() -> Option<u32> {
    let mut process = process();
    if process.slots.is_empty() {
        process.slots = vec![false; TLS_MINIMUM_AVAILABLE + TLS_EXPANSION_SLOTS];
    }
    let slot = process.slots.iter().position(|used| !used)?;
    process.slots[slot] = true;
    drop(process);
    // Windows clears the slot in every thread; ours start cleared, and a
    // slot freed and taken again is cleared by `tls_free` in the threads
    // that wrote it. Clear the calling thread's to be sure.
    let _ = tls_set(slot as u32, 0);
    Some(slot as u32)
}

/// `TlsFree`.
pub fn tls_free(slot: u32) -> bool {
    let mut process = process();
    match process.slots.get_mut(slot as usize) {
        Some(used @ true) => {
            *used = false;
            drop(process);
            let _ = tls_set(slot, 0);
            true
        }
        _ => false,
    }
}

/// Where the calling thread keeps `slot`'s value, made if `create`.
fn slot_address(slot: u32, create: bool) -> Option<usize> {
    let teb = current();
    let slot = slot as usize;
    if teb == 0 || slot >= TLS_MINIMUM_AVAILABLE + TLS_EXPANSION_SLOTS {
        return None;
    }
    if slot < TLS_MINIMUM_AVAILABLE {
        return Some(teb + offsets::TLS_SLOTS + slot * 8);
    }
    let mut expansion: usize = get(teb + offsets::TLS_EXPANSION_SLOTS);
    if expansion == 0 {
        if !create {
            return None;
        }
        expansion = vm::allocate(0, TLS_EXPANSION_SLOTS * 8, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).ok()?;
        put(teb + offsets::TLS_EXPANSION_SLOTS, expansion);
    }
    Some(expansion + (slot - TLS_MINIMUM_AVAILABLE) * 8)
}

/// `TlsGetValue`.
pub fn tls_get(slot: u32) -> usize {
    slot_address(slot, false).map_or(0, get)
}

/// `TlsSetValue`.
pub fn tls_set(slot: u32, value: usize) -> bool {
    match slot_address(slot, value != 0) {
        Some(at) => {
            put(at, value);
            true
        }
        None => value == 0 && current() != 0,
    }
}

// --- threads ----------------------------------------------------------------

/// The calling thread's stack: (base, limit), the base being its top.
pub fn stack_bounds() -> (usize, usize) {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: the calling thread's attributes, filled then destroyed.
        unsafe {
            let mut attr: libc::pthread_attr_t = std::mem::zeroed();
            if libc::pthread_getattr_np(libc::pthread_self(), &mut attr) == 0 {
                let mut addr = std::ptr::null_mut();
                let mut size = 0;
                libc::pthread_attr_getstack(&attr, &mut addr, &mut size);
                libc::pthread_attr_destroy(&mut attr);
                return (addr as usize + size, addr as usize);
            }
        }
        (0, 0)
    }
    #[cfg(target_os = "macos")]
    {
        // SAFETY: the calling thread.
        unsafe {
            let this = libc::pthread_self();
            let top = libc::pthread_get_stackaddr_np(this) as usize;
            let size = libc::pthread_get_stacksize_np(this);
            (top, top - size)
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        (0, 0)
    }
}

/// The entry points (`DllMain`) of loaded DLLs that want to hear of
/// threads starting and ending: (image base, entry), in load order.
static THREAD_ENTRIES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// Has the DLL at `base` told of threads (`DLL_THREAD_ATTACH`/`DETACH`)
/// through `entry`, from now on.
pub fn register_dll_entry(base: usize, entry: usize) {
    let mut entries = THREAD_ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
    if !entries.iter().any(|&(b, _)| b == base) {
        entries.push((base, entry));
    }
}

/// Stops telling the DLL at `base` of threads (`DisableThreadLibraryCalls`,
/// `FreeLibrary`); whether it was told.
pub fn unregister_dll_entry(base: usize) -> bool {
    let mut entries = THREAD_ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
    let before = entries.len();
    entries.retain(|&(b, _)| b != base);
    entries.len() != before
}

/// Calls every registered image's TLS callbacks with `reason`, in
/// registration order (`DLL_THREAD_DETACH` too: Windows keeps load order
/// for thread notifications). For a thread starting or ending, the loaded
/// DLLs' entry points hear of it too: before the TLS callbacks when it
/// starts, after them (last loaded first) when it ends.
///
/// # Safety
/// The callbacks are the title's code: the calling thread must have its
/// TEB installed, and the images must be ready to run.
pub unsafe fn run_tls_callbacks(reason: u32) {
    let entries = match reason {
        DLL_THREAD_ATTACH | DLL_THREAD_DETACH => THREAD_ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        _ => Vec::new(),
    };
    if reason == DLL_THREAD_ATTACH {
        for &(base, entry) in &entries {
            // SAFETY: a loaded DLL's entry point (the caller).
            unsafe { call_entry(entry, base, reason) };
        }
    }
    let modules = process().modules.clone();
    for module in modules.iter().flatten() {
        for &callback in &module.template.callbacks {
            // SAFETY: a TLS callback of a mapped image (the caller).
            let callback: TlsCallback = unsafe { std::mem::transmute(callback) };
            callback(module.base, reason, 0);
        }
    }
    if reason == DLL_THREAD_DETACH {
        for &(base, entry) in entries.iter().rev() {
            // SAFETY: as above.
            unsafe { call_entry(entry, base, reason) };
        }
    }
}

/// Calls a DLL's entry point: `DllMain(base, reason, 0)`.
unsafe fn call_entry(entry: usize, base: usize, reason: u32) -> i32 {
    // SAFETY: the DLL's entry point (the caller).
    let entry: DllEntry = unsafe { std::mem::transmute(entry) };
    // SAFETY: as above.
    unsafe { entry(base, reason, 0) }
}

/// `DllMain`.
type DllEntry = unsafe extern "win64" fn(usize, u32, usize) -> i32;

/// Calls the TLS callbacks of the one image at `module_base` with `reason`
/// (an image loaded, or unloaded, while the title runs).
///
/// # Safety
/// As [`run_tls_callbacks`].
pub unsafe fn run_module_tls_callbacks(module_base: usize, reason: u32) {
    let modules = process().modules.clone();
    for module in modules.iter().flatten().filter(|m| m.base == module_base) {
        for &callback in &module.template.callbacks {
            // SAFETY: a TLS callback of a mapped image (the caller).
            let callback: TlsCallback = unsafe { std::mem::transmute(callback) };
            callback(module.base, reason, 0);
        }
    }
}

/// Gives the calling thread a TEB and installs it: for the thread that
/// runs the title's entry point, or one the title's code reaches us on
/// first. Keep the TEB as long as the thread runs title code.
///
/// # Safety
/// As [`install`].
pub unsafe fn attach() -> Result<Teb, VmError> {
    let (base, limit) = stack_bounds();
    let teb = Teb::new(base, limit)?;
    // SAFETY: the caller keeps the TEB.
    unsafe { install(&teb) };
    Ok(teb)
}

/// Starts a title thread (`CreateThread`): a stack of `stack_size` bytes
/// (0: 1 MiB), its TEB and TLS, `DLL_THREAD_ATTACH` to the images, then
/// `start(parameter)`; when it returns, `DLL_THREAD_DETACH` and the TEB
/// goes. The handle's result is the thread's exit code.
///
/// # Safety
/// `start` is the title's code, called with `parameter` on the new thread.
pub unsafe fn spawn(stack_size: usize, start: usize, parameter: usize) -> std::io::Result<std::thread::JoinHandle<u32>> {
    let stack = if stack_size == 0 { 1 << 20 } else { stack_size.next_multiple_of(vm::GRANULARITY) };
    std::thread::Builder::new().name("title".into()).stack_size(stack).spawn(move || {
        // SAFETY: the TEB lives as long as this closure, which runs all of
        // the thread's title code; `start` is the caller's.
        unsafe {
            let teb = attach().expect("no memory for the title thread's TEB");
            run_tls_callbacks(DLL_THREAD_ATTACH);
            let start: ThreadStart = std::mem::transmute(start);
            let code = start(parameter);
            run_tls_callbacks(DLL_THREAD_DETACH);
            drop(teb);
            code
        }
    })
}

#[cfg(test)]
pub(crate) mod tests;
