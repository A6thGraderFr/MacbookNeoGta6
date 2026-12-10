//! The D3D12 device: one per process, over the GPU's `MTLDevice`. It makes
//! the other objects and answers what the GPU can do ([`crate::caps`]).

#![allow(non_snake_case)]

use std::ffi::c_void;

use objc2::runtime::ProtocolObject;
use objc2_metal::MTLDevice;
use windows::Win32::Foundation::{E_INVALIDARG, LUID};
use windows::Win32::Graphics::Direct3D12::*;
use windows_core::{GUID, IUnknownImpl, Ref, Result, implement};

use super::{Allocator, CommandList, DescriptorHeap, Fence, Queue, descriptors, metal, query};
use crate::caps::Caps;

#[implement(ID3D12Device14)]
pub struct Device {
    pub(crate) gpu: &'static ProtocolObject<dyn MTLDevice>,
    pub(crate) caps: &'static Caps,
}

impl Device {
    /// The device over `gpu` (made once: [`super::create_device`]).
    pub(crate) fn create(gpu: &'static ProtocolObject<dyn MTLDevice>) -> ID3D12Device {
        let caps = metal::gpu_caps().expect("the GPU's caps, asked once it is there");
        tracing::info!(
            gpu = %caps.name,
            apple_family = caps.apple_family,
            working_set_mb = caps.working_set >> 20,
            bc = caps.bc,
            "mac-loader-metal: D3D12 device over Metal"
        );
        let device: ID3D12Device14 = Device { gpu, caps }.into();
        device.into()
    }

    /// This device as its children hold it.
    fn me(this: &Device_Impl) -> ID3D12Device {
        this.to_interface::<ID3D12Device14>().into()
    }

    pub(crate) fn GetNodeCount(&self) -> u32 {
        1
    }

    pub(crate) fn GetAdapterLuid(&self) -> LUID {
        self.caps.luid()
    }

    /// The GPU never goes away under a Mac program.
    pub(crate) fn GetDeviceRemovedReason(&self) -> Result<()> {
        Ok(())
    }

    pub(crate) fn CheckFeatureSupport(&self, feature: D3D12_FEATURE, data: *mut c_void, size: u32) -> Result<()> {
        // SAFETY: the caller's: `data` is `size` bytes holding the feature's inputs.
        unsafe { crate::caps::check(self.caps, feature, data, size) }
    }

    pub(crate) fn CreateCommandQueue(
        this: &Device_Impl,
        desc: *const D3D12_COMMAND_QUEUE_DESC,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if desc.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: the caller's: a queue description.
        let queue = Queue::create(Device::me(this), this.gpu, unsafe { *desc })?;
        query(&queue, riid, out)
    }

    pub(crate) fn CreateCommandAllocator(
        this: &Device_Impl,
        kind: D3D12_COMMAND_LIST_TYPE,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        query(&Allocator::create(Device::me(this), kind), riid, out)
    }

    /// A list open for recording (on `allocator`).
    pub(crate) fn CreateCommandList(
        this: &Device_Impl,
        _node_mask: u32,
        kind: D3D12_COMMAND_LIST_TYPE,
        _allocator: Ref<ID3D12CommandAllocator>,
        _state: Ref<ID3D12PipelineState>,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        query(&CommandList::create(Device::me(this), kind, true), riid, out)
    }

    /// A list made closed (`ID3D12Device4`): `Reset` opens it.
    pub(crate) fn CreateCommandList1(
        this: &Device_Impl,
        _node_mask: u32,
        kind: D3D12_COMMAND_LIST_TYPE,
        _flags: D3D12_COMMAND_LIST_FLAGS,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        query(&CommandList::create(Device::me(this), kind, false), riid, out)
    }

    pub(crate) fn CreateFence(
        this: &Device_Impl,
        initial: u64,
        flags: D3D12_FENCE_FLAGS,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        query(&Fence::create(Device::me(this), this.gpu, initial, flags)?, riid, out)
    }

    pub(crate) fn CreateDescriptorHeap(
        this: &Device_Impl,
        desc: *const D3D12_DESCRIPTOR_HEAP_DESC,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if desc.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: the caller's: a heap description.
        query(&DescriptorHeap::create(Device::me(this), unsafe { *desc })?, riid, out)
    }

    pub(crate) fn GetDescriptorHandleIncrementSize(&self, _kind: D3D12_DESCRIPTOR_HEAP_TYPE) -> u32 {
        descriptors::INCREMENT
    }

    pub(crate) fn CreateRenderTargetView(
        &self,
        resource: Ref<ID3D12Resource>,
        desc: *const D3D12_RENDER_TARGET_VIEW_DESC,
        destination: &D3D12_CPU_DESCRIPTOR_HANDLE,
    ) {
        // SAFETY: the caller's: `desc` is null or a view description, `destination` a handle of one
        // of our heaps.
        unsafe { descriptors::render_target(resource.as_ref(), desc, *destination) };
    }
}
