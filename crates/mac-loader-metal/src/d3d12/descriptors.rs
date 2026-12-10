//! Descriptor heaps and the views written into them.
//!
//! A heap is an array of [`Slot`]s; a CPU descriptor handle is a slot's
//! address (the heap's start plus the index times [`INCREMENT`]), as on
//! Windows where it is an address in the driver's memory. A view written
//! there (`CreateRenderTargetView`) is the texture it shows and which part;
//! a command that takes the handle (`ClearRenderTargetView`) reads it back.
//!
//! So far: render target views. Shader-visible heaps get Metal argument
//! buffers with M3, and their GPU handles with them.

#![allow(non_snake_case)]

use std::sync::Mutex;

use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLPixelFormat, MTLTexture};
use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
use windows_core::{AsImpl, Interface, Result};

use super::Resource;
use super::metal::Shared;
use crate::format;

/// A render target view: the texture (a view of the resource's, where the
/// format differs) and the mip level and array slice drawn to.
#[derive(Clone, Debug)]
pub struct RenderTarget {
    pub texture: Shared<ProtocolObject<dyn MTLTexture>>,
    pub level: u32,
    pub slice: u32,
}

/// A descriptor.
#[derive(Clone, Debug, Default)]
pub enum View {
    /// Nothing written (or a null view).
    #[default]
    None,
    RenderTarget(RenderTarget),
}

/// One descriptor's place in a heap.
#[derive(Default)]
pub struct Slot {
    view: Mutex<View>,
}

/// The distance between two handles, for every heap type.
pub const INCREMENT: u32 = size_of::<Slot>() as u32;

/// The most descriptors a heap may have (D3D12's tier 3 limit for a
/// shader-visible CBV/SRV/UAV heap).
const MOST: u32 = 1_000_000;

#[windows_core::implement(ID3D12DescriptorHeap)]
pub struct DescriptorHeap {
    pub(crate) device: ID3D12Device,
    desc: D3D12_DESCRIPTOR_HEAP_DESC,
    slots: Box<[Slot]>,
}

impl DescriptorHeap {
    pub(crate) fn create(device: ID3D12Device, desc: D3D12_DESCRIPTOR_HEAP_DESC) -> Result<ID3D12DescriptorHeap> {
        if desc.NumDescriptors == 0 || desc.NumDescriptors > MOST {
            return Err(E_INVALIDARG.into());
        }
        let mut slots = Vec::new();
        slots.try_reserve_exact(desc.NumDescriptors as usize).map_err(|_| windows_core::Error::from(E_OUTOFMEMORY))?;
        slots.resize_with(desc.NumDescriptors as usize, Slot::default);
        Ok(DescriptorHeap { device, desc, slots: slots.into_boxed_slice() }.into())
    }

    pub(crate) fn GetDesc(&self) -> D3D12_DESCRIPTOR_HEAP_DESC {
        self.desc
    }

    pub(crate) fn GetCPUDescriptorHandleForHeapStart(&self) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.slots.as_ptr() as usize }
    }

    /// For now the same address (shader-visible heaps get theirs with M3).
    pub(crate) fn GetGPUDescriptorHandleForHeapStart(&self) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.slots.as_ptr() as u64 }
    }
}

/// The slot behind a CPU handle.
///
/// # Safety
/// `handle` is a handle of a heap that is still alive (D3D12's own rule).
unsafe fn slot<'a>(handle: D3D12_CPU_DESCRIPTOR_HANDLE) -> Option<&'a Slot> {
    if handle.ptr == 0 || !handle.ptr.is_multiple_of(align_of::<Slot>()) {
        return None;
    }
    // SAFETY: the caller's.
    Some(unsafe { &*(handle.ptr as *const Slot) })
}

/// The view at `handle`.
///
/// # Safety
/// As [`slot`].
pub unsafe fn read(handle: D3D12_CPU_DESCRIPTOR_HANDLE) -> View {
    // SAFETY: the caller's.
    match unsafe { slot(handle) } {
        Some(slot) => slot.view.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        None => View::None,
    }
}

/// `CreateRenderTargetView`: writes a view of `resource` (a null view for
/// none) at `destination`.
///
/// # Safety
/// `desc` is null or a view description; `destination` a handle of a heap
/// that is alive.
pub unsafe fn render_target(
    resource: Option<&ID3D12Resource>,
    desc: *const D3D12_RENDER_TARGET_VIEW_DESC,
    destination: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    // SAFETY: the caller's.
    let Some(slot) = (unsafe { slot(destination) }) else { return };
    // SAFETY: the caller's.
    let desc = unsafe { desc.as_ref() };
    let view = resource.and_then(|resource| view(resource, desc)).map_or(View::None, View::RenderTarget);
    *slot.view.lock().unwrap_or_else(|e| e.into_inner()) = view;
}

/// A render target view of `resource` as `desc` describes it (or all of
/// its first mip level, in its own format).
fn view(resource: &ID3D12Resource, desc: Option<&D3D12_RENDER_TARGET_VIEW_DESC>) -> Option<RenderTarget> {
    let resource = resource.cast::<ID3D12Resource2>().ok()?;
    // SAFETY: every resource in the process is ours.
    let texture = unsafe { AsImpl::<Resource>::as_impl(&resource) }.texture.clone()?;
    let Some(desc) = desc else {
        return Some(RenderTarget { texture, level: 0, slice: 0 });
    };
    // SAFETY: each arm reads the member `ViewDimension` says is there.
    let (level, slice) = unsafe {
        match desc.ViewDimension {
            D3D12_RTV_DIMENSION_TEXTURE2D => (desc.Anonymous.Texture2D.MipSlice, 0),
            D3D12_RTV_DIMENSION_TEXTURE2DARRAY => {
                (desc.Anonymous.Texture2DArray.MipSlice, desc.Anonymous.Texture2DArray.FirstArraySlice)
            }
            D3D12_RTV_DIMENSION_TEXTURE2DMS => (0, 0),
            D3D12_RTV_DIMENSION_TEXTURE2DMSARRAY => (0, desc.Anonymous.Texture2DMSArray.FirstArraySlice),
            D3D12_RTV_DIMENSION_TEXTURE3D => (desc.Anonymous.Texture3D.MipSlice, desc.Anonymous.Texture3D.FirstWSlice),
            _ => {
                super::stub::missing("ID3D12Device::CreateRenderTargetView (this view dimension)");
                return None;
            }
        }
    };
    // A view in another format of the texture's family: a Metal texture view.
    let texture = match format::get(desc.Format) {
        Some(f) if desc.Format != DXGI_FORMAT_UNKNOWN && f.metal != texture.pixelFormat().0 as u64 => {
            let pixel_format = MTLPixelFormat(f.metal as usize);
            Shared(texture.newTextureViewWithPixelFormat(pixel_format)?)
        }
        _ => texture,
    };
    Some(RenderTarget { texture, level, slice })
}
