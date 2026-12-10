//! Resources: buffers over `MTLBuffer`, textures over `MTLTexture`.
//!
//! A committed resource (`CreateCommittedResource`) has memory of its own,
//! of the kind its heap properties ask for ([`layout::storage`]): the GPU's
//! alone for the default heap, shared with the CPU for upload and readback.
//! Apple's GPUs share the Mac's memory, so `Map` hands out the buffer's own
//! memory and there is nothing to copy. A placed resource
//! (`CreatePlacedResource`) lives at an offset in a [`Heap`]'s `MTLHeap`,
//! and keeps the heap alive.
//!
//! A buffer's GPU virtual address is its `MTLBuffer`'s `gpuAddress`, the
//! address the converted shaders read through. A texture is made of the
//! dimension, format, size, mip levels, array slices and samples asked for;
//! a depth buffer (`ALLOW_DEPTH_STENCIL`) of a typeless or colour member of
//! a depth family is held in the family's depth format ([`format::depth`]),
//! so the depth view and a shader's view are the same texture.

#![allow(non_snake_case)]

use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBuffer, MTLCPUCacheMode, MTLDevice, MTLHeap, MTLPixelFormat, MTLResource, MTLResourceOptions, MTLStorageMode,
    MTLTexture, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};
use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
use windows::Win32::Graphics::Direct3D12::*;
use windows_core::{AsImpl, Interface, Result};

use super::Heap;
use super::metal::{self, Shared};
use crate::format;
use crate::layout::{self, Storage};

/// A resource's memory.
pub enum Memory {
    Buffer(Shared<ProtocolObject<dyn MTLBuffer>>),
    Texture(Shared<ProtocolObject<dyn MTLTexture>>),
}

#[windows_core::implement(ID3D12Resource2)]
pub struct Resource {
    pub(crate) device: ID3D12Device,
    /// As made: the mip levels and the alignment filled in.
    desc: D3D12_RESOURCE_DESC1,
    /// Its heap's (a placed resource's are the heap's).
    heap: D3D12_HEAP_PROPERTIES,
    heap_flags: D3D12_HEAP_FLAGS,
    storage: Storage,
    memory: Memory,
    /// The heap a placed resource lives in, kept while it does.
    #[allow(dead_code)]
    placed: Option<ID3D12Heap>,
}

/// The Metal storage and CPU cache modes of `storage`.
pub(crate) fn modes(storage: Storage) -> (MTLStorageMode, MTLCPUCacheMode) {
    match storage {
        Storage::Private => (MTLStorageMode::Private, MTLCPUCacheMode::DefaultCache),
        Storage::Shared => (MTLStorageMode::Shared, MTLCPUCacheMode::DefaultCache),
        Storage::SharedWriteCombined => (MTLStorageMode::Shared, MTLCPUCacheMode::WriteCombined),
    }
}

/// The resource options of a buffer in `storage` (its hazards tracked as
/// the device's, or its heap's, are).
pub(crate) fn options(storage: Storage) -> MTLResourceOptions {
    match storage {
        Storage::Private => MTLResourceOptions::StorageModePrivate,
        Storage::Shared => MTLResourceOptions::StorageModeShared,
        Storage::SharedWriteCombined => {
            MTLResourceOptions::StorageModeShared | MTLResourceOptions::CPUCacheModeWriteCombined
        }
    }
}

/// D3D12's limits on textures, which are Metal's.
const MOST_2D: u64 = 16384;
const MOST_3D: u64 = 2048;
const MOST_SLICES: u32 = 2048;

