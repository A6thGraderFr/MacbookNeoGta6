//! Modules: `GetModuleHandle`, `GetModuleFileName`, `GetProcAddress` and
//! `LoadLibrary`.
//!
//! The title's own image is a module, its exports read from its mapped
//! export directory. The system and C runtime DLLs are modules too, though
//! nothing of theirs is mapped: each gets a page with a PE header (code
//! that checks a module's `MZ` finds one), and `GetProcAddress` on it
//! looks the name up in this crate's tables. Any other DLL is not there:
//! `LoadLibrary` fails with `ERROR_MOD_NOT_FOUND`, which titles handle for
//! the optional DLLs they probe for.

use std::cell::Cell;
use std::ffi::c_char;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread::ThreadId;

use mac_loader_pe::ImportSymbol;

use super::{Table, error, fail, text_a, text_w};
use crate::crt::{exports, host_path};
use crate::image::{Image, Placement};
use crate::vm;

/// A DLL's name as Windows compares them: no directory, lower case, with
/// its extension (`.dll` if none).
fn module_name(name: &str) -> String {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name).to_ascii_lowercase();
    // A trailing dot means "no extension".
    match file.strip_suffix('.') {
        Some(bare) => bare.to_string(),
        None if !file.contains('.') => file + ".dll",
        None => file,
    }
}

/// The title's image base (the PEB's), 0 before a title is loaded.
pub(super) fn image_base() -> usize {
    match crate::teb::peb() {
        0 => 0,
        // SAFETY: the process's PEB.
        peb => unsafe { *((peb + crate::teb::offsets::PEB_IMAGE_BASE) as *const usize) },
    }
}

/// Whether `name` is the title's own executable.
fn is_title(name: &str) -> bool {
    let program = crate::crt::program();
    !program.is_empty() && module_name(&program) == name
}

/// The pseudo modules made so far: (name, page).
static PSEUDO: Mutex<Vec<(String, usize)>> = Mutex::new(Vec::new());

/// The page standing for a system or C runtime DLL, made on first use.
fn pseudo_module(name: &str) -> Option<usize> {
    let mut modules = PSEUDO.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, page)) = modules.iter().find(|(n, _)| n == name) {
        return Some(page);
    }
    let page = vm::allocate(0, vm::PAGE, vm::MEM_RESERVE | vm::MEM_COMMIT, vm::PAGE_READWRITE).ok()?;
    // SAFETY: our fresh page: a DOS header pointing at a PE32+ header with
    // no data directories.
    unsafe {
        let at = |offset: usize| (page + offset) as *mut u8;
        at(0).cast::<u16>().write(0x5a4d); // MZ
        at(0x3c).cast::<u32>().write(0x40);
        at(0x40).cast::<u32>().write(0x4550); // PE\0\0
        at(0x44).cast::<u16>().write(0x8664);
        at(0x54).cast::<u16>().write(240); // SizeOfOptionalHeader
        at(0x56).cast::<u16>().write(0x2022); // executable, large-address aware, DLL
        at(0x58).cast::<u16>().write(0x20b); // PE32+
        at(0x58 + 24).cast::<u64>().write(page as u64); // ImageBase
        at(0x58 + 56).cast::<u32>().write(vm::PAGE as u32); // SizeOfImage
    }
    let _ = vm::protect(page, vm::PAGE, vm::PAGE_READONLY);
    modules.push((name.to_string(), page));
    Some(page)
}

/// The pseudo module's DLL name, if `module` is one.
fn pseudo_name(module: usize) -> Option<String> {
    PSEUDO.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|&&(_, page)| page == module).map(|(n, _)| n.clone())
}

/// The module `name` names, if it is there.
fn find_module(name: &str) -> Option<usize> {
    let name = module_name(name);
    own_module(&name).or_else(|| loaded(&name))
}

/// The title itself or a DLL of this crate's (which are never freed), for
/// a [`module_name`].
fn own_module(name: &str) -> Option<usize> {
    if is_title(name) {
        return Some(image_base()).filter(|&b| b != 0);
    }
    if super::is_system_dll(name) || crate::crt::is_crt_dll(name) {
        return pseudo_module(name);
    }
    None
}

