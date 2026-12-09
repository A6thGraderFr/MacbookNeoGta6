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

use std::ffi::c_char;
use std::sync::Mutex;

use super::{Table, error, fail, text_a, text_w};
use crate::crt::exports;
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
fn image_base() -> usize {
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
    if is_title(&name) {
        return Some(image_base()).filter(|&b| b != 0);
    }
    if super::is_system_dll(&name) || crate::crt::is_crt_dll(&name) {
        return pseudo_module(&name);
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

// --- LoadLibrary --------------------------------------------------------------------

fn load(name: Option<String>) -> usize {
    let Some(name) = name else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    match find_module(&name) {
        Some(module) => {
            super::set_error(error::SUCCESS);
            module
        }
        None => {
            tracing::debug!("LoadLibrary({name}): not available natively");
            fail(error::MOD_NOT_FOUND, 0)
        }
    }
}

unsafe extern "win64" fn LoadLibraryW(name: *const u16) -> usize {
    // SAFETY: the title's string.
    load(unsafe { text_w(name) })
}

unsafe extern "win64" fn LoadLibraryA(name: *const c_char) -> usize {
    // SAFETY: as above.
    load(unsafe { text_a(name) })
}

unsafe extern "win64" fn LoadLibraryExW(name: *const u16, _file: usize, _flags: u32) -> usize {
    // SAFETY: as above.
    load(unsafe { text_w(name) })
}

unsafe extern "win64" fn LoadLibraryExA(name: *const c_char, _file: usize, _flags: u32) -> usize {
    // SAFETY: as above.
    load(unsafe { text_a(name) })
}

unsafe extern "win64" fn LoadPackagedLibrary(name: *const u16, _reserved: u32) -> usize {
    // SAFETY: as above.
    load(unsafe { text_w(name) })
}

unsafe extern "win64" fn FreeLibrary(_module: usize) -> i32 {
    1
}

unsafe extern "win64" fn DisableThreadLibraryCalls(_module: usize) -> i32 {
    1
}

unsafe extern "win64" fn AddDllDirectory(_directory: *const u16) -> usize {
    1
}

unsafe extern "win64" fn RemoveDllDirectory(_cookie: usize) -> i32 {
    1
}

unsafe extern "win64" fn SetDllDirectoryW(_directory: *const u16) -> i32 {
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
        LoadPackagedLibrary, FreeLibrary, DisableThreadLibraryCalls, AddDllDirectory, RemoveDllDirectory,
        SetDllDirectoryW, SetDefaultDllDirectories, K32GetModuleInformation);
    t.insert("SetDllDirectoryA", SetDllDirectoryW as *const () as usize);
    t.insert("GetModuleInformation", K32GetModuleInformation as *const () as usize);
}