/// How a texture of `desc` is made, in `storage`; `views` where views in
/// other formats of its family are made of it (castable formats, a swap
/// chain's buffers). None for what D3D12 refuses or Metal cannot hold.
pub(crate) fn texture_descriptor(
    gpu: &ProtocolObject<dyn MTLDevice>,
    desc: &D3D12_RESOURCE_DESC1,
    storage: Storage,
    views: bool,
) -> Option<Retained<MTLTextureDescriptor>> {
    let f = format::get(desc.Format)?;
    let depth = desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL);
    let pixel = if depth { format::depth(desc.Format)? } else { f.metal };
    let samples = desc.SampleDesc.Count.max(1);
    let slices = layout::array_size(desc);
    let mips = layout::mip_levels(desc);
    let full = layout::mip_levels(&D3D12_RESOURCE_DESC1 { MipLevels: 0, ..*desc });
    let (width, height) = (desc.Width, u64::from(desc.Height));
    let (kind, fits) = match desc.Dimension {
        D3D12_RESOURCE_DIMENSION_TEXTURE1D => (
            if slices > 1 { MTLTextureType::Type1DArray } else { MTLTextureType::Type1D },
            width <= MOST_2D && height == 1 && samples == 1,
        ),
        D3D12_RESOURCE_DIMENSION_TEXTURE2D => (
            match (samples > 1, slices > 1) {
                (false, false) => MTLTextureType::Type2D,
                (false, true) => MTLTextureType::Type2DArray,
                (true, false) => MTLTextureType::Type2DMultisample,
                (true, true) => MTLTextureType::Type2DMultisampleArray,
            },
            width <= MOST_2D && height <= MOST_2D,
        ),
        D3D12_RESOURCE_DIMENSION_TEXTURE3D => (
            MTLTextureType::Type3D,
            width <= MOST_3D && height <= MOST_3D && u64::from(slices) <= MOST_3D && samples == 1,
        ),
        _ => return None,
    };
    let fits = fits
        && width > 0
        && height > 0
        && slices <= MOST_SLICES
        && mips <= full
        && (samples == 1 || (mips == 1 && gpu.supportsTextureSampleCount(samples as usize)))
        && desc.Layout == D3D12_TEXTURE_LAYOUT_UNKNOWN;
    if !fits {
        return None;
    }
    let td = MTLTextureDescriptor::new();
    td.setTextureType(kind);
    td.setPixelFormat(MTLPixelFormat(pixel as usize));
    let mut usage = MTLTextureUsage::ShaderRead;
    if depth || desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET) {
        usage |= MTLTextureUsage::RenderTarget;
    }
    if desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS) {
        usage |= MTLTextureUsage::ShaderWrite;
    }
    // Views in another format: a depth buffer's stencil, a typeless texture's typed views.
    let stencil = pixel == format::mtl::DEPTH32_FLOAT_STENCIL8;
    if views || stencil || (!depth && format::typeless(&f)) {
        usage |= MTLTextureUsage::PixelFormatView;
    }
    td.setUsage(usage);
    let (storage_mode, cache_mode) = modes(storage);
    td.setStorageMode(storage_mode);
    td.setCpuCacheMode(cache_mode);
    // SAFETY: each checked against D3D12's limits above, which are Metal's.
    unsafe {
        td.setWidth(width as usize);
        td.setHeight(height as usize);
        if kind == MTLTextureType::Type3D {
            td.setDepth(slices as usize);
        } else {
            td.setArrayLength(slices as usize);
        }
        td.setMipmapLevelCount(mips as usize);
        td.setSampleCount(samples as usize);
    }
    Some(td)
}

/// The length of a buffer of `desc`, if D3D12 takes it as one.
fn buffer_length(desc: &D3D12_RESOURCE_DESC1) -> Result<usize> {
    if desc.Width == 0
        || desc.Height != 1
        || desc.DepthOrArraySize != 1
        || desc.MipLevels > 1
        || desc.SampleDesc.Count > 1
    {
        return Err(E_INVALIDARG.into());
    }
    usize::try_from(desc.Width).map_err(|_| E_OUTOFMEMORY.into())
}

/// `desc` as the resource reports it: its mip levels counted and its
/// alignment filled in.
fn made(desc: &D3D12_RESOURCE_DESC1) -> D3D12_RESOURCE_DESC1 {
    let mut d = *desc;
    if !layout::is_buffer(&d) {
        d.MipLevels = layout::mip_levels(&d) as u16;
    }
    if d.Alignment == 0 {
        d.Alignment = layout::default_alignment(&d);
    }
    d
}

