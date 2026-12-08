//! Files mapped read-only for the run. A mapped file's pages are the file's:
//! the system lets them go under memory pressure and reads them again when
//! one is touched, at no cost to anything else. A copy read into the
//! process's memory can only be compressed or written to swap, and on a
//! Mac with 8 GB that memory is the game's and the GPU's too. The stored
//! shader containers (`crate::pipeline` `created`) and the translations
//! kept on disk (`crate::shader_cache`) are held so.

/// `len` bytes of `file` from its start, mapped read-only until the process
/// ends (or [`unmap`]); none for an empty file or where the system refuses.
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
pub(crate) fn unmap(view: &'static [u8]) {
    use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
    // SAFETY: a view of ours, held by no one.
    unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view.as_ptr().cast_mut().cast() }) };
}
