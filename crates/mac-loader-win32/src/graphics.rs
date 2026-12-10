//! The front door to the GPU: `D3D12CreateDevice`, `CreateDXGIFactory1`,
//! `CreateDXGIFactory2` and the root signature serializers
//! (`D3D12SerializeRootSignature`, `D3D12SerializeVersionedRootSignature`),
//! which Mac-Loader's GPU layer, its shader translator and its HLE modules
//! call through the `windows` crate.
//!
//! The functions are defined here, in the crate every one of Mac-Loader's
//! binaries links (tests included), so each crate's link finds them. What
//! answers them is the backend the program installs at its start: on a
//! Mac, D3D12 and DXGI over Metal (`mac_loader_metal::install`). Without
//! one, as in a crate's own tests, they fail as the stand-ins did:
//! `E_NOTIMPL`, logged once.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// `D3D12CreateDevice(adapter, minimum feature level, riid, out)`; `out` may be null (a check that the device
/// can be made: `S_FALSE`).
pub type CreateDevice = unsafe fn(adapter: *mut c_void, level: i32, riid: *const c_void, out: *mut *mut c_void) -> i32;

/// `CreateDXGIFactory2(flags, riid, out)` (`CreateDXGIFactory1` passes no flags).
pub type CreateFactory = unsafe fn(flags: u32, riid: *const c_void, out: *mut *mut c_void) -> i32;

/// `D3D12SerializeRootSignature(desc, version, blob, error)`: `error` may be null.
pub type SerializeRootSignature =
    unsafe fn(desc: *const c_void, version: i32, blob: *mut *mut c_void, error: *mut *mut c_void) -> i32;

/// `D3D12SerializeVersionedRootSignature(desc, blob, error)`: `error` may be null.
pub type SerializeVersionedRootSignature =
    unsafe fn(desc: *const c_void, blob: *mut *mut c_void, error: *mut *mut c_void) -> i32;

/// What answers the front door.
pub struct Backend {
    /// Its name, for the log.
    pub name: &'static str,
    pub create_device: CreateDevice,
    pub create_factory: CreateFactory,
    pub serialize_root_signature: SerializeRootSignature,
    pub serialize_versioned_root_signature: SerializeVersionedRootSignature,
}

static BACKEND: OnceLock<Backend> = OnceLock::new();

/// Installs the backend that answers `D3D12CreateDevice` and `CreateDXGIFactory*`; false if one was installed
/// already (the first stays).
pub fn install(backend: Backend) -> bool {
    let name = backend.name;
    let installed = BACKEND.set(backend).is_ok();
    if installed {
        tracing::info!(backend = name, "mac-loader-win32: D3D12 and DXGI answered by {name}");
    }
    installed
}

/// The installed backend's name, if there is one.
pub fn backend() -> Option<&'static str> {
    BACKEND.get().map(|b| b.name)
}

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

/// No backend: the call fails as the stand-ins do (logged once, `ERROR_CALL_NOT_IMPLEMENTED`).
fn none(name: &str, warned: &AtomicBool) -> i32 {
    crate::ensure_teb();
    if !warned.swap(true, Ordering::Relaxed) {
        tracing::warn!("mac-loader-win32: {name}: no GPU backend is installed (mac_loader_metal::install); E_NOTIMPL");
    }
    mac_loader_native::teb::set_last_error(crate::ERROR_CALL_NOT_IMPLEMENTED);
    E_NOTIMPL
}

/// # Safety
/// As `D3D12CreateDevice`: `riid` names an interface, `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn D3D12CreateDevice(
    adapter: *mut c_void,
    level: i32,
    riid: *const c_void,
    out: *mut *mut c_void,
) -> i32 {
    static WARNED: AtomicBool = AtomicBool::new(false);
    match BACKEND.get() {
        // SAFETY: the caller's arguments, passed on.
        Some(b) => unsafe { (b.create_device)(adapter, level, riid, out) },
        None => none("D3D12CreateDevice", &WARNED),
    }
}

/// # Safety
/// As `CreateDXGIFactory1`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateDXGIFactory1(riid: *const c_void, out: *mut *mut c_void) -> i32 {
    static WARNED: AtomicBool = AtomicBool::new(false);
    match BACKEND.get() {
        // SAFETY: the caller's arguments, passed on.
        Some(b) => unsafe { (b.create_factory)(0, riid, out) },
        None => none("CreateDXGIFactory1", &WARNED),
    }
}

/// # Safety
/// As `CreateDXGIFactory2`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateDXGIFactory2(flags: u32, riid: *const c_void, out: *mut *mut c_void) -> i32 {
    static WARNED: AtomicBool = AtomicBool::new(false);
    match BACKEND.get() {
        // SAFETY: the caller's arguments, passed on.
        Some(b) => unsafe { (b.create_factory)(flags, riid, out) },
        None => none("CreateDXGIFactory2", &WARNED),
    }
}

/// # Safety
/// As `D3D12SerializeRootSignature`: `desc` a description, `blob` writable, `error` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn D3D12SerializeRootSignature(
    desc: *const c_void,
    version: i32,
    blob: *mut *mut c_void,
    error: *mut *mut c_void,
) -> i32 {
    static WARNED: AtomicBool = AtomicBool::new(false);
    match BACKEND.get() {
        // SAFETY: the caller's arguments, passed on.
        Some(b) => unsafe { (b.serialize_root_signature)(desc, version, blob, error) },
        None => none("D3D12SerializeRootSignature", &WARNED),
    }
}

/// # Safety
/// As `D3D12SerializeVersionedRootSignature`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn D3D12SerializeVersionedRootSignature(
    desc: *const c_void,
    blob: *mut *mut c_void,
    error: *mut *mut c_void,
) -> i32 {
    static WARNED: AtomicBool = AtomicBool::new(false);
    match BACKEND.get() {
        // SAFETY: the caller's arguments, passed on.
        Some(b) => unsafe { (b.serialize_versioned_root_signature)(desc, blob, error) },
        None => none("D3D12SerializeVersionedRootSignature", &WARNED),
    }
}