impl Resource {
    /// `CreateCommittedResource` (and its successors): a resource of `desc`
    /// with memory of its own. `views` as [`texture_descriptor`]'s.
    pub(crate) fn committed(
        device: ID3D12Device,
        gpu: &ProtocolObject<dyn MTLDevice>,
        heap: &D3D12_HEAP_PROPERTIES,
        heap_flags: D3D12_HEAP_FLAGS,
        desc: &D3D12_RESOURCE_DESC1,
        views: bool,
    ) -> Result<ID3D12Resource2> {
        let Some(storage) = layout::storage(heap) else {
            return Err(E_INVALIDARG.into());
        };
        let memory = if layout::is_buffer(desc) {
            let buffer = gpu.newBufferWithLength_options(buffer_length(desc)?, options(storage));
            Memory::Buffer(Shared(buffer.ok_or(windows_core::Error::from(E_OUTOFMEMORY))?))
        } else {
            // Upload and readback heaps hold buffers only.
            if matches!(heap.Type, D3D12_HEAP_TYPE_UPLOAD | D3D12_HEAP_TYPE_READBACK) {
                return Err(E_INVALIDARG.into());
            }
            let Some(td) = texture_descriptor(gpu, desc, storage, views) else {
                tracing::error!(
                    format = desc.Format.0,
                    width = desc.Width,
                    height = desc.Height,
                    "mac-loader-metal: a texture D3D12 refuses or Metal cannot hold"
                );
                return Err(E_INVALIDARG.into());
            };
            let texture = gpu.newTextureWithDescriptor(&td);
            Memory::Texture(Shared(texture.ok_or(windows_core::Error::from(E_OUTOFMEMORY))?))
        };
        let desc = made(desc);
        Ok(Resource { device, desc, heap: *heap, heap_flags, storage, memory, placed: None }.into())
    }

