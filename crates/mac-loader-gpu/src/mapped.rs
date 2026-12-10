//! Files mapped for the run. A mapped file's pages are the file's: the
//! system lets them go under memory pressure (writing them to the file
//! first if they changed) and reads them again when one is touched. A copy
//! in the process's own memory can only be compressed or written to swap,
//! and on a Mac with 8 GB that memory is the game's and the GPU's too. The
//! stored shader containers (`crate::pipeline` `created`, [`read_only`])
//! and the translated shaders' code ([`Arena`]) are held so.

/// `len` bytes of `file` from its start, mapped read-only until the process
/// ends (or [`unmap`]); none for an empty file or where the system refuses.
#[cfg(not(windows))]
pub(crate) fn read_only(file: &std::fs::File, len: u64) -> Option<&'static [u8]> {
    use std::os::fd::AsRawFd;
    let len = usize::try_from(len).ok().filter(|&len| len > 0)?;
    // SAFETY: a file of ours opened for reading; a shared read-only view of
    // its first `len` bytes, which stays after the file is closed.
    let view =
        unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, file.as_raw_fd(), 0) };
    // SAFETY: `len` readable bytes, mapped until [`unmap`].
    (view != libc::MAP_FAILED).then(|| unsafe { std::slice::from_raw_parts(view.cast::<u8>().cast_const(), len) })
}

/// `len` bytes of `file` from its start, mapped read-only until the process
/// ends (or [`unmap`]); none for an empty file or where the system refuses.
#[cfg(windows)]
pub(crate) fn read_only(file: &std::fs::File, len: u64) -> Option<&'static [u8]> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY};
    let len = usize::try_from(len).ok().filter(|&len| len > 0)?;
    // SAFETY: a file of ours opened for reading; a section of its whole
    // length.
    let section =
        unsafe { CreateFileMappingW(file.as_raw_handle(), std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null()) };
    if section.is_null() {
        return None;
    }
    // SAFETY: a live section; the view keeps it, and the file, after their
    // handles are closed.
    let view = unsafe { MapViewOfFile(section, FILE_MAP_READ, 0, 0, len) };
    // SAFETY: our handle.
    unsafe { CloseHandle(section) };
    // SAFETY: `len` readable bytes, mapped until [`unmap`] (never, for the
    // slices kept for the run).
    (!view.Value.is_null()).then(|| unsafe { std::slice::from_raw_parts(view.Value.cast::<u8>().cast_const(), len) })
}

/// Unmaps a view of [`read_only`] that nothing holds.
#[cfg(not(windows))]
pub(crate) fn unmap(view: &'static [u8]) {
    // SAFETY: a view of ours, held by no one.
    unsafe { libc::munmap(view.as_ptr().cast_mut().cast(), view.len()) };
}

/// Unmaps a view of [`read_only`] that nothing holds.
#[cfg(windows)]
pub(crate) fn unmap(view: &'static [u8]) {
    use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
    // SAFETY: a view of ours, held by no one.
    unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view.as_ptr().cast_mut().cast() }) };
}

/// Bytes kept for the run in a file of their own, mapped: the translated
/// shaders' code (`crate::pipeline` `keep_code`), which a run keeps whole
/// for its pipelines though only a pipeline's making reads it.
///
/// One file, mapped in chunks of [`CHUNK`] (each a section and a view of
/// its own, the file grown by each). One file of a run's and not one per
/// kept thing: under Wine every view holds its file open in the wineserver
/// (`server/mapping.c` `map_view` keeps the mapping's fd), shared by every
/// process of the prefix and limited by the Mac's open-file limit, and
/// looks each view up in a list per process; views of one file share one
/// fd (`get_fd_object_for_mapping`). Writable views are shared mappings of
/// the file there (`map_file_into_view`), so the bytes are the file's
/// pages: under memory pressure the system writes them to the file once,
/// not to swap, and then drops them for free, reading them again when one
/// is touched. A chunk is flushed when the next one is opened
/// (`FlushViewOfFile`; under Wine an asynchronous `msync`), so the pages are
/// clean before the system needs them.
///
/// The file is deleted when the process ends, a crash included (it is
/// opened to be deleted on close); one a killed wineserver left is removed
/// at the next run's opening ([`Arena::open`]).
pub(crate) struct Arena {
    file: std::fs::File,
    /// The chunk being filled: its address, bytes and bytes used.
    chunk: Option<(usize, usize, usize)>,
    /// The file's bytes mapped so far: the next chunk starts there.
    mapped: u64,
}

/// Bytes of a chunk of an [`Arena`] (a thing bigger than that gets a chunk
/// of its own size): a few dozen views for a run's shaders.
const CHUNK: usize = 16 << 20;

/// The most bytes of an [`Arena`]'s file; past it things are not kept there.
const ARENA_MOST: u64 = 4 << 30;

/// Every [`Arena`] takes `ALIGN` bytes at a time.
const ALIGN: usize = 16;

