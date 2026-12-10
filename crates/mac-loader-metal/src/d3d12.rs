//! The objects: D3D12's and DXGI's interfaces as Rust COM objects over Metal
//! (macOS).
//!
//! Each object is a struct with `#[implement(<its newest interface>)]`;
//! `stubs.rs` (written by `gen/stubs.py`) implements every method of its
//! interface chain, calling the object's own method of the same name where
//! it has one (in an `impl <Object>` block of its file) and answering the
//! rest as the API does when it cannot, logged once by name. A method that
//! needs the object as COM sees it (to hand itself to a child) takes
//! `this: &<Object>_Impl` in place of `&self`.
//!
//! The objects:
//! - [`Factory`] (`IDXGIFactory6`) and [`Adapter`] (`IDXGIAdapter4`);
//! - [`Device`] (`ID3D12Device14`), one per process as on Windows;
//! - [`Queue`] (`ID3D12CommandQueue`) over an `MTLCommandQueue`;
//! - [`Fence`] (`ID3D12Fence1`) over an `MTLSharedEvent`;
//! - [`Allocator`] and [`CommandList`] (`ID3D12GraphicsCommandList7`), which
//!   records and is played into a command buffer by the queue;
//! - [`DescriptorHeap`], whose handles are addresses of slots, and which
//!   keeps the shaders' entries of a shader-visible heap in an `MTLBuffer`;
//! - [`Resource`] (`ID3D12Resource2`) over an `MTLBuffer` or an
//!   `MTLTexture`, committed or placed in a [`Heap`] (`ID3D12Heap1`) over an
//!   `MTLHeap`;
//! - [`RootSignature`] (`ID3D12RootSignature`), the parsed blob;
//! - [`SwapChain`] (`IDXGISwapChain4`) over the window's `CAMetalLayer`.
//!
//! Every D3D12 and DXGI object in the process is one of these, so an
//! interface handed back in (a fence to `Signal`, lists to
//! `ExecuteCommandLists`) is turned back into the object with `AsImpl`.

use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::Mutex;

use windows::Win32::Foundation::{E_INVALIDARG, E_POINTER, S_FALSE, S_OK};
use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_UNSUPPORTED;
use windows_core::{GUID, Interface, Result};

mod adapter;
mod copy;
mod descriptors;
mod device;
mod factory;
mod fence;
mod heap;
mod list;
pub(crate) mod metal;
mod queue;
mod resource;
mod signature;
mod stubs;
mod swapchain;

#[allow(unused_imports)]
use self::{
    adapter::*, descriptors::*, device::*, factory::*, fence::*, heap::*, list::*, queue::*, resource::*, signature::*,
    swapchain::*,
};

pub use self::metal::gpu;

/// Writes `object` as interface `riid` to `out` (`QueryInterface`).
pub(crate) fn query(object: &impl Interface, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
    if out.is_null() || riid.is_null() {
        return Err(E_POINTER.into());
    }
    // SAFETY: `riid` names an interface and `out` is writable, as the caller's own caller promised.
    unsafe { object.query(riid, out) }.ok()
}

/// What a method not written yet does besides failing: says so, once per
/// method.
pub(crate) mod stub {
    use super::*;

    static SAID: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);

    /// Logs `name` (`ID3D12Device::CreateHeap`) the first time it is called.
    pub(crate) fn missing(name: &'static str) {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if said.get_or_insert_with(HashSet::new).insert(name) {
            tracing::warn!("mac-loader-metal: {name} is not written yet (Metal backend); it fails as the API does");
        }
    }

    /// Methods called so far that are not written yet, for the docs and tests.
    #[allow(dead_code)]
    pub(crate) fn said() -> Vec<&'static str> {
        let said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        let mut names: Vec<_> = said.iter().flatten().copied().collect();
        names.sort_unstable();
        names
    }
}

/// The process's device: D3D12 makes one per adapter and hands it out again.
static DEVICE: Mutex<Option<ID3D12Device>> = Mutex::new(None);

/// `D3D12CreateDevice(adapter, minimum level, riid, out)`. The adapter is
/// ours or none (the GPU is the only one); a level above
/// [`crate::caps::FEATURE_LEVEL`] fails with `DXGI_ERROR_UNSUPPORTED`; a
/// null `out` asks only whether the device can be made (`S_FALSE`).
///
/// # Safety
/// As `D3D12CreateDevice`: `riid` names an interface, `out` is null or
/// writable.
pub unsafe fn create_device(_adapter: *mut c_void, level: i32, riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if level > crate::caps::FEATURE_LEVEL.0 {
        tracing::warn!(level = format_args!("{level:#x}"), "mac-loader-metal: D3D12CreateDevice: feature level above 12_0");
        return DXGI_ERROR_UNSUPPORTED.0;
    }
    let Some(gpu) = metal::gpu() else {
        return DXGI_ERROR_UNSUPPORTED.0;
    };
    if out.is_null() {
        return S_FALSE.0;
    }
    if riid.is_null() {
        return E_INVALIDARG.0;
    }
    let device = {
        let mut kept = DEVICE.lock().unwrap_or_else(|e| e.into_inner());
        kept.get_or_insert_with(|| Device::create(gpu)).clone()
    };
    match query(&device, riid.cast(), out) {
        Ok(()) => S_OK.0,
        Err(e) => e.code().0,
    }
}

/// `CreateDXGIFactory2(flags, riid, out)`.
///
/// # Safety
/// As `CreateDXGIFactory2`.
pub unsafe fn create_factory(flags: u32, riid: *const c_void, out: *mut *mut c_void) -> i32 {
    if metal::gpu().is_none() {
        return DXGI_ERROR_UNSUPPORTED.0;
    }
    let factory = Factory::create(flags);
    match query(&factory, riid.cast(), out) {
        Ok(()) => S_OK.0,
        Err(e) => e.code().0,
    }
}

#[cfg(test)]
mod tests;

/// Frames the swap chains have shown, and dropped for want of a drawable
/// (the window hidden, the display asleep).
pub fn presents() -> (u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (swapchain::SHOWN.load(Relaxed), swapchain::DROPPED.load(Relaxed))
}

/// How many methods each object has written (or answered by a default) and
/// how many are not yet: `gen/stubs.py`'s count.
pub fn counts() -> &'static [(&'static str, usize, usize)] {
    stubs::COUNTS
}