fn get_module(name: Option<String>) -> usize {
    let found = match name {
        None => Some(image_base()).filter(|&b| b != 0),
        Some(n) => find_module(&n),
    };
    found.unwrap_or_else(|| fail(error::MOD_NOT_FOUND, 0))
}

unsafe extern "win64" fn GetModuleHandleW(name: *const u16) -> usize {
    // SAFETY: the title's string.
    get_module(unsafe { text_w(name) })
}

unsafe extern "win64" fn GetModuleHandleA(name: *const c_char) -> usize {
    // SAFETY: as above.
    get_module(unsafe { text_a(name) })
}

const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 4;

fn get_module_ex(flags: u32, name: usize, wide: bool, module: *mut usize) -> i32 {
    let found = if flags & GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS != 0 {
        crate::image::image_base_of(name).or_else(|| {
            let pseudo = PSEUDO.lock().unwrap_or_else(|e| e.into_inner());
            pseudo.iter().find(|&&(_, page)| (page..page + vm::PAGE).contains(&name)).map(|&(_, page)| page)
        })
    } else if name == 0 {
        Some(image_base()).filter(|&b| b != 0)
    } else {
        // SAFETY: the title's string.
        let text = unsafe { if wide { text_w(name as *const u16) } else { text_a(name as *const c_char) } };
        text.and_then(|n| find_module(&n))
    };
    if !module.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *module = found.unwrap_or(0) };
    }
    if found.is_some() { 1 } else { fail(error::MOD_NOT_FOUND, 0) }
}

unsafe extern "win64" fn GetModuleHandleExW(flags: u32, name: usize, module: *mut usize) -> i32 {
    get_module_ex(flags, name, true, module)
}

unsafe extern "win64" fn GetModuleHandleExA(flags: u32, name: usize, module: *mut usize) -> i32 {
    get_module_ex(flags, name, false, module)
}

/// The path of `module`, as the title would see it.
fn module_path(module: usize) -> Option<String> {
    if module == 0 || module == image_base() {
        return Some(crate::crt::program());
    }
    if let Some(d) = dlls().iter().find(|d| d.base == module) {
        return Some(d.path.clone());
    }
    pseudo_name(module).map(|n| format!("C:\\Windows\\System32\\{n}"))
}

/// `GetModuleFileName`'s copy: truncated (and still NUL-terminated) when
/// the buffer is short, returning its size with `ERROR_INSUFFICIENT_BUFFER`.
fn file_name_out<T: Copy + Default>(text: &[T], buf: *mut T, size: u32) -> u32 {
    if size == 0 || buf.is_null() {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    let n = text.len().min(size as usize - 1);
    // SAFETY: the caller's buffer of `size` units.
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), buf, n);
        *buf.add(n) = T::default();
    }
    if n < text.len() {
        return fail(error::INSUFFICIENT_BUFFER, size);
    }
    super::set_error(error::SUCCESS);
    n as u32
}

unsafe extern "win64" fn GetModuleFileNameW(module: usize, buf: *mut u16, size: u32) -> u32 {
    let Some(path) = module_path(module) else {
        return fail(error::MOD_NOT_FOUND, 0);
    };
    file_name_out(&path.encode_utf16().collect::<Vec<_>>(), buf, size)
}

unsafe extern "win64" fn GetModuleFileNameA(module: usize, buf: *mut c_char, size: u32) -> u32 {
    let Some(path) = module_path(module) else {
        return fail(error::MOD_NOT_FOUND, 0);
    };
    let bytes: Vec<c_char> = path.bytes().map(|b| b as c_char).collect();
    file_name_out(&bytes, buf, size)
}

// --- exports -----------------------------------------------------------------------

fn read_u16(at: usize) -> u16 {
    // SAFETY: callers read inside a mapped image.
    unsafe { (at as *const u16).read_unaligned() }
}

fn read_u32(at: usize) -> u32 {
    // SAFETY: as above.
    unsafe { (at as *const u32).read_unaligned() }
}

