//! The DXGI factory: the one adapter, swap chains for windows, and the
//! feature question the GPU layer asks (tearing).

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::Foundation::{E_INVALIDARG, HWND, LUID};
use windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_DESC;
use windows::Win32::Graphics::Dxgi::*;
use windows_core::{BOOL, GUID, HRESULT, IUnknown, IUnknownImpl, Ref, Result, implement};

use super::{Adapter, SwapChain, metal, query};

#[implement(IDXGIFactory6)]
pub struct Factory {
    flags: u32,
    /// `MakeWindowAssociation`'s window (kept to give back; macOS' own
    /// full screen does Alt+Enter's job).
    window: AtomicUsize,
}

impl Factory {
    pub(crate) fn create(flags: u32) -> IDXGIFactory6 {
        Factory { flags, window: AtomicUsize::new(0) }.into()
    }

    /// The adapter, as interface `riid`.
    fn adapter(this: &Factory_Impl, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        let adapter = Adapter::create(this.to_interface())?;
        query(&adapter, riid, out)
    }

    pub(crate) fn EnumAdapters(this: &Factory_Impl, adapter: u32) -> Result<IDXGIAdapter> {
        if adapter != 0 {
            return Err(DXGI_ERROR_NOT_FOUND.into());
        }
        Ok(Adapter::create(this.to_interface())?.into())
    }

    pub(crate) fn EnumAdapters1(this: &Factory_Impl, adapter: u32) -> Result<IDXGIAdapter1> {
        if adapter != 0 {
            return Err(DXGI_ERROR_NOT_FOUND.into());
        }
        Ok(Adapter::create(this.to_interface())?.into())
    }

    pub(crate) fn EnumAdapterByLuid(this: &Factory_Impl, luid: &LUID, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        let ours = metal::gpu_caps().map(|c| c.luid());
        if ours.is_none_or(|l| (l.LowPart, l.HighPart) != (luid.LowPart, luid.HighPart)) {
            return Err(DXGI_ERROR_NOT_FOUND.into());
        }
        Factory::adapter(this, riid, out)
    }

    pub(crate) fn EnumAdapterByGpuPreference(
        this: &Factory_Impl,
        adapter: u32,
        _preference: DXGI_GPU_PREFERENCE,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if adapter != 0 {
            return Err(DXGI_ERROR_NOT_FOUND.into());
        }
        Factory::adapter(this, riid, out)
    }

    pub(crate) fn CheckFeatureSupport(&self, feature: DXGI_FEATURE, data: *mut c_void, size: u32) -> Result<()> {
        // SAFETY: the caller's: `data` is `size` bytes.
        unsafe { crate::caps::check_dxgi(feature, data, size) }
    }

    pub(crate) fn MakeWindowAssociation(&self, window: HWND, _flags: DXGI_MWA_FLAGS) -> Result<()> {
        self.window.store(window.0 as usize, Ordering::Relaxed);
        Ok(())
    }

    pub(crate) fn GetWindowAssociation(&self) -> Result<HWND> {
        Ok(HWND(self.window.load(Ordering::Relaxed) as *mut c_void))
    }

    pub(crate) fn IsCurrent(&self) -> BOOL {
        BOOL(1)
    }

    pub(crate) fn GetCreationFlags(&self) -> DXGI_CREATE_FACTORY_FLAGS {
        DXGI_CREATE_FACTORY_FLAGS(self.flags)
    }

    pub(crate) fn CreateSwapChainForHwnd(
        this: &Factory_Impl,
        device: Ref<IUnknown>,
        window: HWND,
        desc: *const DXGI_SWAP_CHAIN_DESC1,
        _fullscreen: *const DXGI_SWAP_CHAIN_FULLSCREEN_DESC,
        _output: Ref<IDXGIOutput>,
    ) -> Result<IDXGISwapChain1> {
        if desc.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: the caller's: a swap chain description.
        let desc = unsafe { *desc };
        Ok(SwapChain::create(this.to_interface(), device.ok()?, window, desc)?.into())
    }

    /// The old way (`IDXGIFactory::CreateSwapChain`): the same swap chain from the older description.
    pub(crate) fn CreateSwapChain(
        this: &Factory_Impl,
        device: Ref<IUnknown>,
        desc: *const DXGI_SWAP_CHAIN_DESC,
        out: windows_core::OutRef<IDXGISwapChain>,
    ) -> HRESULT {
        if desc.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: the caller's: a swap chain description.
        let old = unsafe { *desc };
        let DXGI_MODE_DESC { Width, Height, Format, .. } = old.BufferDesc;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width,
            Height,
            Format,
            SampleDesc: old.SampleDesc,
            BufferUsage: old.BufferUsage,
            BufferCount: old.BufferCount,
            SwapEffect: old.SwapEffect,
            Flags: old.Flags,
            ..Default::default()
        };
        let made = device.ok().and_then(|device| SwapChain::create(this.to_interface(), device, old.OutputWindow, desc));
        match made {
            Ok(chain) => out.write(Some(chain.into())).into(),
            Err(e) => e.code(),
        }
    }
}
