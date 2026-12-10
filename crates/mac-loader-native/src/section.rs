//! Windows sections (file mappings) over POSIX shared memory.
//!
//! A section is memory that more than one range of addresses can show at
//! once: `CreateFileMapping` makes one, `MapViewOfFile3` shows part of it at
//! an address, and two views of the same offset are the same bytes. Mac-Loader's
//! `xmem` builds the title's physical memory this way: one section for all
//! of it, views of its pieces mapped where the title asks, often into
//! placeholders.
//!
//! Here a section is a file descriptor: an anonymous shared-memory object
//! (`memfd_create` on Linux, an unlinked `shm_open` object on macOS) for
//! pagefile-backed sections, or the file itself for a file mapping. A view
//! is one `mmap(MAP_SHARED)` of it (`MAP_PRIVATE` for copy-on-write views),
//! recorded in [`crate::vm`]'s table as mapped memory, so `VirtualQuery`,
//! `VirtualProtect` and the fault path see it like any other memory.
//!
//! A view keeps the memory it shows after its section is closed, as on
//! Windows: `mmap` holds its own reference to the object.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

use crate::vm::{self, GRANULARITY, Kind, PAGE, VmError};

/// A section: shared memory, or a file, that views map.
#[derive(Debug)]
pub struct Section {
    fd: OwnedFd,
    size: u64,
    /// The most a view may be given: `PAGE_READWRITE`, `PAGE_READONLY`,
    /// `PAGE_WRITECOPY` or an execute form of one.
    protect: u32,
}

fn last_error() -> VmError {
    vm_error(&std::io::Error::last_os_error())
}

fn vm_error(e: &std::io::Error) -> VmError {
    match e.raw_os_error() {
        Some(libc::ENOMEM | libc::ENOSPC | libc::EMFILE | libc::ENFILE) => VmError::NoMemory,
        _ => VmError::InvalidParameter,
    }
}

