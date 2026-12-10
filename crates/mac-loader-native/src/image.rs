//! Maps a PE32+ image the way the Windows loader does, without Windows.
//!
//! [`Image::map`] reserves the image's range (its preferred base when it is
//! free, anywhere else when the image can be relocated), copies its headers
//! and sections in, applies its base relocations, binds every import
//! through the caller (the title's imports go to Mac-Loader's runtime, which
//! decides what each one is), gives each section its protection and
//! registers its function table for exception dispatch.
//!
//! Nothing of the image runs here: the caller runs TLS callbacks and the
//! entry point once the process around the image (threads, TEBs, Mac-Loader's
//! runtime) is ready, as `mac-loader-loader` does on Windows. Unlike the Windows
//! path, nothing needs patching: the image is mapped as what it is (an
//! executable), so its static TLS takes index 0 as an exe's does, and the
//! title's `gs:[0x58]` loads read the right slot as they are.
//!
//! The image is copied, not mapped from its file: its sections are laid
//! out at 512-byte file alignment, which `mmap` cannot place at their
//! 4 KiB-aligned addresses. Its pages are private memory, as the pages of
//! an image the Windows loader had to relocate are.

use std::sync::{RwLock, RwLockReadGuard};

use mac_loader_pe::layout::{self, dir};
use mac_loader_pe::{ImageInfo, ImportSymbol, PeError};

use crate::vm::{self, Kind, PAGE, VmError};

const SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const SCN_MEM_READ: u32 = 0x4000_0000;
const SCN_MEM_WRITE: u32 = 0x8000_0000;

const REL_ABSOLUTE: u16 = 0;
const REL_HIGHLOW: u16 = 3;
const REL_DIR64: u16 = 10;

/// `IMAGE_TLS_DIRECTORY64` field offsets.
const TLS_START: usize = 0;
const TLS_END: usize = 8;
const TLS_INDEX: usize = 16;
const TLS_ZERO_FILL: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error(transparent)]
    Pe(#[from] PeError),
    #[error("cannot map the image: {0}")]
    Vm(#[from] VmError),
    #[error("the image's preferred base {0:#x} is taken and it has no relocations")]
    Fixed(u64),
    #[error("base relocation of type {0} at RVA {1:#x} is not supported")]
    Relocation(u16, u32),
    #[error("the image is malformed: {0}")]
    Malformed(&'static str),
}

/// Where to map an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// At its preferred base if free, else anywhere (if relocatable).
    Preferred,
    /// At this address (a multiple of 64 KiB), or fail.
    At(usize),
    /// Where there is room.
    Anywhere,
}

/// An export, as `GetProcAddress` finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Export {
    Address(usize),
    /// Forwarded to another DLL: `"dll.name"` or `"dll.#ordinal"`.
    Forward(String),
}

/// One entry of an image's function table (`RUNTIME_FUNCTION`): RVAs.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeFunction {
    pub begin: u32,
    pub end: u32,
    pub unwind_info: u32,
}

/// An image's static TLS, as its TLS directory gives it (addresses
/// relocated).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsTemplate {
    /// The initial data of every thread's block.
    pub start: usize,
    pub end: usize,
    /// Zeros after the data.
    pub zero_fill: usize,
    /// Where the image keeps its TLS index (`_tls_index`).
    pub index_slot: usize,
    /// TLS callbacks, in call order.
    pub callbacks: Vec<usize>,
}

impl TlsTemplate {
    /// The size of each thread's block.
    pub fn size(&self) -> usize {
        self.end - self.start + self.zero_fill
    }
}

/// A mapped image. It stays mapped until [`Image::unmap`]: the title's
/// images live as long as the process.
#[derive(Debug)]
pub struct Image {
    base: usize,
    size: usize,
    info: ImageInfo,
}

/// Each image's range and function table, for exception dispatch.
#[derive(Debug, Clone, Copy)]
struct Registered {
    base: usize,
    size: usize,
    functions: usize,
    count: usize,
}

static REGISTERED: RwLock<Vec<Registered>> = RwLock::new(Vec::new());

fn registered() -> RwLockReadGuard<'static, Vec<Registered>> {
    REGISTERED.read().unwrap_or_else(|e| e.into_inner())
}

/// The function-table entry covering `pc` in a mapped image, and that
/// image's base (`RtlLookupFunctionEntry`). `None` for a leaf function
/// (which has none) or an address in no image.
pub fn lookup_function(pc: usize) -> Option<(usize, RuntimeFunction)> {
    // SAFETY: the entry is in a mapped image's table.
    lookup_function_entry(pc).map(|(base, f)| (base, unsafe { *f }))
}

