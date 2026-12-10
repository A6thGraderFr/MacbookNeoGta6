//! `std::os::windows` for every platform Mac-Loader builds on.
//!
//! On Windows this is `std::os::windows` itself. In the native macOS build
//! (no Wine; the Windows API comes from `mac-loader-native` through Mac-Loader's Win32
//! shim) it is the same trait names over POSIX, so code written against
//! `std::os::windows` builds unchanged with `use mac_loader_core::os::...`:
//! wide strings are the text's UTF-16, positioned reads and writes are
//! `pread`/`pwrite`, share modes are accepted (POSIX has none), and a
//! Windows file handle from the shim becomes a file descriptor.

#[cfg(windows)]
pub use std::os::windows::*;

#[cfg(not(windows))]
pub mod ffi {
    /// `std::os::windows::ffi::OsStrExt`: the text's UTF-16 (lossy for
    /// bytes that are not UTF-8).
    pub trait OsStrExt {
        fn encode_wide(&self) -> std::vec::IntoIter<u16>;
    }

    impl OsStrExt for std::ffi::OsStr {
        fn encode_wide(&self) -> std::vec::IntoIter<u16> {
            self.to_string_lossy().encode_utf16().collect::<Vec<u16>>().into_iter()
        }
    }

    /// `std::os::windows::ffi::OsStringExt`.
    pub trait OsStringExt {
        fn from_wide(wide: &[u16]) -> Self;
    }

    impl OsStringExt for std::ffi::OsString {
        fn from_wide(wide: &[u16]) -> Self {
            String::from_utf16_lossy(wide).into()
        }
    }
}

#[cfg(not(windows))]
pub mod fs {
    use std::os::unix::fs::FileExt as _;

    /// `std::os::windows::fs::FileExt`: reads and writes at an offset.
    pub trait FileExt {
        fn seek_read(&self, buf: &mut [u8], offset: u64) -> std::io::Result<usize>;
        fn seek_write(&self, buf: &[u8], offset: u64) -> std::io::Result<usize>;
    }

    impl FileExt for std::fs::File {
        fn seek_read(&self, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
            self.read_at(buf, offset)
        }
        fn seek_write(&self, buf: &[u8], offset: u64) -> std::io::Result<usize> {
            self.write_at(buf, offset)
        }
    }

    /// `std::os::windows::fs::OpenOptionsExt`: accepted and ignored (POSIX
    /// has no share modes, access masks or Windows attributes).
    pub trait OpenOptionsExt {
        fn share_mode(&mut self, share: u32) -> &mut Self;
        fn access_mode(&mut self, access: u32) -> &mut Self;
        fn attributes(&mut self, attributes: u32) -> &mut Self;
        fn security_qos_flags(&mut self, flags: u32) -> &mut Self;
    }

    impl OpenOptionsExt for std::fs::OpenOptions {
        fn share_mode(&mut self, _: u32) -> &mut Self {
            self
        }
        fn access_mode(&mut self, _: u32) -> &mut Self {
            self
        }
        fn attributes(&mut self, _: u32) -> &mut Self {
            self
        }
        fn security_qos_flags(&mut self, _: u32) -> &mut Self {
            self
        }
    }

    /// `std::os::windows::fs::MetadataExt`: size, and times as Windows file
    /// times (100 ns units since 1601).
    pub trait MetadataExt {
        fn file_size(&self) -> u64;
        fn last_write_time(&self) -> u64;
        fn creation_time(&self) -> u64;
        fn last_access_time(&self) -> u64;
        fn file_attributes(&self) -> u32;
    }

    fn file_time(time: std::io::Result<std::time::SystemTime>) -> u64 {
        const UNIX_EPOCH_AS_FILE_TIME: u64 = 116_444_736_000_000_000;
        time.ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| UNIX_EPOCH_AS_FILE_TIME + d.as_secs() * 10_000_000 + u64::from(d.subsec_nanos() / 100))
    }

    impl MetadataExt for std::fs::Metadata {
        fn file_size(&self) -> u64 {
            self.len()
        }
        fn last_write_time(&self) -> u64 {
            file_time(self.modified())
        }
        fn creation_time(&self) -> u64 {
            file_time(self.created())
        }
        fn last_access_time(&self) -> u64 {
            file_time(self.accessed())
        }
        fn file_attributes(&self) -> u32 {
            // FILE_ATTRIBUTE_DIRECTORY, or FILE_ATTRIBUTE_NORMAL.
            if self.is_dir() { 0x10 } else { 0x80 }
        }
    }
}

#[cfg(not(windows))]
pub mod io {
    /// A Windows handle, as the shim's `CreateFileW` returns.
    pub type RawHandle = *mut std::ffi::c_void;

    unsafe extern "C" {
        /// Provided by Mac-Loader's Win32 shim: a file descriptor of its own for
        /// a Windows file handle (the handle is closed), or -1.
        fn mac_loader_handle_into_fd(handle: RawHandle) -> i32;
        /// Provided by Mac-Loader's Win32 shim: a Windows file handle for a
        /// duplicate of `fd`, or null.
        fn mac_loader_fd_to_handle(fd: i32) -> RawHandle;
    }

    /// `std::os::windows::io::FromRawHandle`.
    pub trait FromRawHandle {
        /// # Safety
        /// `handle` is an open file handle the caller owns.
        unsafe fn from_raw_handle(handle: RawHandle) -> Self;
    }

    impl FromRawHandle for std::fs::File {
        unsafe fn from_raw_handle(handle: RawHandle) -> Self {
            use std::os::fd::FromRawFd;
            // SAFETY: the caller's handle, now a descriptor we own.
            unsafe { std::fs::File::from_raw_fd(mac_loader_handle_into_fd(handle)) }
        }
    }

    /// `std::os::windows::io::AsRawHandle`: a Windows handle for the file,
    /// which the caller must close (it is a new handle each call).
    pub trait AsRawHandle {
        fn as_raw_handle(&self) -> RawHandle;
    }

    impl AsRawHandle for std::fs::File {
        fn as_raw_handle(&self) -> RawHandle {
            use std::os::fd::AsRawFd;
            // SAFETY: a descriptor of ours.
            unsafe { mac_loader_fd_to_handle(self.as_raw_fd()) }
        }
    }
}