impl Arena {
    /// A new file `<stem>-<process id>.bin` in `dir`, after removing the
    /// files of that stem earlier runs left there.
    #[cfg(not(windows))]
    pub(crate) fn open(dir: &std::path::Path, stem: &str) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("{stem}-{}.bin", std::process::id()));
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
        // Removed at once: the open file (and its mappings) stays until the
        // process ends, a crash included, as with Windows' delete-on-close.
        let _ = std::fs::remove_file(&path);
        Ok(Arena { file, chunk: None, mapped: 0 })
    }

    /// A new file `<stem>-<process id>.bin` in `dir`, after removing the
    /// files of that stem earlier runs left there.
    #[cfg(windows)]
    pub(crate) fn open(dir: &std::path::Path, stem: &str) -> std::io::Result<Self> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_ATTRIBUTE_TEMPORARY, FILE_FLAG_DELETE_ON_CLOSE, FILE_SHARE_DELETE, FILE_SHARE_READ,
        };
        std::fs::create_dir_all(dir)?;
        let prefix = format!("{stem}-");
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with(&prefix) && name.ends_with(".bin") {
                    // One another run still holds stays (or goes once it closes).
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .attributes(FILE_ATTRIBUTE_TEMPORARY)
            .open(dir.join(format!("{prefix}{}.bin", std::process::id())))?;
        Ok(Arena { file, chunk: None, mapped: 0 })
    }

    /// A copy of `bytes` in the file, mapped until the process ends; none
    /// for no bytes, or where the file is full ([`ARENA_MOST`]) or the
    /// system refuses a chunk.
    pub(crate) fn keep(&mut self, bytes: &[u8]) -> Option<&'static [u8]> {
        if bytes.is_empty() {
            return None;
        }
        let room = bytes.len().checked_next_multiple_of(ALIGN)?;
        if !matches!(self.chunk, Some((_, size, used)) if size - used >= room) {
            let size = room.max(CHUNK).checked_next_multiple_of(64 << 10)?;
            let at = self.map_chunk(size)?;
            if let Some((base, _, used)) = self.chunk.replace((at, size, 0)) {
                // SAFETY: `used` bytes of a live view of ours.
                unsafe { flush(base, used) };
            }
        }
        let (base, _, used) = self.chunk.as_mut()?;
        let at = *base + *used;
        // SAFETY: `room` bytes of the chunk's view from `at` on are ours and
        // unused; nothing else writes them, now or later.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
        *used += room;
        // SAFETY: as above, mapped until the process ends.
        Some(unsafe { std::slice::from_raw_parts(at as *const u8, bytes.len()) })
    }

    /// A new chunk of `size` bytes (a multiple of 64 KiB, so each view
    /// starts on the allocation grid) at the file's end, mapped for
    /// writing; the file grows to its end.
    #[cfg(not(windows))]
    fn map_chunk(&mut self, size: usize) -> Option<usize> {
        use std::os::fd::AsRawFd;
        let end = self.mapped.checked_add(size as u64).filter(|&end| end <= ARENA_MOST)?;
        self.file.set_len(end).ok()?;
        // SAFETY: a file of ours open for writing, now `end` bytes long; a
        // shared view of its last `size` bytes, kept until the process ends.
        let view = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                self.file.as_raw_fd(),
                self.mapped as libc::off_t,
            )
        };
        if view == libc::MAP_FAILED {
            return None;
        }
        self.mapped = end;
        Some(view as usize)
    }

    /// A new chunk of `size` bytes (a multiple of 64 KiB, so each view
    /// starts on the allocation grid) at the file's end, mapped for
    /// writing; the file grows to its end.
    #[cfg(windows)]
    fn map_chunk(&mut self, size: usize) -> Option<usize> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile, PAGE_READWRITE};
        let end = self.mapped.checked_add(size as u64).filter(|&end| end <= ARENA_MOST)?;
        // SAFETY: a file of ours open for writing; the section reaches past
        // its end, which grows it.
        let section = unsafe {
            CreateFileMappingW(
                self.file.as_raw_handle(),
                std::ptr::null(),
                PAGE_READWRITE,
                (end >> 32) as u32,
                end as u32,
                std::ptr::null(),
            )
        };
        if section.is_null() {
            return None;
        }
        // SAFETY: a live section; the view keeps it after its handle is
        // closed.
        let view = unsafe { MapViewOfFile(section, FILE_MAP_WRITE, (self.mapped >> 32) as u32, self.mapped as u32, size) };
        // SAFETY: our handle.
        unsafe { CloseHandle(section) };
        if view.Value.is_null() {
            return None;
        }
        self.mapped = end;
        Some(view.Value as usize)
    }
}

/// Starts writing `len` bytes of a view from `at` to their file.
///
/// # Safety
/// `at..at + len` lies in a live view.
unsafe fn flush(at: usize, len: usize) {
    #[cfg(not(windows))]
    if len > 0 {
        // SAFETY: the caller's; `at` is a chunk's start, page-aligned.
        unsafe { libc::msync(at as *mut libc::c_void, len, libc::MS_ASYNC) };
    }
    #[cfg(windows)]
    use windows_sys::Win32::System::Memory::FlushViewOfFile;
    #[cfg(windows)]
    if len > 0 {
        // SAFETY: the caller's.
        unsafe { FlushViewOfFile(at as *const std::ffi::c_void, len) };
    }
}