/// What a name or ordinal is exported as from a mapped PE32+ image, a
/// forwarder (`DLL.Function`) followed through this crate's tables.
fn image_export(base: usize, name: Option<&[u8]>, ordinal: u16) -> Option<usize> {
    if read_u16(base) != 0x5a4d {
        return None;
    }
    let nt = base + read_u32(base + 0x3c) as usize;
    let optional = nt + 24;
    if read_u32(nt) != 0x4550 || read_u16(optional) != 0x20b || read_u32(optional + 108) == 0 {
        return None;
    }
    let (rva, size) = (read_u32(optional + 112) as usize, read_u32(optional + 116) as usize);
    if rva == 0 {
        return None;
    }
    let dir = base + rva;
    let (ordinal_base, functions) = (read_u32(dir + 16), read_u32(dir + 20) as usize);
    let (names, functions_at) = (read_u32(dir + 24) as usize, base + read_u32(dir + 28) as usize);
    let (names_at, ordinals_at) = (base + read_u32(dir + 32) as usize, base + read_u32(dir + 36) as usize);
    let index = match name {
        Some(wanted) => {
            // The name table is sorted: a binary search.
            let name_of = |i: usize| {
                let at = base + read_u32(names_at + i * 4) as usize;
                // SAFETY: a NUL-terminated name in the image.
                unsafe { std::ffi::CStr::from_ptr(at as *const c_char) }.to_bytes()
            };
            let (mut lo, mut hi) = (0, names);
            loop {
                if lo >= hi {
                    return None;
                }
                let mid = (lo + hi) / 2;
                match name_of(mid).cmp(wanted) {
                    std::cmp::Ordering::Equal => break read_u16(ordinals_at + mid * 2) as usize,
                    std::cmp::Ordering::Less => lo = mid + 1,
                    std::cmp::Ordering::Greater => hi = mid,
                }
            }
        }
        None => (u32::from(ordinal)).checked_sub(ordinal_base)? as usize,
    };
    if index >= functions {
        return None;
    }
    let function = read_u32(functions_at + index * 4) as usize;
    if function == 0 {
        return None;
    }
    if (rva..rva + size).contains(&function) {
        // SAFETY: a NUL-terminated forwarder string in the image.
        let forward = unsafe { std::ffi::CStr::from_ptr((base + function) as *const c_char) }.to_string_lossy();
        let (dll, symbol) = forward.split_once('.')?;
        return builtin(&module_name(dll), symbol);
    }
    Some(base + function)
}

/// A function of this crate's, as a DLL of `dll`'s name exports it.
fn builtin(dll: &str, name: &str) -> Option<usize> {
    if crate::crt::is_crt_dll(dll) {
        crate::crt::resolve(name).or_else(|| super::resolve(name))
    } else if super::is_system_dll(dll) {
        super::resolve(name).or_else(|| crate::crt::resolve(name))
    } else {
        None
    }
}

unsafe extern "win64" fn GetProcAddress(module: usize, name: *const c_char) -> usize {
    let by_ordinal = (name as usize) < 0x1_0000;
    // SAFETY: the title's name, when it is not an ordinal.
    let text = if by_ordinal { None } else { Some(unsafe { std::ffi::CStr::from_ptr(name) }) };
    let found = match pseudo_name(module) {
        Some(dll) => text.and_then(|t| builtin(&dll, &t.to_string_lossy())),
        None if module == 0 || module == image_base() || crate::image::image_base_of(module) == Some(module) => {
            let base = if module == 0 { image_base() } else { module };
            image_export(base, text.map(|t| t.to_bytes()), name as usize as u16)
        }
        None => return fail(error::MOD_NOT_FOUND, 0),
    };
    found.unwrap_or_else(|| fail(error::PROC_NOT_FOUND, 0))
}

// --- DLLs ----------------------------------------------------------------------------

/// A DLL loaded from a file.
struct Dll {
    /// Its name as modules are compared ([`module_name`]).
    name: String,
    /// Its path, as the title sees it (`GetModuleFileName`).
    path: String,
    image: Option<Image>,
    base: usize,
    entry: Option<usize>,
    refs: usize,
    /// `DllMain(DLL_PROCESS_ATTACH)` has run (and not failed).
    attached: bool,
    /// Its `DllMain` returned FALSE.
    failed: bool,
    /// Told of threads (not after `DisableThreadLibraryCalls`).
    thread_calls: bool,
    /// Its static TLS is registered.
    tls: bool,
    /// The modules its imports loaded, released with it.
    deps: Vec<usize>,
    /// Loaded for its resources only (`LOAD_LIBRARY_AS_DATAFILE`): no
    /// imports, no `DllMain`, and not a module to `GetModuleHandle`.
    data: bool,
}

