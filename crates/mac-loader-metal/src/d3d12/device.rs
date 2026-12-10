//! The D3D12 device: one per process, over the GPU's `MTLDevice`. It makes
//! the other objects, writes descriptors, and answers what the GPU can do
//! ([`crate::caps`]) and how resources are laid out ([`crate::layout`]).

#![allow(non_snake_case)]

use std::ffi::c_void;

use objc2::runtime::ProtocolObject;
use objc2_metal::MTLDevice;
use windows::Win32::Foundation::{E_INVALIDARG, LUID, S_FALSE};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows_core::{GUID, IUnknownImpl, Ref, Result, implement};

use super::{
    Allocator, CommandList, DescriptorHeap, Fence, Heap, Queue, Resource, RootSignature, descriptors, metal, query,
    resource,
};
use crate::caps::Caps;
use crate::layout::{self, Storage};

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
        query(&DescriptorHeap::create(Device::me(this), this.gpu, unsafe { *desc })?, riid, out)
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

    pub(crate) fn CreateDepthStencilView(
        &self,
        resource: Ref<ID3D12Resource>,
        desc: *const D3D12_DEPTH_STENCIL_VIEW_DESC,
        destination: &D3D12_CPU_DESCRIPTOR_HANDLE,
    ) {
        // SAFETY: as for render target views.
        unsafe { descriptors::depth_stencil(resource.as_ref(), desc, *destination) };
    }

    pub(crate) fn CreateShaderResourceView(
        &self,
        resource: Ref<ID3D12Resource>,
        desc: *const D3D12_SHADER_RESOURCE_VIEW_DESC,
        destination: &D3D12_CPU_DESCRIPTOR_HANDLE,
    ) {
        // SAFETY: as for render target views.
        unsafe { descriptors::shader_resource(resource.as_ref(), desc, *destination) };
    }

    pub(crate) fn CreateUnorderedAccessView(
        &self,
        resource: Ref<ID3D12Resource>,
        counter: Ref<ID3D12Resource>,
        desc: *const D3D12_UNORDERED_ACCESS_VIEW_DESC,
        destination: &D3D12_CPU_DESCRIPTOR_HANDLE,
    ) {
        // SAFETY: as for render target views.
        unsafe { descriptors::unordered_access(resource.as_ref(), counter.as_ref(), desc, *destination) };
    }

    pub(crate) fn CreateConstantBufferView(
        &self,
        desc: *const D3D12_CONSTANT_BUFFER_VIEW_DESC,
        destination: &D3D12_CPU_DESCRIPTOR_HANDLE,
    ) {
        // SAFETY: as for render target views.
        unsafe { descriptors::constant_buffer(desc, *destination) };
    }

    pub(crate) fn CreateSampler(&self, desc: *const D3D12_SAMPLER_DESC, destination: &D3D12_CPU_DESCRIPTOR_HANDLE) {
        // SAFETY: the caller's: a sampler description, and a handle of one of our heaps.
        if let Some(desc) = unsafe { desc.as_ref() } {
            unsafe { descriptors::sampler(&descriptors::sampler2(desc), *destination) };
        }
    }

    pub(crate) fn CreateSampler2(&self, desc: *const D3D12_SAMPLER_DESC2, destination: &D3D12_CPU_DESCRIPTOR_HANDLE) {
        // SAFETY: as above.
        if let Some(desc) = unsafe { desc.as_ref() } {
            unsafe { descriptors::sampler(desc, *destination) };
        }
    }

    pub(crate) fn CopyDescriptorsSimple(
        &self,
        count: u32,
        destination: &D3D12_CPU_DESCRIPTOR_HANDLE,
        source: &D3D12_CPU_DESCRIPTOR_HANDLE,
        _kind: D3D12_DESCRIPTOR_HEAP_TYPE,
    ) {
        // SAFETY: the caller's: `count` descriptors from each, in heaps that are alive.
        unsafe { descriptors::copy(*destination, *source, count) };
    }

    /// Ranges of descriptors to ranges: both sides' descriptors in order
    /// (a range's size null for ranges of one).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn CopyDescriptors(
        &self,
        destination_count: u32,
        destination_starts: *const D3D12_CPU_DESCRIPTOR_HANDLE,
        destination_sizes: *const u32,
        source_count: u32,
        source_starts: *const D3D12_CPU_DESCRIPTOR_HANDLE,
        source_sizes: *const u32,
        _kind: D3D12_DESCRIPTOR_HEAP_TYPE,
    ) {
        /// Every handle of the ranges, in order.
        ///
        /// # Safety
        /// `starts` has `count` handles, `sizes` is null or has `count` sizes.
        unsafe fn handles(
            count: u32,
            starts: *const D3D12_CPU_DESCRIPTOR_HANDLE,
            sizes: *const u32,
        ) -> impl Iterator<Item = D3D12_CPU_DESCRIPTOR_HANDLE> {
            let step = descriptors::INCREMENT as usize;
            (0..count as usize).flat_map(move |r| {
                // SAFETY: the caller's.
                let (start, size) = unsafe { (*starts.add(r), if sizes.is_null() { 1 } else { *sizes.add(r) }) };
                (0..size as usize).map(move |i| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start.ptr + i * step })
            })
        }
        if destination_starts.is_null() || source_starts.is_null() {
            return;
        }
        // SAFETY: the caller's: the ranges as D3D12 takes them, in heaps that are alive.
        unsafe {
            let destinations = handles(destination_count, destination_starts, destination_sizes);
            for (destination, source) in destinations.zip(handles(source_count, source_starts, source_sizes)) {
                descriptors::copy(destination, source, 1);
            }
        }
    }

    /// A committed resource made, and handed out as `riid`; a null `out`
    /// asks only whether it can be made (`S_FALSE`).
    fn committed(
        this: &Device_Impl,
        heap: *const D3D12_HEAP_PROPERTIES,
        flags: D3D12_HEAP_FLAGS,
        desc: &D3D12_RESOURCE_DESC1,
        castable: &[DXGI_FORMAT],
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the caller's: null or heap properties.
        let Some(heap) = (unsafe { heap.as_ref() }) else {
            return Err(E_INVALIDARG.into());
        };
        let resource = Resource::committed(Device::me(this), this.gpu, heap, flags, desc, !castable.is_empty())?;
        if out.is_null() {
            return Err(S_FALSE.into());
        }
        query(&resource, riid, out)
    }

    /// A placed resource, as [`Device::committed`].
    #[allow(clippy::too_many_arguments)]
    fn placed(
        this: &Device_Impl,
        heap: Ref<ID3D12Heap>,
        offset: u64,
        desc: &D3D12_RESOURCE_DESC1,
        castable: &[DXGI_FORMAT],
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        let heap = heap.ok()?.clone();
        let resource = Resource::placed(Device::me(this), this.gpu, heap, offset, desc, !castable.is_empty())?;
        if out.is_null() {
            return Err(S_FALSE.into());
        }
        query(&resource, riid, out)
    }

    /// `desc` (an old description) as the new one, or E_INVALIDARG.
    fn desc1(desc: *const D3D12_RESOURCE_DESC) -> Result<D3D12_RESOURCE_DESC1> {
        // SAFETY: the caller's caller's: null or a description.
        unsafe { desc.as_ref() }.map(layout::desc1).ok_or(E_INVALIDARG.into())
    }

    /// The castable formats a resource is made with.
    ///
    /// # Safety
    /// `formats` is null or has `count` formats.
    unsafe fn castable<'a>(count: u32, formats: *const DXGI_FORMAT) -> &'a [DXGI_FORMAT] {
        if formats.is_null() || count == 0 {
            return &[];
        }
        // SAFETY: the caller's.
        unsafe { std::slice::from_raw_parts(formats, count as usize) }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn CreateCommittedResource(
        this: &Device_Impl,
        heap: *const D3D12_HEAP_PROPERTIES,
        flags: D3D12_HEAP_FLAGS,
        desc: *const D3D12_RESOURCE_DESC,
        _state: D3D12_RESOURCE_STATES,
        _clear: *const D3D12_CLEAR_VALUE,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        Device::committed(this, heap, flags, &Device::desc1(desc)?, &[], riid, out)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn CreateCommittedResource1(
        this: &Device_Impl,
        heap: *const D3D12_HEAP_PROPERTIES,
        flags: D3D12_HEAP_FLAGS,
        desc: *const D3D12_RESOURCE_DESC,
        _state: D3D12_RESOURCE_STATES,
        _clear: *const D3D12_CLEAR_VALUE,
        _session: Ref<ID3D12ProtectedResourceSession>,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        Device::committed(this, heap, flags, &Device::desc1(desc)?, &[], riid, out)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn CreateCommittedResource2(
        this: &Device_Impl,
        heap: *const D3D12_HEAP_PROPERTIES,
        flags: D3D12_HEAP_FLAGS,
        desc: *const D3D12_RESOURCE_DESC1,
        _state: D3D12_RESOURCE_STATES,
        _clear: *const D3D12_CLEAR_VALUE,
        _session: Ref<ID3D12ProtectedResourceSession>,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the caller's: null or a description.
        let desc = unsafe { desc.as_ref() }.ok_or(windows_core::Error::from(E_INVALIDARG))?;
        Device::committed(this, heap, flags, desc, &[], riid, out)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn CreateCommittedResource3(
        this: &Device_Impl,
        heap: *const D3D12_HEAP_PROPERTIES,
        flags: D3D12_HEAP_FLAGS,
        desc: *const D3D12_RESOURCE_DESC1,
        _layout: D3D12_BARRIER_LAYOUT,
        _clear: *const D3D12_CLEAR_VALUE,
        _session: Ref<ID3D12ProtectedResourceSession>,
        castable_count: u32,
        castable: *const DXGI_FORMAT,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the caller's: null or a description, and the castable formats.
        let (desc, castable) = unsafe { (desc.as_ref(), Device::castable(castable_count, castable)) };
        let desc = desc.ok_or(windows_core::Error::from(E_INVALIDARG))?;
        Device::committed(this, heap, flags, desc, castable, riid, out)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn CreatePlacedResource(
        this: &Device_Impl,
        heap: Ref<ID3D12Heap>,
        offset: u64,
        desc: *const D3D12_RESOURCE_DESC,
        _state: D3D12_RESOURCE_STATES,
        _clear: *const D3D12_CLEAR_VALUE,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        Device::placed(this, heap, offset, &Device::desc1(desc)?, &[], riid, out)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn CreatePlacedResource1(
        this: &Device_Impl,
        heap: Ref<ID3D12Heap>,
        offset: u64,
        desc: *const D3D12_RESOURCE_DESC1,
        _state: D3D12_RESOURCE_STATES,
        _clear: *const D3D12_CLEAR_VALUE,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the caller's: null or a description.
        let desc = unsafe { desc.as_ref() }.ok_or(windows_core::Error::from(E_INVALIDARG))?;
        Device::placed(this, heap, offset, desc, &[], riid, out)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn CreatePlacedResource2(
        this: &Device_Impl,
        heap: Ref<ID3D12Heap>,
        offset: u64,
        desc: *const D3D12_RESOURCE_DESC1,
        _layout: D3D12_BARRIER_LAYOUT,
        _clear: *const D3D12_CLEAR_VALUE,
        castable_count: u32,
        castable: *const DXGI_FORMAT,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the caller's: null or a description, and the castable formats.
        let (desc, castable) = unsafe { (desc.as_ref(), Device::castable(castable_count, castable)) };
        let desc = desc.ok_or(windows_core::Error::from(E_INVALIDARG))?;
        Device::placed(this, heap, offset, desc, castable, riid, out)
    }

    pub(crate) fn CreateHeap(
        this: &Device_Impl,
        desc: *const D3D12_HEAP_DESC,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the caller's: null or a heap description.
        let desc = unsafe { desc.as_ref() }.ok_or(windows_core::Error::from(E_INVALIDARG))?;
        let heap = Heap::create(Device::me(this), this.gpu, *desc)?;
        if out.is_null() {
            return Err(S_FALSE.into());
        }
        query(&heap, riid, out)
    }

    pub(crate) fn CreateHeap1(
        this: &Device_Impl,
        desc: *const D3D12_HEAP_DESC,
        _session: Ref<ID3D12ProtectedResourceSession>,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        Device::CreateHeap(this, desc, riid, out)
    }

    pub(crate) fn CreateRootSignature(
        this: &Device_Impl,
        _node_mask: u32,
        blob: *const c_void,
        size: usize,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if blob.is_null() || size == 0 {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: the caller's: `size` bytes.
        let blob = unsafe { std::slice::from_raw_parts(blob.cast::<u8>(), size) };
        query(&RootSignature::create(Device::me(this), blob)?, riid, out)
    }

    /// Where a resource of `desc` goes in a heap: its size and alignment.
    /// None for a description D3D12 refuses.
    fn allocation(&self, desc: &D3D12_RESOURCE_DESC1, views: bool) -> Option<(u64, u64)> {
        if layout::is_buffer(desc) {
            return (desc.Width > 0).then(|| layout::buffer_allocation(desc));
        }
        let td = resource::texture_descriptor(self.gpu, desc, Storage::Private, views)?;
        let need = self.gpu.heapTextureSizeAndAlignWithDescriptor(&td);
        let align = (need.align as u64).max(layout::default_alignment(desc));
        Some((layout::align(need.size as u64, align), align))
    }

    /// `GetResourceAllocationInfo` and its successors: the resources one
    /// after the other, each at its alignment; each one's place in `each`
    /// where it is not null. A size of `u64::MAX` for a description D3D12
    /// refuses.
    ///
    /// # Safety
    /// `each` is null or has room for every description's.
    unsafe fn allocations(
        &self,
        descs: impl Iterator<Item = (D3D12_RESOURCE_DESC1, bool)>,
        each: *mut D3D12_RESOURCE_ALLOCATION_INFO1,
    ) -> D3D12_RESOURCE_ALLOCATION_INFO {
        let (mut end, mut alignment) = (0, layout::RESOURCE);
        for (i, (desc, views)) in descs.enumerate() {
            let Some((size, align)) = self.allocation(&desc, views) else {
                return D3D12_RESOURCE_ALLOCATION_INFO { SizeInBytes: u64::MAX, Alignment: layout::RESOURCE };
            };
            let offset = layout::align(end, align);
            if !each.is_null() {
                // SAFETY: the caller's.
                unsafe {
                    *each.add(i) =
                        D3D12_RESOURCE_ALLOCATION_INFO1 { Offset: offset, Alignment: align, SizeInBytes: size }
                };
            }
            end = offset + size;
            alignment = alignment.max(align);
        }
        D3D12_RESOURCE_ALLOCATION_INFO { SizeInBytes: end, Alignment: alignment }
    }

    /// The descriptions at `descs`, as the new ones.
    ///
    /// # Safety
    /// `descs` has `count` descriptions.
    unsafe fn descs<'a>(
        count: u32,
        descs: *const D3D12_RESOURCE_DESC,
    ) -> impl Iterator<Item = (D3D12_RESOURCE_DESC1, bool)> + 'a {
        // SAFETY: the caller's.
        (0..count as usize).map(move |i| (layout::desc1(unsafe { &*descs.add(i) }), false))
    }

    pub(crate) fn GetResourceAllocationInfo(
        &self,
        _visible: u32,
        count: u32,
        descs: *const D3D12_RESOURCE_DESC,
    ) -> D3D12_RESOURCE_ALLOCATION_INFO {
        // SAFETY: the caller's: `count` descriptions.
        unsafe { self.allocations(Device::descs(count, descs), std::ptr::null_mut()) }
    }

    pub(crate) fn GetResourceAllocationInfo1(
        &self,
        _visible: u32,
        count: u32,
        descs: *const D3D12_RESOURCE_DESC,
        each: *mut D3D12_RESOURCE_ALLOCATION_INFO1,
    ) -> D3D12_RESOURCE_ALLOCATION_INFO {
        // SAFETY: the caller's: `count` descriptions, and room for each's place.
        unsafe { self.allocations(Device::descs(count, descs), each) }
    }

    pub(crate) fn GetResourceAllocationInfo2(
        &self,
        _visible: u32,
        count: u32,
        descs: *const D3D12_RESOURCE_DESC1,
        each: *mut D3D12_RESOURCE_ALLOCATION_INFO1,
    ) -> D3D12_RESOURCE_ALLOCATION_INFO {
        // SAFETY: as above.
        let descs = (0..count as usize).map(|i| (unsafe { *descs.add(i) }, false));
        unsafe { self.allocations(descs, each) }
    }

    pub(crate) fn GetResourceAllocationInfo3(
        &self,
        _visible: u32,
        count: u32,
        descs: *const D3D12_RESOURCE_DESC1,
        castable_counts: *const u32,
        _castable: *const *const DXGI_FORMAT,
        each: *mut D3D12_RESOURCE_ALLOCATION_INFO1,
    ) -> D3D12_RESOURCE_ALLOCATION_INFO {
        // SAFETY: as above, and a count of castable formats for each (or null).
        let descs = (0..count as usize)
            .map(|i| unsafe { (*descs.add(i), !castable_counts.is_null() && *castable_counts.add(i) > 0) });
        unsafe { self.allocations(descs, each) }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn GetCopyableFootprints(
        &self,
        desc: *const D3D12_RESOURCE_DESC,
        first: u32,
        count: u32,
        base: u64,
        layouts: *mut D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        rows: *mut u32,
        row_sizes: *mut u64,
        total: *mut u64,
    ) {
        // SAFETY: the caller's: a description, and room for `count` of each output that is not null.
        if let Some(desc) = unsafe { desc.as_ref() } {
            unsafe {
                layout::write_footprints(&layout::desc1(desc), first, count, base, layouts, rows, row_sizes, total)
            };
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn GetCopyableFootprints1(
        &self,
        desc: *const D3D12_RESOURCE_DESC1,
        first: u32,
        count: u32,
        base: u64,
        layouts: *mut D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        rows: *mut u32,
        row_sizes: *mut u64,
        total: *mut u64,
    ) {
        // SAFETY: as above.
        if let Some(desc) = unsafe { desc.as_ref() } {
            unsafe { layout::write_footprints(desc, first, count, base, layouts, rows, row_sizes, total) };
        }
    }
}