    /// `CreatePlacedResource` (and its successors): a resource of `desc` at
    /// `offset` in `heap`.
    pub(crate) fn placed(
        device: ID3D12Device,
        gpu: &ProtocolObject<dyn MTLDevice>,
        heap: ID3D12Heap,
        offset: u64,
        desc: &D3D12_RESOURCE_DESC1,
        views: bool,
    ) -> Result<ID3D12Resource2> {
        let ours = heap.cast::<ID3D12Heap1>()?;
        // SAFETY: every heap in the process is ours.
        let h = unsafe { AsImpl::<Heap>::as_impl(&ours) };
        let heap_desc = h.GetDesc();
        let deny = heap_desc.Flags;
        let buffer = layout::is_buffer(desc);
        let target = desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET)
            || desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL);
        if (buffer && deny.contains(D3D12_HEAP_FLAG_DENY_BUFFERS))
            || (!buffer && target && deny.contains(D3D12_HEAP_FLAG_DENY_RT_DS_TEXTURES))
            || (!buffer && !target && deny.contains(D3D12_HEAP_FLAG_DENY_NON_RT_DS_TEXTURES))
        {
            return Err(E_INVALIDARG.into());
        }
        let size = h.heap.size() as u64;
        // Metal does not check a placement heap's offsets: an allocation past its end would be someone else's memory.
        let fits = |needed: usize, align: usize, d3d12: u64| {
            offset.is_multiple_of(d3d12)
                && offset.is_multiple_of((align as u64).max(1))
                && offset.checked_add(needed as u64).is_some_and(|end| end <= size)
        };
        let memory = if buffer {
            let length = buffer_length(desc)?;
            let options = options(h.storage);
            let need = gpu.heapBufferSizeAndAlignWithLength_options(length, options);
            if !fits(need.size, need.align, layout::RESOURCE) {
                return Err(E_INVALIDARG.into());
            }
            // SAFETY: the buffer fits the heap at an offset of its alignment (checked above).
            let buffer = unsafe { h.heap.newBufferWithLength_options_offset(length, options, offset as usize) };
            Memory::Buffer(Shared(buffer.ok_or(windows_core::Error::from(E_INVALIDARG))?))
        } else {
            let Some(td) = texture_descriptor(gpu, desc, h.storage, views) else {
                return Err(E_INVALIDARG.into());
            };
            let need = gpu.heapTextureSizeAndAlignWithDescriptor(&td);
            if !fits(need.size, need.align, layout::default_alignment(desc)) {
                tracing::error!(
                    offset,
                    size = need.size,
                    align = need.align,
                    heap = size,
                    "mac-loader-metal: a placed texture that does not fit its heap there"
                );
                return Err(E_INVALIDARG.into());
            }
            // SAFETY: as for buffers.
            let texture = unsafe { h.heap.newTextureWithDescriptor_offset(&td, offset as usize) };
            Memory::Texture(Shared(texture.ok_or(windows_core::Error::from(E_INVALIDARG))?))
        };
        let desc = made(desc);
        let (properties, heap_flags, storage) = (heap_desc.Properties, heap_desc.Flags, h.storage);
        Ok(Resource { device, desc, heap: properties, heap_flags, storage, memory, placed: Some(heap) }.into())
    }

    /// Ours behind `resource`.
    pub(crate) fn of(resource: &ID3D12Resource) -> Option<&Resource> {
        let ours = resource.cast::<ID3D12Resource2>().ok()?;
        // SAFETY: every resource in the process is ours.
        let me: *const Resource = unsafe { AsImpl::<Resource>::as_impl(&ours) };
        // SAFETY: `resource` holds the same object, so it outlives the borrow.
        Some(unsafe { &*me })
    }

    /// The texture, if it is one.
    pub(crate) fn texture(&self) -> Option<&Shared<ProtocolObject<dyn MTLTexture>>> {
        match &self.memory {
            Memory::Texture(texture) => Some(texture),
            Memory::Buffer(_) => None,
        }
    }

    /// The buffer, if it is one.
    pub(crate) fn buffer(&self) -> Option<&Shared<ProtocolObject<dyn MTLBuffer>>> {
        match &self.memory {
            Memory::Buffer(buffer) => Some(buffer),
            Memory::Texture(_) => None,
        }
    }

    /// Its description as made.
    pub(crate) fn described(&self) -> &D3D12_RESOURCE_DESC1 {
        &self.desc
    }

    pub(crate) fn GetDesc(&self) -> D3D12_RESOURCE_DESC {
        layout::desc(&self.desc)
    }

    pub(crate) fn GetDesc1(&self) -> D3D12_RESOURCE_DESC1 {
        self.desc
    }

    /// A buffer's memory, where the CPU may reach it (not a default heap's).
    /// Textures are written with copies.
    pub(crate) fn Map(&self, subresource: u32, _read: *const D3D12_RANGE, data: *mut *mut c_void) -> Result<()> {
        let Memory::Buffer(buffer) = &self.memory else {
            super::stub::missing("ID3D12Resource::Map (a texture)");
            return Err(E_INVALIDARG.into());
        };
        if subresource != 0 || self.storage == Storage::Private {
            return Err(E_INVALIDARG.into());
        }
        if !data.is_null() {
            // SAFETY: the caller's: room for a pointer.
            unsafe { *data = buffer.contents().as_ptr() };
        }
        Ok(())
    }

    /// Nothing to do: the memory is the GPU's too, and the CPU's writes are
    /// seen by the command buffers committed after them.
    pub(crate) fn Unmap(&self, _subresource: u32, _written: *const D3D12_RANGE) {}

    /// A buffer's address (textures have none).
    pub(crate) fn GetGPUVirtualAddress(&self) -> u64 {
        match &self.memory {
            Memory::Buffer(buffer) => buffer.gpuAddress(),
            Memory::Texture(_) => 0,
        }
    }

    pub(crate) fn GetHeapProperties(
        &self,
        properties: *mut D3D12_HEAP_PROPERTIES,
        flags: *mut D3D12_HEAP_FLAGS,
    ) -> Result<()> {
        // SAFETY: the caller's: each is null or writable.
        unsafe {
            if let Some(properties) = properties.as_mut() {
                *properties = self.heap;
            }
            if let Some(flags) = flags.as_mut() {
                *flags = self.heap_flags;
            }
        }
        Ok(())
    }

    pub(crate) fn SetName(&self, name: &windows_core::PCWSTR) -> Result<()> {
        let label = metal::label(name);
        match &self.memory {
            Memory::Buffer(buffer) => buffer.setLabel(label.as_deref()),
            Memory::Texture(texture) => texture.setLabel(label.as_deref()),
        }
        Ok(())
    }
}
