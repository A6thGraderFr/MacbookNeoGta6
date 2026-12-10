//! `bcryptprimitives.dll` for Wine before 9.0 (the free Game Porting
//! Toolkit build is Wine 7.7, Whisky too), which has no such DLL: Rust's
//! standard library in `mac-loader.exe` imports `ProcessPrng` from it (the seeds
//! of its hash maps), and without the DLL Windows' loader refuses to start
//! `mac-loader.exe` at all. The one export fills the buffer from `RtlGenRandom`
//! (`advapi32.dll`'s `SystemFunction036`), which every Wine has.
//!
//! The Mac launcher puts this DLL next to `mac-loader.exe` only for such a Wine;
//! Wine 9.0 and newer, and Windows, have their own.
#![no_std]

#[link(name = "advapi32")]
unsafe extern "system" {
    /// `RtlGenRandom`: `length` random bytes at `buffer`; TRUE on success.
    fn SystemFunction036(buffer: *mut u8, length: u32) -> u8;
}

/// `BOOL ProcessPrng(PBYTE pbData, SIZE_T cbData)`: `len` random bytes at
/// `data`. Windows' never fails; this one says FALSE if `RtlGenRandom`
/// does (the standard library does not look).
///
/// # Safety
/// `data` must be writable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ProcessPrng(mut data: *mut u8, mut len: usize) -> i32 {
    let mut ok = 1;
    while len > 0 {
        let n = len.min(u32::MAX as usize);
        // SAFETY: the caller's buffer, `n` bytes of it from `data`.
        if unsafe { SystemFunction036(data, n as u32) } == 0 {
            ok = 0;
        }
        // SAFETY: inside the caller's buffer, or one past its end.
        data = unsafe { data.add(n) };
        len -= n;
    }
    ok
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
