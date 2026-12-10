//! The system under the layer, beyond Windows itself: Wine, and Wine on
//! macOS (CrossOver, Apple's Game Porting Toolkit, Whisky and the like).
//!
//! On a Mac the D3D12 device is Apple's D3DMetal (or vkd3d-proton over
//! MoltenVK) on the Mac's GPU, whatever vendor the adapter reports: D3DMetal
//! can present itself as an AMD card ("AMD Compatibility Mode") so that
//! programs which only know AMD, NVIDIA and Intel run. None of the AMD
//! Windows driver's workarounds (the `amdxc64.dll` crashes, the RX 6000 page
//! faults) apply there, and the card's memory is the Mac's one unified
//! memory, which the CPU uses too.
//!
//! Wine says what it runs on through two exports of its `ntdll.dll`:
//! `wine_get_version` and `wine_get_host_version` (the host kernel's name
//! and release, `Darwin` on macOS). Windows' `ntdll.dll` has neither.

use std::sync::OnceLock;

/// What Wine says of itself and of the system it runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WineHost {
    /// Wine's version (`wine_get_version`); CrossOver and Apple's toolkit
    /// report the Wine they are built on.
    pub version: String,
    /// The host kernel's name (`wine_get_host_version`): `Darwin` on macOS,
    /// `Linux` on Linux; empty if Wine does not say.
    pub sysname: String,
    /// The host kernel's release: `24.1.0` on macOS 15.1, `25.0.0` on
    /// macOS 26. Empty if Wine does not say.
    pub release: String,
}

impl WineHost {
    /// Whether the host is macOS.
    pub fn is_macos(&self) -> bool {
        self.sysname.eq_ignore_ascii_case("darwin")
    }

    /// The macOS version's major number, from the kernel's release
    /// ([`macos_major`]); `None` off macOS or for a release it cannot read.
    pub fn macos_major(&self) -> Option<u32> {
        if self.is_macos() { macos_major(&self.release) } else { None }
    }
}

/// Wine's answer, asked once; `None` on Windows.
pub fn wine_host() -> Option<&'static WineHost> {
    static HOST: OnceLock<Option<WineHost>> = OnceLock::new();
    HOST.get_or_init(ask_wine).as_ref()
}

/// Whether the layer runs under Wine (any host).
pub fn on_wine() -> bool {
    wine_host().is_some()
}

/// Whether the layer runs on macOS: natively (Mac-Loader built for macOS,
/// the D3D12 device Mac-Loader's own over Metal) or under Wine on macOS
/// (the device a translation to Metal, D3DMetal). Either way the device is
/// the Mac's GPU and its memory is unified, and the Mac defaults apply
/// ([`mac_defaults`]).
pub fn on_macos() -> bool {
    cfg!(target_os = "macos") || wine_host().is_some_and(WineHost::is_macos)
}

/// `MAC_LOADER_MAC_DEFAULTS=0` keeps every default as it is on a PC even on a
/// Mac; anything else (or unset) lets [`mac_defaults`] be true on macOS.
/// `1` turns them on anywhere, to try the Mac's settings on a PC.
pub fn mac_defaults() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| match std::env::var("MAC_LOADER_MAC_DEFAULTS").as_deref().map(str::trim) {
        Ok("0") => false,
        Ok("1") => true,
        _ => on_macos(),
    })
}

/// The priority for one of our own threads whose work nothing waits for
/// (writing pipeline blobs, walking the memory map): `pc` on a PC, and the
/// lowest on a Mac, which mac-loader-native makes QoS background: the
/// efficiency cores only, and its disk reads and writes behind the
/// title's streaming.
pub fn helper_priority(pc: THREAD_PRIORITY) -> THREAD_PRIORITY {
    if mac_defaults() { windows::Win32::System::Threading::THREAD_PRIORITY_LOWEST } else { pc }
}

use windows::Win32::System::Threading::THREAD_PRIORITY;