/// As [`lookup_function`], with the entry's address in the image's table
/// (`DISPATCHER_CONTEXT::FunctionEntry`): valid while the image is mapped.
pub fn lookup_function_entry(pc: usize) -> Option<(usize, *const RuntimeFunction)> {
    let images = registered();
    let image = images.iter().find(|r| pc >= r.base && pc < r.base + r.size)?;
    // SAFETY: the table lies in the mapped image, which stays mapped while
    // registered.
    let table = unsafe { std::slice::from_raw_parts(image.functions as *const RuntimeFunction, image.count) };
    let rva = u32::try_from(pc - image.base).ok()?;
    let i = table.partition_point(|f| f.end <= rva);
    table.get(i).filter(|f| f.begin <= rva).map(|f| (image.base, f as *const RuntimeFunction))
}

/// The base of the mapped image holding `pc` (`RtlPcToFileHeader`).
pub fn image_base_of(pc: usize) -> Option<usize> {
    registered().iter().find(|r| pc >= r.base && pc < r.base + r.size).map(|r| r.base)
}

fn read_u32(at: usize) -> u32 {
    // SAFETY: callers read inside a mapped image.
    unsafe { (at as *const u32).read_unaligned() }
}

fn read_u64(at: usize) -> u64 {
    // SAFETY: callers read inside a mapped image.
    unsafe { (at as *const u64).read_unaligned() }
}

/// `IMAGE_FILE_RELOCS_STRIPPED`: the image must be at its preferred base.
const FILE_RELOCS_STRIPPED: u16 = 0x0001;

/// Whether the image may be mapped away from its preferred base: it has
/// base relocations, or it has none because nothing in it holds an
/// address (a small DLL of position-independent code, which lld-link
/// gives no `.reloc` section) and its header does not say they were
/// stripped. Windows moves both kinds.
fn relocatable(info: &ImageInfo) -> bool {
    info.has_relocations || info.characteristics & FILE_RELOCS_STRIPPED == 0
}

/// The protection Windows gives a section of these characteristics
/// (write-copy treated as read-write: the pages are private already).
pub fn section_protection(characteristics: u32) -> u32 {
    let x = characteristics & SCN_MEM_EXECUTE != 0;
    let r = characteristics & SCN_MEM_READ != 0;
    let w = characteristics & SCN_MEM_WRITE != 0;
    match (x, r, w) {
        (true, _, true) => vm::PAGE_EXECUTE_READWRITE,
        (true, _, false) => vm::PAGE_EXECUTE_READ,
        (false, _, true) => vm::PAGE_READWRITE,
        (false, true, false) => vm::PAGE_READONLY,
        (false, false, false) => vm::PAGE_NOACCESS,
    }
}

impl Image {
    /// Maps the image in `bytes` (a whole PE32+ file) and binds its imports
    /// (delay-loaded ones too, at once): `bind` gives the address for each
    /// `dll!symbol` as the image names them (the caller supplies a stub for
    /// what nothing implements).
    pub fn map(
        bytes: &[u8],
        placement: Placement,
        bind: &mut dyn FnMut(&str, &ImportSymbol) -> usize,
    ) -> Result<Image, ImageError> {
        let info = ImageInfo::parse(bytes)?;
        let size = (info.size_of_image as usize).next_multiple_of(PAGE);
        let headers = layout::optional_header_offset(bytes)
            .and_then(|o| layout::read_u32(bytes, o + layout::OPT_SIZE_OF_HEADERS))
            .ok_or(ImageError::Malformed("no optional header"))? as usize;
        if size == 0 || headers > size || headers > bytes.len() {
            return Err(ImageError::Malformed("bad sizes"));
        }

        let base = reserve(&info, size, placement)?;
        let image = Image { base, size, info };
        if let Err(e) = image.load(bytes, headers, bind) {
            let _ = vm::drop_view(base, false);
            return Err(e);
        }
        image.register();
        Ok(image)
    }