/// An anonymous shared-memory object, already unlinked: it lives as long as
/// its descriptor and the views of it.
#[cfg(target_os = "linux")]
pub(crate) fn anonymous() -> std::io::Result<OwnedFd> {
    // SAFETY: a fixed C string; the descriptor returned is owned below.
    let fd = unsafe { libc::memfd_create(c"mac-loader-section".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a new descriptor no one else owns.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// macOS has no `memfd_create`: a POSIX shared-memory object, unlinked as
/// soon as it is open. Should the system refuse those, an unlinked file in
/// the temporary directory does the same job (its pages may be written
/// back to disk, so it is the fallback only).
#[cfg(not(target_os = "linux"))]
pub(crate) fn anonymous() -> std::io::Result<OwnedFd> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let mut refused = None;
    // macOS keeps shared-memory names under 32 bytes.
    for _ in 0..16 {
        let name = format!("/mac-loader.{}.{}\0", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let mode: libc::c_uint = 0o600;
        // macOS' shm_open takes only O_RDONLY/O_RDWR, O_CREAT, O_EXCL and
        // O_TRUNC (O_CLOEXEC makes it fail with EINVAL): close-on-exec is set
        // with fcntl below.
        // SAFETY: a NUL-terminated name; the descriptor returned is owned below.
        let fd = unsafe { libc::shm_open(name.as_ptr().cast(), libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, mode) };
        if fd < 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EEXIST) {
                continue;
            }
            refused = Some(e);
            break;
        }
        // SAFETY: the name just created; the object lives on through `fd`,
        // which no program we start inherits.
        unsafe {
            libc::shm_unlink(name.as_ptr().cast());
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        // SAFETY: a new descriptor no one else owns.
        return Ok(unsafe { OwnedFd::from_raw_fd(fd) });
    }
    if let Some(e) = &refused {
        tracing::warn!("shm_open refused ({e}); sections use a temporary file instead");
    }
    temporary_file()
}

/// An unlinked file in the temporary directory.
#[cfg(not(target_os = "linux"))]
fn temporary_file() -> std::io::Result<OwnedFd> {
    use std::os::unix::ffi::OsStrExt;
    let mut template = std::env::temp_dir().join("mac-loader-section-XXXXXX").as_os_str().as_bytes().to_vec();
    template.push(0);
    // SAFETY: a NUL-terminated, writable template; the descriptor returned
    // is owned below.
    let fd = unsafe { libc::mkstemp(template.as_mut_ptr().cast()) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the file just made; it lives on through `fd`.
    unsafe {
        libc::unlink(template.as_ptr().cast());
        libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
    }
    // SAFETY: a new descriptor no one else owns.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// The protections a section may be made with.
fn section_protection(protect: u32) -> bool {
    matches!(
        protect & 0xff,
        vm::PAGE_READONLY
            | vm::PAGE_READWRITE
            | vm::PAGE_WRITECOPY
            | vm::PAGE_EXECUTE_READ
            | vm::PAGE_EXECUTE_READWRITE
            | vm::PAGE_EXECUTE_WRITECOPY
    )
}

/// Whether a view of `view` protection may be made of a section of
/// `section` protection, as Windows decides it.
fn allowed(section: u32, view: u32) -> bool {
    let s = section & 0xff;
    let v = view & 0xff;
    let section_writes = matches!(s, vm::PAGE_READWRITE | vm::PAGE_EXECUTE_READWRITE);
    let section_executes = vm::executable(s);
    let view_writes = matches!(v, vm::PAGE_READWRITE | vm::PAGE_EXECUTE_READWRITE);
    (!view_writes || section_writes) && (!vm::executable(v) || section_executes)
}

impl Section {
    /// A pagefile-backed section of `size` bytes (`CreateFileMapping` with
    /// no file): zeros until written. Memory is used only for pages
    /// touched.
    pub fn new(size: u64, protect: u32) -> Result<Section, VmError> {
        if size == 0 || !section_protection(protect) {
            return Err(VmError::InvalidParameter);
        }
        let fd = anonymous().map_err(|e| vm_error(&e))?;
        let size = size.next_multiple_of(PAGE as u64);
        let len = libc::off_t::try_from(size).map_err(|_| VmError::InvalidParameter)?;
        // SAFETY: our own descriptor.
        if unsafe { libc::ftruncate(fd.as_raw_fd(), len) } != 0 {
            return Err(last_error());
        }
        Ok(Section { fd, size, protect })
    }

    /// A section over a file (`CreateFileMapping` with a file): `size` 0
    /// for the file's size; a larger size extends the file, as Windows does
    /// for a writable mapping.
    pub fn from_file(file: OwnedFd, size: u64, protect: u32) -> Result<Section, VmError> {
        if !section_protection(protect) {
            return Err(VmError::InvalidParameter);
        }
        // SAFETY: an all-zero `stat` is a valid value to fill in.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: our descriptor, a `stat` to fill.
        if unsafe { libc::fstat(file.as_raw_fd(), &mut st) } != 0 {
            return Err(last_error());
        }
        let current = u64::try_from(st.st_size).unwrap_or(0);
        let size = if size == 0 { current } else { size };
        if size == 0 {
            return Err(VmError::InvalidParameter); // ERROR_FILE_INVALID on Windows
        }
        if size > current {
            if !matches!(protect & 0xff, vm::PAGE_READWRITE | vm::PAGE_EXECUTE_READWRITE) {
                return Err(VmError::InvalidParameter);
            }
            let len = libc::off_t::try_from(size).map_err(|_| VmError::InvalidParameter)?;
            // SAFETY: our descriptor.
            if unsafe { libc::ftruncate(file.as_raw_fd(), len) } != 0 {
                return Err(last_error());
            }
        }
        Ok(Section { fd: file, size, protect })
    }

    /// The section's size in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The protection it was made with.
    pub fn protection(&self) -> u32 {
        self.protect
    }

    /// The shared-memory object or file behind it.
    pub fn raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    /// Maps `size` bytes from `offset` (a multiple of 64 KiB) with
    /// `protect` (`MapViewOfFile3`): at `at` exactly if given, in place of
    /// the placeholder that is exactly that range when `replace_placeholder`
    /// (`MEM_REPLACE_PLACEHOLDER`), else where there is room, on a 64 KiB
    /// boundary. `size` 0 maps from `offset` to the end. Returns the view's
    /// base.
    pub fn map(
        &self,
        at: Option<usize>,
        offset: u64,
        size: usize,
        protect: u32,
        replace_placeholder: bool,
    ) -> Result<usize, VmError> {
        if !offset.is_multiple_of(GRANULARITY as u64) || offset >= self.size {
            return Err(VmError::InvalidParameter);
        }
        if !vm::valid_protection(protect) || !allowed(self.protect, protect) {
            return Err(VmError::InvalidProtection);
        }
        let rest = usize::try_from(self.size - offset).map_err(|_| VmError::InvalidParameter)?;
        let size = if size == 0 { rest } else { size };
        if size > rest {
            return Err(VmError::InvalidParameter);
        }
        let len = size.next_multiple_of(PAGE);
        let copy = matches!(protect & 0xff, vm::PAGE_WRITECOPY | vm::PAGE_EXECUTE_WRITECOPY);
        let share = if copy { libc::MAP_PRIVATE } else { libc::MAP_SHARED };
        let prot = vm::posix_protection(protect);
        let off = libc::off_t::try_from(offset).map_err(|_| VmError::InvalidParameter)?;
        let fd = self.fd.as_raw_fd();

        let base = match (at, replace_placeholder) {
            (Some(at), true) => {
                if !vm::is_placeholder(at, len) {
                    return Err(VmError::InvalidParameter);
                }
                // SAFETY: over our own placeholder, the whole of it.
                unsafe { map_fd(at, len, prot, share | libc::MAP_FIXED, fd, off) }?
            }
            (None, true) => return Err(VmError::InvalidParameter),
            (Some(at), false) => {
                if !at.is_multiple_of(GRANULARITY) {
                    return Err(VmError::InvalidParameter); // views start on 64 KiB
                }
                if !vm::is_free(at, len) {
                    return Err(VmError::Conflict);
                }
                // SAFETY: a hint; checked below.
                let got = unsafe { map_fd(at, len, prot, share, fd, off) }?;
                if got != at {
                    // SAFETY: the mapping just made, elsewhere.
                    unsafe { libc::munmap(got as *mut libc::c_void, len) };
                    return Err(VmError::Conflict);
                }
                got
            }
            (None, false) => {
                // Room on a 64 KiB boundary: reserve more, map the view
                // over its aligned part, give the rest back.
                let over = len + GRANULARITY;
                // SAFETY: anonymous address space, ours alone.
                let room = unsafe {
                    libc::mmap(
                        std::ptr::null_mut(),
                        over,
                        libc::PROT_NONE,
                        libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_NORESERVE,
                        -1,
                        0,
                    )
                };
                if room == libc::MAP_FAILED {
                    return Err(VmError::NoMemory);
                }
                let room = room as usize;
                let start = room.next_multiple_of(GRANULARITY);
                // SAFETY: inside the room just reserved.
                let got = unsafe { map_fd(start, len, prot, share | libc::MAP_FIXED, fd, off) };
                // SAFETY: the room's parts outside the view (all of it on failure).
                unsafe {
                    match got {
                        Ok(_) => {
                            if start > room {
                                libc::munmap(room as *mut libc::c_void, start - room);
                            }
                            if room + over > start + len {
                                libc::munmap((start + len) as *mut libc::c_void, room + over - start - len);
                            }
                        }
                        Err(_) => {
                            libc::munmap(room as *mut libc::c_void, over);
                        }
                    }
                }
                got?
            }
        };
        vm::adopt(base, len, Kind::Mapped, protect)?;
        Ok(base)
    }
}

/// `mmap` of a descriptor.
///
/// # Safety
/// With `MAP_FIXED`, `[at, at + len)` must be address space we own.
unsafe fn map_fd(at: usize, len: usize, prot: i32, flags: i32, fd: RawFd, offset: libc::off_t) -> Result<usize, VmError> {
    // SAFETY: the caller's range when fixed; otherwise a hint.
    let p = unsafe { libc::mmap(at as *mut libc::c_void, len, prot, flags, fd, offset) };
    if p != libc::MAP_FAILED {
        return Ok(p as usize);
    }
    let err = std::io::Error::last_os_error();
    #[cfg(not(target_os = "linux"))]
    if flags & libc::MAP_PRIVATE != 0 && err.raw_os_error() == Some(libc::EINVAL) {
        // macOS will not map a shared-memory object copy-on-write.
        // SAFETY: the caller's guarantee, passed on.
        return unsafe { map_copy(at, len, prot, flags, fd, offset) };
    }
    Err(vm_error(&err))
}

/// A copy-on-write view made by hand: private pages filled from a
/// shared view of the same range. Unlike a real one it is a snapshot:
/// pages it has not written do not follow later writes to the section.
///
/// # Safety
/// As [`map_fd`].
#[cfg_attr(target_os = "linux", allow(dead_code))] // Linux maps them for real; tested there anyway
unsafe fn map_copy(at: usize, len: usize, prot: i32, flags: i32, fd: RawFd, offset: libc::off_t) -> Result<usize, VmError> {
    // SAFETY: a fresh read-only shared view, wherever the kernel puts it.
    let source = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, fd, offset) };
    if source == libc::MAP_FAILED {
        return Err(last_error());
    }
    let fixed = flags & libc::MAP_FIXED;
    // SAFETY: the caller's range when fixed; otherwise a hint.
    let view = unsafe {
        libc::mmap(
            at as *mut libc::c_void,
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            fixed | libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        )
    };
    let result = if view == libc::MAP_FAILED {
        Err(last_error())
    } else {
        // SAFETY: both mappings are `len` bytes, readable and writable
        // respectively, and distinct.
        unsafe { std::ptr::copy_nonoverlapping(source.cast::<u8>(), view.cast::<u8>(), len) };
        // SAFETY: the view just made.
        if unsafe { libc::mprotect(view, len, prot) } == 0 {
            Ok(view as usize)
        } else {
            let e = last_error();
            // SAFETY: the view just made; a fixed one goes back to reserved
            // address space so the caller's range stays held.
            unsafe {
                if fixed != 0 {
                    libc::mmap(
                        view,
                        len,
                        libc::PROT_NONE,
                        libc::MAP_FIXED | libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_NORESERVE,
                        -1,
                        0,
                    );
                } else {
                    libc::munmap(view, len);
                }
            }
            Err(e)
        }
    };
    // SAFETY: the source view, done with.
    unsafe { libc::munmap(source, len) };
    result
}

/// Unmaps the view at `base` (`UnmapViewOfFile2`): with
/// `keep_placeholder` (`MEM_PRESERVE_PLACEHOLDER`) its range becomes a
/// placeholder again.
pub fn unmap(base: usize, keep_placeholder: bool) -> Result<(), VmError> {
    vm::drop_view(base, keep_placeholder).map(drop)
}

#[cfg(test)]
mod tests;