/// Sleeps for `wait`, to the microsecond where the host allows it.
///
/// Under Wine with the Mac defaults this is `NtDelayExecution`, which Wine
/// serves inside the process with `select`: microseconds, and no call to the
/// wine server. `std::thread::sleep` is a waitable timer on Windows, which
/// under Wine is created, set and waited for through the wine server, whose
/// timers fire on whole milliseconds: a 100 µs sleep took a millisecond or
/// more, and every frame wait could end up to one late. Elsewhere, and for
/// a zero wait off the Mac (a yield), it is `std::thread::sleep`.
pub fn nap(wait: std::time::Duration) {
    #[cfg(windows)]
    if precise_naps() {
        if !wait.is_zero() {
            // Relative intervals are negative, in 100 ns units.
            let ticks = -i64::try_from(wait.as_nanos().div_ceil(100)).unwrap_or(i64::MAX);
            // SAFETY: a non-alertable delay with an interval that lives
            // through the call.
            unsafe { NtDelayExecution(0, &ticks) };
        }
        return;
    }
    std::thread::sleep(wait);
}

/// Whether [`nap`] goes by `NtDelayExecution`: under Wine, with the Mac
/// defaults.
#[cfg(windows)]
fn precise_naps() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on_wine() && mac_defaults())
}

#[cfg(windows)]
#[cfg_attr(windows, link(name = "ntdll", kind = "raw-dylib"))]
unsafe extern "system" {
    /// `(alertable, interval)`: a negative interval is relative, in 100 ns
    /// units. Wine's is `select` for a non-alertable delay.
    fn NtDelayExecution(alertable: u8, interval: *const i64) -> i32;
}

#[cfg(not(windows))]
fn ask_wine() -> Option<WineHost> {
    None
}

#[cfg(windows)]
fn ask_wine() -> Option<WineHost> {
    use std::ffi::{CStr, c_char};
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    type Version = unsafe extern "win64" fn() -> *const c_char;
    type HostVersion = unsafe extern "win64" fn(*mut *const c_char, *mut *const c_char);
    let text = |p: *const c_char| {
        if p.is_null() {
            String::new()
        } else {
            // SAFETY: Wine returns static, NUL-terminated strings.
            unsafe { CStr::from_ptr(p) }.to_string_lossy().trim().to_owned()
        }
    };
    // SAFETY: plain lookups in ntdll, which every process has loaded; the
    // two functions have these signatures in Wine's ntdll.spec (cdecl, which
    // on x86-64 is the one calling convention).
    unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        if ntdll.is_null() {
            return None;
        }
        let version = GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast())?;
        let version: Version = std::mem::transmute(version);
        let mut host = WineHost { version: text(version()), sysname: String::new(), release: String::new() };
        if let Some(host_version) = GetProcAddress(ntdll, c"wine_get_host_version".as_ptr().cast()) {
            let host_version: HostVersion = std::mem::transmute(host_version);
            let (mut sysname, mut release) = (std::ptr::null(), std::ptr::null());
            host_version(&mut sysname, &mut release);
            host.sysname = text(sysname);
            host.release = text(release);
        }
        Some(host)
    }
}

/// `MapViewOfFile3` and `UnmapViewOfFile2`, the calls that map a view in
/// place of a placeholder and take it away leaving one, looked up rather
/// than imported: Wine before 9.0 has neither (the free Game Porting
/// Toolkit build is Wine 7.7), and an import of them would keep
/// `mac-loader.exe` from loading there at all.
pub struct Placeholders {
    pub map_view: MapViewOfFile3,
    pub unmap_view: UnmapViewOfFile2,
}

/// `MapViewOfFile3` (windows-sys' declaration of it).
pub type MapViewOfFile3 = unsafe extern "win64" fn(
    windows_sys::Win32::Foundation::HANDLE,
    windows_sys::Win32::Foundation::HANDLE,
    *const std::ffi::c_void,
    u64,
    usize,
    u32,
    u32,
    *mut windows_sys::Win32::System::Memory::MEM_EXTENDED_PARAMETER,
    u32,
) -> windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS;

/// `UnmapViewOfFile2` (windows-sys' declaration of it).
pub type UnmapViewOfFile2 = unsafe extern "win64" fn(
    windows_sys::Win32::Foundation::HANDLE,
    windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS,
    u32,
) -> windows_sys::core::BOOL;

/// The host's placeholder calls, if its placeholders work ([`placeholders`]).
/// `None` on Wine before 9.0, and with `MAC_LOADER_PLACEHOLDERS=0` (for trying
/// that path on Windows): the title's physical pages are then mapped
/// without placeholders (`mac_loader_hle` xmem: plain reservations, released
/// and reserved again around each view).
pub fn placeholder_calls() -> Option<&'static Placeholders> {
    probed().as_ref().ok()
}