    fn load(
        &self,
        bytes: &[u8],
        headers: usize,
        bind: &mut dyn FnMut(&str, &ImportSymbol) -> usize,
    ) -> Result<(), ImageError> {
        let base = self.base;
        // SAFETY: the image's range is ours, mapped read-write; every copy
        // stays inside it (checked against the image's size).
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), base as *mut u8, headers);
            for s in &self.info.sections {
                let len = if s.virtual_size != 0 { s.file_size.min(s.virtual_size) } else { s.file_size } as usize;
                let from = s.file_offset as usize;
                let to = s.rva as usize;
                if len == 0 {
                    continue;
                }
                if from.checked_add(len).is_none_or(|end| end > bytes.len())
                    || to.checked_add(len).is_none_or(|end| end > self.size)
                {
                    return Err(ImageError::Malformed("a section lies outside the file or image"));
                }
                std::ptr::copy_nonoverlapping(bytes.as_ptr().add(from), (base + to) as *mut u8, len);
            }
        }

        let delta = (base as u64).wrapping_sub(self.info.image_base);
        if delta != 0 {
            self.relocate(bytes, delta)?;
            // The headers say where the image is, as the loader leaves them.
            if let Some(o) = layout::optional_header_offset(bytes) {
                // SAFETY: the copied headers.
                unsafe { ((base + o + layout::OPT_IMAGE_BASE) as *mut u64).write_unaligned(base as u64) };
            }
        }

        for module in self.info.imports.iter().chain(&self.info.delay_imports) {
            for entry in &module.entries {
                let address = bind(&module.dll, &entry.symbol);
                let slot = entry.iat_slot_rva as usize;
                if slot + 8 > self.size {
                    return Err(ImageError::Malformed("an import slot lies outside the image"));
                }
                // SAFETY: inside the image, still read-write.
                unsafe { ((base + slot) as *mut u64).write_unaligned(address as u64) };
            }
        }

        vm::set_image_protection(base, headers.max(1), vm::PAGE_READONLY)?;
        for s in &self.info.sections {
            let len = (s.virtual_size.max(s.file_size) as usize).next_multiple_of(PAGE);
            if len == 0 {
                continue;
            }
            let len = len.min(self.size - s.rva as usize);
            vm::set_image_protection(base + s.rva as usize, len, section_protection(s.characteristics))?;
        }
        Ok(())
    }

    /// Applies the image's base relocations for a move of `delta`.
    fn relocate(&self, bytes: &[u8], delta: u64) -> Result<(), ImageError> {
        let Some((rva, len)) = directory(bytes, dir::BASERELOC) else {
            // Nothing in it holds an address: it moves as it is.
            return if relocatable(&self.info) { Ok(()) } else { Err(ImageError::Fixed(self.info.image_base)) };
        };
        let (start, end) = (self.base + rva as usize, self.base + rva as usize + len as usize);
        if rva as usize + len as usize > self.size {
            return Err(ImageError::Malformed("relocations lie outside the image"));
        }
        let mut block = start;
        while block + 8 <= end {
            let page = read_u32(block);
            let block_len = read_u32(block + 4) as usize;
            if block_len < 8 || block + block_len > end {
                break;
            }
            for entry in (block + 8..block + block_len).step_by(2) {
                // SAFETY: inside the relocation table, checked above.
                let e = unsafe { (entry as *const u16).read_unaligned() };
                let (kind, offset) = (e >> 12, u32::from(e & 0xfff));
                let target_rva = page + offset;
                let target = self.base + target_rva as usize;
                if target_rva as usize + 8 > self.size && kind != REL_ABSOLUTE {
                    return Err(ImageError::Malformed("a relocation lies outside the image"));
                }
                // SAFETY: inside the image, still read-write.
                unsafe {
                    match kind {
                        REL_ABSOLUTE => {}
                        REL_DIR64 => {
                            let p = target as *mut u64;
                            p.write_unaligned(p.read_unaligned().wrapping_add(delta));
                        }
                        REL_HIGHLOW => {
                            let p = target as *mut u32;
                            p.write_unaligned(p.read_unaligned().wrapping_add(delta as u32));
                        }
                        other => return Err(ImageError::Relocation(other, target_rva)),
                    }
                }
            }
            block += block_len;
        }
        Ok(())
    }

    fn register(&self) {
        let (functions, count) = match directory_mapped(self.base, dir::EXCEPTION) {
            Some((rva, len)) if rva as usize + len as usize <= self.size => {
                (self.base + rva as usize, len as usize / size_of::<RuntimeFunction>())
            }
            _ => (0, 0),
        };
        let mut images = REGISTERED.write().unwrap_or_else(|e| e.into_inner());
        images.push(Registered { base: self.base, size: self.size, functions, count });
    }

    /// Where the image is.
    pub fn base(&self) -> usize {
        self.base
    }

    /// Its size in memory.
    pub fn size(&self) -> usize {
        self.size
    }

    /// What its headers say (parsed from the file, so RVAs and the
    /// preferred base).
    pub fn info(&self) -> &ImageInfo {
        &self.info
    }

    /// The entry point, if it has one.
    pub fn entry(&self) -> Option<usize> {
        (self.info.entry_rva != 0).then(|| self.base + self.info.entry_rva as usize)
    }

    /// An export by name.
    pub fn export(&self, name: &str) -> Option<Export> {
        let e = self.info.exports.iter().find(|e| e.name.as_deref() == Some(name))?;
        self.resolve_export(e)
    }

    /// An export by ordinal.
    pub fn export_ordinal(&self, ordinal: u16) -> Option<Export> {
        let e = self.info.exports.iter().find(|e| e.ordinal == ordinal)?;
        self.resolve_export(e)
    }

    fn resolve_export(&self, e: &mac_loader_pe::ExportInfo) -> Option<Export> {
        match (&e.forward, e.rva) {
            (Some(forward), _) => Some(Export::Forward(forward.clone())),
            (None, Some(rva)) => Some(Export::Address(self.base + rva as usize)),
            (None, None) => None,
        }
    }

    /// The image's function table.
    pub fn functions(&self) -> &[RuntimeFunction] {
        let images = registered();
        let Some(r) = images.iter().find(|r| r.base == self.base) else {
            return &[];
        };
        if r.count == 0 {
            return &[];
        }
        // SAFETY: in the image, mapped as long as `self` lives.
        unsafe { std::slice::from_raw_parts(r.functions as *const RuntimeFunction, r.count) }
    }

    /// Its static TLS, if it has any (read from the mapped, relocated
    /// directory).
    pub fn tls(&self) -> Option<TlsTemplate> {
        let tls = self.info.tls.as_ref()?;
        let at = self.base + tls.directory_rva as usize;
        let delta = (self.base as u64).wrapping_sub(self.info.image_base);
        Some(TlsTemplate {
            start: read_u64(at + TLS_START) as usize,
            end: read_u64(at + TLS_END) as usize,
            zero_fill: read_u32(at + TLS_ZERO_FILL) as usize,
            index_slot: read_u64(at + TLS_INDEX) as usize,
            callbacks: tls
                .callback_rvas
                .iter()
                .map(|&rva| (u64::from(rva) + self.info.image_base).wrapping_add(delta) as usize)
                .collect(),
        })
    }

    /// Unmaps the image.
    ///
    /// # Safety
    /// None of its code may run again, and nothing may use its memory.
    pub unsafe fn unmap(self) {
        REGISTERED.write().unwrap_or_else(|e| e.into_inner()).retain(|r| r.base != self.base);
        crate::teb::unregister_tls(self.base);
        let _ = vm::drop_view(self.base, false);
    }
}