static DLLS: Mutex<Vec<Dll>> = Mutex::new(Vec::new());

fn dlls() -> MutexGuard<'static, Vec<Dll>> {
    DLLS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The loaded DLL `name` names, if any.
fn loaded(name: &str) -> Option<usize> {
    dlls().iter().find(|d| !d.data && d.name == name).map(|d| d.base)
}

/// Where DLLs are looked for, before the current directory: the program's
/// directory first ([`add_dll_directory`]), then `AddDllDirectory`'s.
static SEARCH: Mutex<Vec<Option<PathBuf>>> = Mutex::new(Vec::new());
/// `SetDllDirectory`'s directory.
static DLL_DIRECTORY: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Adds a host directory to look for DLLs in (the program's own, first).
pub fn add_dll_directory(dir: impl Into<PathBuf>) {
    SEARCH.lock().unwrap_or_else(|e| e.into_inner()).push(Some(dir.into()));
}

/// The loader lock: one thread loads or frees at a time, and may again
/// from inside a `DllMain` (it is recursive, as Windows' is).
struct Loader {
    owner: Mutex<(Option<ThreadId>, usize)>,
    free: Condvar,
}

static LOADER: Loader = Loader { owner: Mutex::new((None, 0)), free: Condvar::new() };

struct LoaderGuard;

fn loader_lock() -> LoaderGuard {
    let me = std::thread::current().id();
    let mut owner = LOADER.owner.lock().unwrap_or_else(|e| e.into_inner());
    while owner.0.is_some_and(|t| t != me) {
        owner = LOADER.free.wait(owner).unwrap_or_else(|e| e.into_inner());
    }
    *owner = (Some(me), owner.1 + 1);
    LoaderGuard
}

impl Drop for LoaderGuard {
    fn drop(&mut self) {
        let mut owner = LOADER.owner.lock().unwrap_or_else(|e| e.into_inner());
        owner.1 -= 1;
        if owner.1 == 0 {
            owner.0 = None;
            LOADER.free.notify_one();
        }
    }
}

thread_local! {
    /// How deep the calling thread is in mapping images (binding their
    /// imports): DLLs it loads meanwhile start once the outermost is done.
    static MAPPING: Cell<usize> = const { Cell::new(0) };
}

/// A DLL's file name as given, with `.dll` if it has no extension (and
/// none if it ends in a dot).
fn file_part(name: &str) -> String {
    if let Some(bare) = name.strip_suffix('.') {
        return bare.to_string();
    }
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    if file.contains('.') { name.to_string() } else { format!("{name}.dll") }
}

/// `file` in host directory `dir`, its case ignored as Windows' file
/// systems ignore it.
fn find_in(dir: &Path, file: &str) -> Option<PathBuf> {
    let exact = dir.join(file);
    if exact.is_file() {
        return Some(exact);
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(file))
        .map(|e| e.path())
        .filter(|p| p.is_file())
}

/// The DLL file `name` names on the host: a path as given, or a name
/// looked for in the program's directory, the DLL directories, then the
/// current directory.
fn find_file(name: &str) -> Option<PathBuf> {
    let file = file_part(name);
    if file.contains(['\\', '/', ':']) {
        return Some(host_path(&file)).filter(|p| p.is_file());
    }
    let mut dirs: Vec<PathBuf> = SEARCH.lock().unwrap_or_else(|e| e.into_inner()).iter().flatten().cloned().collect();
    dirs.extend(DLL_DIRECTORY.lock().unwrap_or_else(|e| e.into_inner()).clone());
    dirs.push(PathBuf::from("."));
    dirs.iter().find_map(|dir| find_in(dir, &file))
}

/// The path the title sees for a DLL `name` found at `host`.
fn title_path(name: &str, host: &Path) -> String {
    let file = file_part(name);
    if file.contains(['\\', '/', ':']) {
        return file.replace('/', "\\");
    }
    let found = host.file_name().map_or(file, |f| f.to_string_lossy().into_owned());
    match crate::crt::program().rsplit_once(['\\', '/']) {
        Some((dir, _)) => format!("{dir}\\{found}"),
        None => found,
    }
}

/// What an import that nothing provides is bound to in a DLL loaded for
/// its resources (none of its code runs).
extern "win64" fn unbound() -> ! {
    eprintln!("mac-loader-native: a function was called that nothing provides");
    std::process::abort()
}

/// What `symbol` is exported as from the module at `base`.
fn export_of(base: usize, symbol: &ImportSymbol) -> Option<usize> {
    if let Some(dll) = pseudo_name(base) {
        return match symbol {
            ImportSymbol::Name { name, .. } => builtin(&dll, name),
            ImportSymbol::Ordinal(_) => None,
        };
    }
    match symbol {
        ImportSymbol::Name { name, .. } => image_export(base, Some(name.as_bytes()), 0),
        ImportSymbol::Ordinal(ordinal) => image_export(base, None, *ordinal),
    }
}

/// Maps the DLL `name` and, first, every DLL its imports name; nothing of
/// it runs. A DLL already loaded gains a reference.
fn load_locked(name: &str, data: bool) -> Result<usize, u32> {
    let lname = module_name(name);
    if !data {
        if let Some(module) = own_module(&lname) {
            return Ok(module);
        }
        let mut list = dlls();
        if let Some(d) = list.iter_mut().find(|d| !d.data && d.name == lname) {
            d.refs += 1;
            return Ok(d.base);
        }
    }
    let host = find_file(name).ok_or(error::MOD_NOT_FOUND)?;
    let bytes = std::fs::read(&host).map_err(|_| error::MOD_NOT_FOUND)?;
    let mut deps: Vec<(String, Option<usize>)> = Vec::new();
    let mut missing = Vec::new();
    let mut missing_dll = false;
    let mut bind = |dll: &str, symbol: &ImportSymbol| -> usize {
        if data {
            return unbound as *const () as usize;
        }
        if let Some(address) = crate::crt::bind(dll, symbol).or_else(|| super::bind(dll, symbol)) {
            return address;
        }
        let key = module_name(dll);
        let base = match deps.iter().find(|(n, _)| *n == key) {
            Some(&(_, base)) => base,
            None => {
                let base = load_locked(dll, false).ok();
                deps.push((key, base));
                base
            }
        };
        match base.and_then(|b| export_of(b, symbol)) {
            Some(address) => address,
            None => {
                missing_dll |= base.is_none();
                missing.push(format!("{dll}!{symbol}"));
                unbound as *const () as usize
            }
        }
    };
    MAPPING.with(|m| m.set(m.get() + 1));
    let mapped = Image::map(&bytes, Placement::Preferred, &mut bind);
    MAPPING.with(|m| m.set(m.get() - 1));
    let deps: Vec<usize> = deps.into_iter().filter_map(|(_, b)| b).collect();
    let release = |deps: &[usize]| {
        for &d in deps.iter().rev() {
            free_locked(d);
        }
    };
    let image = match mapped {
        Ok(image) => image,
        Err(e) => {
            tracing::warn!("LoadLibrary({name}): {} is not a DLL that can be mapped: {e}", host.display());
            release(&deps);
            return Err(193); // ERROR_BAD_EXE_FORMAT
        }
    };
    if !missing.is_empty() {
        tracing::warn!("LoadLibrary({name}): imports nothing provides: {}", missing.join(", "));
        // SAFETY: nothing of the image ran or is referenced.
        unsafe { image.unmap() };
        release(&deps);
        return Err(if missing_dll { error::MOD_NOT_FOUND } else { error::PROC_NOT_FOUND });
    }
    let base = image.base();
    let mut tls = false;
    if !data
        && crate::teb::peb() != 0
        && let Some(template) = image.tls()
    {
        crate::teb::register_tls(base, &template);
        tls = true;
    }
    dlls().push(Dll {
        name: lname,
        path: title_path(name, &host),
        entry: if data { None } else { image.entry() },
        image: Some(image),
        base,
        refs: 1,
        attached: false,
        failed: false,
        thread_calls: true,
        tls,
        deps,
        data,
    });
    Ok(base)
}

/// Runs `DllMain(DLL_PROCESS_ATTACH)` of every loaded DLL that has not
/// had it, in load order (a DLL's imports before it); `at_start` for the
/// ones the program's imports loaded, as the process starts. Fails, with
/// `ERROR_DLL_INIT_FAILED`, at the first that returns FALSE.
fn attach_pending(at_start: bool) -> Result<(), u32> {
    loop {
        let next = {
            let mut list = dlls();
            let next = list.iter_mut().find(|d| !d.data && !d.attached && !d.failed);
            next.map(|d| {
                d.attached = true;
                (d.base, d.entry)
            })
        };
        let Some((base, entry)) = next else { return Ok(()) };
        if !at_start {
            // SAFETY: the image is mapped and bound; the thread runs title code.
            unsafe { crate::teb::run_module_tls_callbacks(base, crate::teb::DLL_PROCESS_ATTACH) };
        }
        let Some(entry) = entry else { continue };
        // SAFETY: the DLL's entry point. Its reserved argument is non-null
        // for a DLL the program's imports loaded, as on Windows.
        let main: DllMain = unsafe { std::mem::transmute(entry) };
        // SAFETY: as above.
        if unsafe { main(base, crate::teb::DLL_PROCESS_ATTACH, usize::from(at_start)) } == 0 {
            tracing::warn!("a DLL's DllMain failed DLL_PROCESS_ATTACH");
            // SAFETY: as above: Windows tells it to undo what it did.
            unsafe { main(base, crate::teb::DLL_PROCESS_DETACH, 0) };
            if let Some(d) = dlls().iter_mut().find(|d| d.base == base) {
                d.attached = false;
                d.failed = true;
            }
            return Err(error::DLL_INIT_FAILED);
        }
        if dlls().iter().any(|d| d.base == base && d.thread_calls) {
            crate::teb::register_dll_entry(base, entry);
        }
    }
}

/// `DllMain`.
type DllMain = unsafe extern "win64" fn(usize, u32, usize) -> i32;

/// Loads the DLL `name` and starts it (and the DLLs it needs), as
/// `LoadLibrary` does; its base.
fn load_dll(name: &str, data: bool) -> Result<usize, u32> {
    let _lock = loader_lock();
    let base = load_locked(name, data)?;
    if !data
        && MAPPING.with(Cell::get) == 0
        && crate::teb::peb() != 0
        && crate::teb::current() != 0
        && let Err(e) = attach_pending(false)
    {
        let _ = free_locked(base);
        return Err(e);
    }
    Ok(base)
}

/// Drops a reference to the loaded DLL at `base`; at the last, tells it
/// (`DLL_PROCESS_DETACH`), unmaps it and releases what it loaded. False if
/// `base` is no DLL loaded from a file.
fn free_locked(base: usize) -> bool {
    let last = {
        let mut list = dlls();
        let Some(d) = list.iter_mut().find(|d| d.base == base) else { return false };
        d.refs -= 1;
        (d.refs == 0).then_some((d.attached, d.entry, d.tls))
    };
    let Some((attached, entry, tls)) = last else { return true };
    if attached {
        crate::teb::unregister_dll_entry(base);
        if let Some(entry) = entry {
            // SAFETY: the DLL's entry point; it is still mapped.
            let main: DllMain = unsafe { std::mem::transmute(entry) };
            // SAFETY: as above.
            unsafe { main(base, crate::teb::DLL_PROCESS_DETACH, 0) };
        }
        // SAFETY: as above.
        unsafe { crate::teb::run_module_tls_callbacks(base, crate::teb::DLL_PROCESS_DETACH) };
    }
    if tls {
        crate::teb::unregister_tls(base);
    }
    let dll = {
        let mut list = dlls();
        let i = list.iter().position(|d| d.base == base && d.refs == 0);
        i.map(|i| list.remove(i))
    };
    if let Some(mut dll) = dll {
        if let Some(image) = dll.image.take() {
            // SAFETY: its last reference is gone and it has been told.
            unsafe { image.unmap() };
        }
        for &d in dll.deps.iter().rev() {
            free_locked(d);
        }
    }
    true
}

/// Binds an import of the program's from a DLL of its own (one not this
/// crate's): loads it from the program's directory, or the current one.
pub fn bind_dll(dll: &str, symbol: &ImportSymbol) -> Option<usize> {
    let _lock = loader_lock();
    let base = match loaded(&module_name(dll)) {
        Some(base) => base,
        None => {
            MAPPING.with(|m| m.set(m.get() + 1));
            let base = load_locked(dll, false);
            MAPPING.with(|m| m.set(m.get() - 1));
            base.ok()?
        }
    };
    export_of(base, symbol)
}

/// Registers the static TLS of the DLLs the program's imports loaded, after
/// the program's own (which keeps index 0, as on Windows).
pub(crate) fn register_dll_tls() {
    let pending: Vec<(usize, crate::image::TlsTemplate)> = {
        let mut list = dlls();
        list.iter_mut()
            .filter(|d| !d.data && !d.tls)
            .filter_map(|d| {
                let template = d.image.as_ref()?.tls()?;
                d.tls = true;
                Some((d.base, template))
            })
            .collect()
    };
    for (base, template) in pending {
        crate::teb::register_tls(base, &template);
    }
}

/// Starts the DLLs the program's imports loaded (`DllMain` with
/// `DLL_PROCESS_ATTACH`), on its main thread before its own code; false if
/// one failed, which ends the process on Windows.
pub(crate) fn attach_dlls() -> bool {
    let _lock = loader_lock();
    attach_pending(true).is_ok()
}

/// Tells every started DLL the process is ending (`DLL_PROCESS_DETACH`,
/// last loaded first), as `ExitProcess` does.
pub(crate) fn detach_dlls() {
    let _lock = loader_lock();
    let started: Vec<(usize, Option<usize>)> = {
        let mut list = dlls();
        list.iter_mut()
            .filter(|d| d.attached)
            .map(|d| {
                d.attached = false;
                (d.base, d.entry)
            })
            .collect()
    };
    for (base, entry) in started.into_iter().rev() {
        crate::teb::unregister_dll_entry(base);
        if let Some(entry) = entry {
            // SAFETY: the DLL's entry point; the process is ending.
            let main: DllMain = unsafe { std::mem::transmute(entry) };
            // SAFETY: as above.
            unsafe { main(base, crate::teb::DLL_PROCESS_DETACH, 1) };
        }
    }
}

// --- LoadLibrary --------------------------------------------------------------------

const DONT_RESOLVE_DLL_REFERENCES: u32 = 0x1;
const LOAD_LIBRARY_AS_DATAFILE: u32 = 0x2;
const LOAD_LIBRARY_AS_IMAGE_RESOURCE: u32 = 0x20;
const LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE: u32 = 0x40;

fn load(name: Option<String>, flags: u32) -> usize {
    let Some(name) = name else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    let data = flags & (LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE | LOAD_LIBRARY_AS_IMAGE_RESOURCE) != 0;
    let _ = DONT_RESOLVE_DLL_REFERENCES;
    match load_dll(&name, data) {
        Ok(module) => {
            super::set_error(error::SUCCESS);
            // A module loaded for its resources has its low bits set.
            match (data, flags & LOAD_LIBRARY_AS_IMAGE_RESOURCE != 0) {
                (false, _) => module,
                (true, true) => module | 2,
                (true, false) => module | 1,
            }
        }
        Err(e) => {
            tracing::debug!("LoadLibrary({name}): error {e}");
            fail(e, 0)
        }
    }
}

unsafe extern "win64" fn LoadLibraryW(name: *const u16) -> usize {
    // SAFETY: the title's string.
    load(unsafe { text_w(name) }, 0)
}

unsafe extern "win64" fn LoadLibraryA(name: *const c_char) -> usize {
    // SAFETY: as above.
    load(unsafe { text_a(name) }, 0)
}

unsafe extern "win64" fn LoadLibraryExW(name: *const u16, _file: usize, flags: u32) -> usize {
    // SAFETY: as above.
    load(unsafe { text_w(name) }, flags)
}

unsafe extern "win64" fn LoadLibraryExA(name: *const c_char, _file: usize, flags: u32) -> usize {
    // SAFETY: as above.
    load(unsafe { text_a(name) }, flags)
}

unsafe extern "win64" fn LoadPackagedLibrary(name: *const u16, _reserved: u32) -> usize {
    // SAFETY: as above.
    load(unsafe { text_w(name) }, 0)
}

unsafe extern "win64" fn FreeLibrary(module: usize) -> i32 {
    let _lock = loader_lock();
    let base = module & !3;
    if free_locked(base) || pseudo_name(base).is_some() || base == image_base() {
        1
    } else {
        fail(error::INVALID_HANDLE, 0)
    }
}

unsafe extern "win64" fn FreeLibraryAndExitThread(module: usize, code: u32) -> ! {
    // SAFETY: as FreeLibrary.
    unsafe { FreeLibrary(module) };
    let exit = super::resolve("ExitThread").expect("kernel32 has ExitThread");
    // SAFETY: our own ExitThread.
    let exit: unsafe extern "win64" fn(u32) -> ! = unsafe { std::mem::transmute(exit) };
    // SAFETY: as above.
    unsafe { exit(code) }
}

unsafe extern "win64" fn DisableThreadLibraryCalls(module: usize) -> i32 {
    match dlls().iter_mut().find(|d| d.base == module) {
        Some(d) => d.thread_calls = false,
        None if pseudo_name(module).is_some() || module == image_base() => return 1,
        None => return fail(error::INVALID_HANDLE, 0),
    }
    crate::teb::unregister_dll_entry(module);
    1
}

unsafe extern "win64" fn AddDllDirectory(directory: *const u16) -> usize {
    // SAFETY: the title's string.
    let Some(dir) = (unsafe { text_w(directory) }) else { return fail(error::INVALID_PARAMETER, 0) };
    let mut search = SEARCH.lock().unwrap_or_else(|e| e.into_inner());
    search.push(Some(host_path(&dir)));
    search.len()
}

unsafe extern "win64" fn RemoveDllDirectory(cookie: usize) -> i32 {
    let mut search = SEARCH.lock().unwrap_or_else(|e| e.into_inner());
    match cookie.checked_sub(1).and_then(|i| search.get_mut(i)) {
        Some(slot @ Some(_)) => {
            *slot = None;
            1
        }
        _ => fail(error::INVALID_PARAMETER, 0),
    }
}

unsafe extern "win64" fn SetDllDirectoryW(directory: *const u16) -> i32 {
    // SAFETY: the title's string, if any.
    let dir = unsafe { text_w(directory) }.filter(|d| !d.is_empty());
    *DLL_DIRECTORY.lock().unwrap_or_else(|e| e.into_inner()) = dir.map(|d| host_path(&d));
    1
}

unsafe extern "win64" fn SetDllDirectoryA(directory: *const c_char) -> i32 {
    // SAFETY: as above.
    let dir = unsafe { text_a(directory) }.filter(|d| !d.is_empty());
    *DLL_DIRECTORY.lock().unwrap_or_else(|e| e.into_inner()) = dir.map(|d| host_path(&d));
    1
}

unsafe extern "win64" fn SetDefaultDllDirectories(_flags: u32) -> i32 {
    1
}

/// `MODULEINFO`: base, size, entry point.
unsafe extern "win64" fn K32GetModuleInformation(_process: usize, module: usize, info: *mut usize, size: u32) -> i32 {
    if size < 24 {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    let base = if module == 0 { image_base() } else { module };
    if read_u16(base) != 0x5a4d {
        return fail(error::INVALID_HANDLE, 0);
    }
    let optional = base + read_u32(base + 0x3c) as usize + 24;
    let entry = match read_u32(optional + 16) {
        0 => 0,
        rva => base + rva as usize,
    };
    // SAFETY: the caller's structure.
    unsafe {
        *info = base;
        *info.add(1) = read_u32(optional + 56) as usize;
        *info.add(2) = entry;
    }
    1
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: GetModuleHandleW, GetModuleHandleA, GetModuleHandleExW, GetModuleHandleExA, GetModuleFileNameW,
        GetModuleFileNameA, GetProcAddress, LoadLibraryW, LoadLibraryA, LoadLibraryExW, LoadLibraryExA,
        LoadPackagedLibrary, FreeLibrary, FreeLibraryAndExitThread, DisableThreadLibraryCalls, AddDllDirectory,
        RemoveDllDirectory, SetDllDirectoryW, SetDllDirectoryA, SetDefaultDllDirectories, K32GetModuleInformation);
    t.insert("GetModuleInformation", K32GetModuleInformation as *const () as usize);
}