/// Whether the host has the memory placeholders the title's memory is
/// mapped with by default (`mac_loader_hle` xmem: its physical pages are views of
/// sections mapped in place of placeholders, `MEM_RESERVE_PLACEHOLDER`,
/// `MapViewOfFile3` with `MEM_REPLACE_PLACEHOLDER`), tried once on 64 KiB of
/// the process's own: `Err` names what is missing, and the title's memory
/// is then mapped without them. Windows has them since 10 1803 and Wine
/// since 9.0. Wine 8.0 (CrossOver 23) refuses the placeholder and Wine 7.7
/// (Apple's toolkit, Whisky) exports neither call.
pub fn placeholders() -> Result<(), &'static str> {
    probed().as_ref().map(drop).map_err(|e| *e)
}

fn probed() -> &'static Result<Placeholders, &'static str> {
    static PROBED: OnceLock<Result<Placeholders, &'static str>> = OnceLock::new();
    PROBED.get_or_init(probe)
}

fn probe() -> Result<Placeholders, &'static str> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, MEM_RELEASE, MEM_REPLACE_PLACEHOLDER, MEM_RESERVE, MEM_RESERVE_PLACEHOLDER, PAGE_NOACCESS,
        PAGE_READWRITE, VirtualAlloc2, VirtualFree,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    const BYTES: usize = 64 << 10;
    if matches!(std::env::var("MAC_LOADER_PLACEHOLDERS").as_deref().map(str::trim), Ok("0" | "off")) {
        return Err("turned off with MAC_LOADER_PLACEHOLDERS=0");
    }
    // SAFETY: plain lookups in modules every process has loaded; the two
    // functions have these signatures (windows-sys' declarations of them).
    let calls = [c"kernelbase.dll", c"kernel32.dll"].iter().find_map(|module| unsafe {
        let handle = GetModuleHandleA(module.as_ptr().cast());
        if handle.is_null() {
            return None;
        }
        let map_view = GetProcAddress(handle, c"MapViewOfFile3".as_ptr().cast())?;
        let unmap_view = GetProcAddress(handle, c"UnmapViewOfFile2".as_ptr().cast())?;
        Some(Placeholders {
            map_view: std::mem::transmute::<unsafe extern "system" fn() -> isize, MapViewOfFile3>(map_view),
            unmap_view: std::mem::transmute::<unsafe extern "system" fn() -> isize, UnmapViewOfFile2>(unmap_view),
        })
    });
    let Some(calls) = calls else {
        return Err("MapViewOfFile3 is not exported");
    };
    // SAFETY: a fresh reservation of our own, released below.
    let at = unsafe {
        VirtualAlloc2(
            GetCurrentProcess(),
            std::ptr::null(),
            BYTES,
            MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
            PAGE_NOACCESS,
            std::ptr::null_mut(),
            0,
        )
    };
    if at.is_null() {
        return Err("a placeholder reservation (MEM_RESERVE_PLACEHOLDER) is refused");
    }
    // SAFETY: plain section creation.
    let section =
        unsafe { CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, BYTES as u32, std::ptr::null()) };
    let mut replaced = false;
    if !section.is_null() {
        // SAFETY: maps our section over exactly our placeholder.
        let view = unsafe {
            (calls.map_view)(section, GetCurrentProcess(), at, 0, BYTES, MEM_REPLACE_PLACEHOLDER, PAGE_READWRITE, std::ptr::null_mut(), 0)
        };
        replaced = view.Value == at;
        if !view.Value.is_null() {
            // SAFETY: our view; unmapped whole, it leaves no placeholder.
            unsafe { (calls.unmap_view)(GetCurrentProcess(), view, 0) };
        }
        // SAFETY: our handle.
        unsafe { CloseHandle(section) };
    }
    if !replaced {
        // SAFETY: our placeholder, still there.
        unsafe { VirtualFree(at, 0, MEM_RELEASE) };
        return Err("a section view cannot replace a placeholder (MapViewOfFile3, MEM_REPLACE_PLACEHOLDER)");
    }
    Ok(calls)
}