/// Reserves the image's range as `placement` says, mapped read-write and
/// recorded as an image.
fn reserve(info: &ImageInfo, size: usize, placement: Placement) -> Result<usize, ImageError> {
    let placeholder = |at: usize| vm::allocate(at, size, vm::MEM_RESERVE | vm::MEM_RESERVE_PLACEHOLDER, vm::PAGE_NOACCESS);
    let preferred = usize::try_from(info.image_base).ok().filter(|b| b % vm::GRANULARITY == 0);
    let base = match placement {
        Placement::At(at) => {
            let base = placeholder(at)?;
            if base != at {
                let _ = vm::release(base);
                return Err(VmError::InvalidParameter.into());
            }
            base
        }
        Placement::Anywhere => placeholder(0)?,
        Placement::Preferred => match preferred.map(placeholder) {
            Some(Ok(base)) => base,
            _ if relocatable(info) => placeholder(0)?,
            _ => return Err(ImageError::Fixed(info.image_base)),
        },
    };
    if (base as u64) != info.image_base && !relocatable(info) {
        let _ = vm::release(base);
        return Err(ImageError::Fixed(info.image_base));
    }
    // SAFETY: over the placeholder just made, the whole of it.
    let p = unsafe {
        libc::mmap(
            base as *mut libc::c_void,
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_FIXED,
            -1,
            0,
        )
    };
    if p == libc::MAP_FAILED {
        let _ = vm::release(base);
        return Err(VmError::NoMemory.into());
    }
    vm::adopt(base, size, Kind::Image, vm::PAGE_READWRITE)?;
    Ok(base)
}

/// A data directory of the file: (RVA, size), if present.
fn directory(bytes: &[u8], index: usize) -> Option<(u32, u32)> {
    let at = layout::data_directory_offset(bytes, index)?;
    let (rva, len) = (layout::read_u32(bytes, at)?, layout::read_u32(bytes, at + 4)?);
    (rva != 0 && len != 0).then_some((rva, len))
}

/// A data directory of a mapped image.
fn directory_mapped(base: usize, index: usize) -> Option<(u32, u32)> {
    // SAFETY: the headers of a mapped image, readable.
    let headers = unsafe { std::slice::from_raw_parts(base as *const u8, PAGE) };
    directory(headers, index)
}

#[cfg(test)]
pub(crate) mod tests;
