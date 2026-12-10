//! The DXGI adapter: the Mac's one GPU, its name and LUID, and its unified
//! memory as the video memory budget.

#![allow(non_snake_case)]

use std::ffi::c_void;

use objc2_metal::MTLDevice;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Dxgi::*;
use windows_core::{GUID, Result, implement};

use super::{metal, query};
use crate::caps::{APPLE, Caps};

#[implement(IDXGIAdapter4)]
pub struct Adapter {
    factory: IDXGIFactory6,
    caps: &'static Caps,
}

impl Adapter {
    pub(crate) fn create(factory: IDXGIFactory6) -> Result<IDXGIAdapter4> {
        let caps = metal::gpu_caps().ok_or(windows_core::Error::from(DXGI_ERROR_NOT_FOUND))?;
        Ok(Adapter { factory, caps }.into())
    }

    pub(crate) fn GetParent(&self, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        query(&self.factory, riid, out)
    }

    fn desc3(&self) -> DXGI_ADAPTER_DESC3 {
        DXGI_ADAPTER_DESC3 {
            Description: self.caps.description(),
            VendorId: APPLE,
            // The GPU's memory is the Mac's; what it may use is reported as its own, as a
            // game reads a card's.
            DedicatedVideoMemory: self.caps.working_set as usize,
            AdapterLuid: self.caps.luid(),
            ..Default::default()
        }
    }

    pub(crate) fn GetDesc(&self) -> Result<DXGI_ADAPTER_DESC> {
        let d = self.desc3();
        Ok(DXGI_ADAPTER_DESC {
            Description: d.Description,
            VendorId: d.VendorId,
            DeviceId: d.DeviceId,
            SubSysId: d.SubSysId,
            Revision: d.Revision,
            DedicatedVideoMemory: d.DedicatedVideoMemory,
            DedicatedSystemMemory: d.DedicatedSystemMemory,
            SharedSystemMemory: d.SharedSystemMemory,
            AdapterLuid: d.AdapterLuid,
        })
    }

    pub(crate) fn GetDesc1(&self) -> Result<DXGI_ADAPTER_DESC1> {
        let d = self.desc3();
        Ok(DXGI_ADAPTER_DESC1 {
            Description: d.Description,
            VendorId: d.VendorId,
            DeviceId: d.DeviceId,
            SubSysId: d.SubSysId,
            Revision: d.Revision,
            DedicatedVideoMemory: d.DedicatedVideoMemory,
            DedicatedSystemMemory: d.DedicatedSystemMemory,
            SharedSystemMemory: d.SharedSystemMemory,
            AdapterLuid: d.AdapterLuid,
            Flags: 0,
        })
    }

    pub(crate) fn GetDesc2(&self) -> Result<DXGI_ADAPTER_DESC2> {
        let d = self.desc3();
        Ok(DXGI_ADAPTER_DESC2 {
            Description: d.Description,
            VendorId: d.VendorId,
            DeviceId: d.DeviceId,
            SubSysId: d.SubSysId,
            Revision: d.Revision,
            DedicatedVideoMemory: d.DedicatedVideoMemory,
            DedicatedSystemMemory: d.DedicatedSystemMemory,
            SharedSystemMemory: d.SharedSystemMemory,
            AdapterLuid: d.AdapterLuid,
            ..Default::default()
        })
    }

    pub(crate) fn GetDesc3(&self) -> Result<DXGI_ADAPTER_DESC3> {
        Ok(self.desc3())
    }

    /// No outputs yet (the screen's modes and HDR come later): the GPU layer's search ends at once.
    pub(crate) fn EnumOutputs(&self, _output: u32) -> Result<IDXGIOutput> {
        Err(DXGI_ERROR_NOT_FOUND.into())
    }

    /// The budget: what Metal recommends the GPU keep in use; in use: what it has. All of it is the
    /// GPU's "local" memory (one pool, shared with the CPU); the "non-local" group is empty.
    pub(crate) fn QueryVideoMemoryInfo(
        &self,
        node: u32,
        group: DXGI_MEMORY_SEGMENT_GROUP,
        info: *mut DXGI_QUERY_VIDEO_MEMORY_INFO,
    ) -> Result<()> {
        if node != 0 || info.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let local = group == DXGI_MEMORY_SEGMENT_GROUP_LOCAL;
        let in_use = match metal::gpu() {
            Some(gpu) if local => gpu.currentAllocatedSize() as u64,
            _ => 0,
        };
        let budget = if local { self.caps.working_set } else { 0 };
        // SAFETY: the caller's: a structure to fill.
        unsafe {
            info.write(DXGI_QUERY_VIDEO_MEMORY_INFO {
                Budget: budget,
                CurrentUsage: in_use,
                AvailableForReservation: budget / 2,
                CurrentReservation: 0,
            })
        };
        Ok(())
    }
}