/// An error of `code` whose `message` goes to the log. Not
/// `windows::core::Error::new`: that hands the message to
/// `RoOriginateErrorW`, which Wine before 11.0 has only as a stub (CrossOver
/// 24 and 25, Apple's toolkit): calling it ends the process, so a refused
/// device would end the run without its reason. On Windows the message
/// also stays with the error.
pub fn error(code: windows::core::HRESULT, message: &str) -> windows::core::Error {
    tracing::error!("{message}");
    if on_wine() { windows::core::Error::from_hresult(code) } else { windows::core::Error::new(code, message) }
}

/// The macOS major version of a Darwin kernel release: Darwin 20 to 24
/// are macOS 11 to 15; from Darwin 25 Apple names the macOS by the year
/// (macOS 26 "Tahoe" is Darwin 25, macOS 27 Darwin 26).
pub fn macos_major(darwin_release: &str) -> Option<u32> {
    let major: u32 = darwin_release.trim().split('.').next()?.parse().ok()?;
    match major {
        20..=24 => Some(major - 9),
        25.. => Some(major + 1),
        _ => None,
    }
}

/// Apple's PCI vendor id, which its GPUs report where nothing hides it.
pub const APPLE_VENDOR: u32 = 0x106B;
/// AMD's PCI vendor id.
pub const AMD_VENDOR: u32 = 0x1002;

/// Whether an adapter (its vendor id and its name) is a Mac's GPU: Apple's
/// vendor id, a name that says Apple, or a name that says it only acts as
/// another card (D3DMetal's "AMD Compatibility Mode").
pub fn apple_gpu(vendor: u32, name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    vendor == APPLE_VENDOR || name.contains("apple") || name.contains("compatibility mode")
}

/// Whether the AMD Windows driver's workarounds are for this adapter: an
/// AMD vendor id that is not a Mac's GPU acting as one, and not under Wine
/// on macOS, where the driver is Apple's Metal whatever the adapter says.
pub fn amd_windows_driver(vendor: u32, name: &str, macos: bool) -> bool {
    vendor == AMD_VENDOR && !macos && !apple_gpu(vendor, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn darwin_releases_name_their_macos() {
        assert_eq!(macos_major("20.6.0"), Some(11));
        assert_eq!(macos_major("23.4.0"), Some(14));
        assert_eq!(macos_major("24.1.0"), Some(15));
        assert_eq!(macos_major("25.0.0"), Some(26));
        assert_eq!(macos_major(" 26.2.0 "), Some(27));
        assert_eq!(macos_major("19.6.0"), None);
        assert_eq!(macos_major(""), None);
        assert_eq!(macos_major("abc"), None);
    }

    #[test]
    fn only_a_real_radeon_on_windows_gets_the_amd_driver_workarounds() {
        assert!(amd_windows_driver(AMD_VENDOR, "AMD Radeon RX 7800 XT", false));
        // D3DMetal acting as an AMD card, named or not, on macOS.
        assert!(!amd_windows_driver(AMD_VENDOR, "AMD Compatibility Mode", false));
        assert!(!amd_windows_driver(AMD_VENDOR, "AMD Radeon RX 6800 XT", true));
        assert!(!amd_windows_driver(APPLE_VENDOR, "Apple A18 Pro", true));
        assert!(!amd_windows_driver(0x10DE, "NVIDIA GeForce RTX 4070", false));
    }

    #[test]
    fn apple_gpus_are_known_by_vendor_or_name() {
        assert!(apple_gpu(APPLE_VENDOR, ""));
        assert!(apple_gpu(AMD_VENDOR, "Apple M2 (AMD Compatibility Mode)"));
        assert!(apple_gpu(0, "apple a18 pro"));
        assert!(!apple_gpu(AMD_VENDOR, "AMD Radeon RX 9070 XT"));
    }

    #[test]
    fn a_wine_host_on_darwin_is_macos() {
        let host = WineHost { version: "9.0".into(), sysname: "Darwin".into(), release: "25.1.0".into() };
        assert!(host.is_macos());
        assert_eq!(host.macos_major(), Some(26));
        let linux = WineHost { version: "10.0".into(), sysname: "Linux".into(), release: "6.12.0".into() };
        assert!(!linux.is_macos());
        assert_eq!(linux.macos_major(), None);
    }
}
