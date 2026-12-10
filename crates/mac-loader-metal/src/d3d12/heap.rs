//! Heaps (`CreateHeap`) over placement `MTLHeap`s, which resources are
//! placed in at the offsets the title gives (`CreatePlacedResource`), as on
//! Windows.
//!
//! The heaps track hazards (`MTLHazardTrackingModeTracked`): Metal then
//! orders the GPU's work on the heap's resources as it does on committed
//! ones, taking the heap as one resource. That is coarse but safe while
//! barriers need nothing (see `list`); with M5's draws, heaps go untracked
//! and the title's barriers become Metal's.

#![allow(non_snake_case)]

use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLDevice, MTLHazardTrackingMode, MTLHeap, MTLHeapDescriptor, MTLHeapType};
use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
use windows::Win32::Graphics::Direct3D12::*;
use windows_core::Result;

use super::metal::{self, Shared};
use super::resource;
use crate::layout::{self, Storage};

#[windows_core::implement(ID3D12Heap1)]
pub struct Heap {
    pub(crate) device: ID3D12Device,
    desc: D3D12_HEAP_DESC,
    pub(crate) storage: Storage,
    pub(crate) heap: Shared<ProtocolObject<dyn MTLHeap>>,
}

impl Heap {
    pub(crate) fn create(
        device: ID3D12Device,
        gpu: &ProtocolObject<dyn MTLDevice>,
        mut desc: D3D12_HEAP_DESC,
    ) -> Result<ID3D12Heap1> {
        let Some(storage) = layout::storage(&desc.Properties) else {
            return Err(E_INVALIDARG.into());
        };
        if desc.Alignment == 0 {
            desc.Alignment = layout::RESOURCE;
        }
        if desc.SizeInBytes == 0 || ![layout::RESOURCE, layout::MSAA_RESOURCE].contains(&desc.Alignment) {
            return Err(E_INVALIDARG.into());
        }
        let size = usize::try_from(desc.SizeInBytes).map_err(|_| windows_core::Error::from(E_OUTOFMEMORY))?;
        let hd = MTLHeapDescriptor::new();
        hd.setType(MTLHeapType::Placement);
        hd.setSize(size);
        let (storage_mode, cache_mode) = resource::modes(storage);
        hd.setStorageMode(storage_mode);
        hd.setCpuCacheMode(cache_mode);
        hd.setHazardTrackingMode(MTLHazardTrackingMode::Tracked);
        let heap = gpu.newHeapWithDescriptor(&hd).ok_or(windows_core::Error::from(E_OUTOFMEMORY))?;
        Ok(Heap { device, desc, storage, heap: Shared(heap) }.into())
    }

    pub(crate) fn GetDesc(&self) -> D3D12_HEAP_DESC {
        self.desc
    }

    pub(crate) fn SetName(&self, name: &windows_core::PCWSTR) -> Result<()> {
        self.heap.setLabel(metal::label(name).as_deref());
        Ok(())
    }
}
