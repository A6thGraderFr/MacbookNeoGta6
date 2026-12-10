//! Descriptor heaps and the views written into them.
//!
//! A heap is an array of [`Slot`]s; a CPU descriptor handle is a slot's
//! address (the heap's start plus the index times [`INCREMENT`]), as on
//! Windows, where it is an address in the driver's memory. A view written
//! there (`CreateShaderResourceView`, `CreateSampler`, ...) is what it
//! shows: a Metal texture view of the levels, slices and format seen, a
//! buffer's address and size, a sampler state. A command that takes the
//! handle (`ClearRenderTargetView`) reads it back.
//!
//! A shader-visible heap (CBV/SRV/UAV or sampler, `SHADER_VISIBLE`) also
//! keeps, in a Metal buffer, one [`ir::Entry`] per slot: the descriptor as
//! the converted shaders read it (M4). Writing a view writes both; copying
//! descriptors copies the views and writes the destination's entries from
//! them. A GPU handle is a slot's address too: a table bound by GPU handle
//! (M5) is found in the heap bound with `SetDescriptorHeaps`, at the entry
//! of the same index ([`DescriptorHeap::entries`]).

#![allow(non_snake_case)]

use std::collections::HashMap;
use std::sync::Mutex;

use objc2::runtime::ProtocolObject;
use objc2_foundation::NSRange;
use objc2_metal::{
    MTLBuffer, MTLCompareFunction, MTLDevice, MTLPixelFormat, MTLResource, MTLResourceOptions, MTLSamplerAddressMode,
    MTLSamplerBorderColor, MTLSamplerDescriptor, MTLSamplerMinMagFilter, MTLSamplerMipFilter, MTLSamplerState,
    MTLTexture, MTLTextureDescriptor, MTLTextureSwizzle, MTLTextureSwizzleChannels, MTLTextureType, MTLTextureUsage,
};
use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_UNKNOWN};
use windows_core::Result;

use super::Resource;
use super::metal::{self, Shared};
use crate::{format, ir};

type Texture = Shared<ProtocolObject<dyn MTLTexture>>;

/// A render target view: the texture (a view of the resource's, where the
/// format differs) and the mip level and array slice (or depth plane, of a
/// 3D texture) drawn to.
#[derive(Clone, Debug)]
pub struct RenderTarget {
    pub texture: Texture,
    pub level: u32,
    pub slice: u32,
}

/// A depth stencil view: the depth texture, the level and slice, and which
/// planes are read only (`D3D12_DSV_FLAGS`).
#[derive(Clone, Debug)]
pub struct DepthStencil {
    pub texture: Texture,
    pub level: u32,
    pub slice: u32,
    /// For M5's passes, which keep a read-only plane as it is.
    #[allow(dead_code)]
    pub read_only: D3D12_DSV_FLAGS,
}

impl DepthStencil {
    /// Whether the texture has a stencil plane.
    pub fn stencil(&self) -> bool {
        self.texture.pixelFormat().0 as u64 == format::mtl::DEPTH32_FLOAT_STENCIL8
    }
}

/// A descriptor.
#[derive(Clone, Debug, Default)]
pub enum View {
    /// Nothing written (or a null view).
    #[default]
    None,
    RenderTarget(RenderTarget),
    DepthStencil(DepthStencil),
    /// A shader resource or unordered access view of a texture: a Metal
    /// view of the levels, slices, type and format the shaders see.
    Texture {
        texture: Texture,
        min_lod: f32,
    },
    /// A shader resource or unordered access view of a buffer: raw,
    /// structured or (with a texture view of the buffer and the elements
    /// the view starts before the first one seen) typed.
    Buffer {
        /// For M5, which makes the buffers a pass reads resident (`useResource`).
        #[allow(dead_code)]
        buffer: Shared<ProtocolObject<dyn MTLBuffer>>,
        address: u64,
        size: u64,
        typed: Option<(Texture, u64)>,
    },
    /// A constant buffer view.
    Constants {
        address: u64,
        size: u64,
    },
    Sampler {
        sampler: Shared<ProtocolObject<dyn MTLSamplerState>>,
        lod_bias: f32,
    },
}

impl View {
    /// The view as the converted shaders read it.
    pub fn entry(&self) -> ir::Entry {
        match self {
            View::None | View::RenderTarget(_) | View::DepthStencil(_) => ir::NONE,
            View::Texture { texture, min_lod } => ir::texture(texture.gpuResourceID().to_raw(), *min_lod),
            View::Buffer { address, size, typed: None, .. } => ir::buffer(*address, *size),
            View::Buffer { address, size, typed: Some((texture, skip)), .. } => {
                ir::typed_buffer(*address, *size, texture.gpuResourceID().to_raw(), *skip)
            }
            View::Constants { address, size } => ir::buffer(*address, *size),
            View::Sampler { sampler, lod_bias } => ir::sampler(sampler.gpuResourceID().to_raw(), *lod_bias),
        }
    }
}

/// One descriptor's place in a heap.
#[derive(Default)]
pub struct Slot {
    view: Mutex<View>,
    /// The address of its entry in a shader-visible heap's buffer (0 in
    /// other heaps).
    entry: usize,
}

impl Slot {
    fn write(&self, view: View) {
        if self.entry != 0 {
            // SAFETY: the entry is this slot's, in the heap's buffer, which lives as long as the slot.
            unsafe { (self.entry as *mut ir::Entry).write(view.entry()) };
        }
        *self.view.lock().unwrap_or_else(|e| e.into_inner()) = view;
    }

    fn read(&self) -> View {
        self.view.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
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
    /// A shader-visible heap's entries (the slots point into it).
    entries: Option<Shared<ProtocolObject<dyn MTLBuffer>>>,
    slots: Box<[Slot]>,
}

impl DescriptorHeap {
    pub(crate) fn create(
        device: ID3D12Device,
        gpu: &ProtocolObject<dyn MTLDevice>,
        desc: D3D12_DESCRIPTOR_HEAP_DESC,
    ) -> Result<ID3D12DescriptorHeap> {
        if desc.NumDescriptors == 0 || desc.NumDescriptors > MOST {
            return Err(E_INVALIDARG.into());
        }
        let count = desc.NumDescriptors as usize;
        let visible = desc.Flags.contains(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE)
            && matches!(desc.Type, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV | D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER);
        let entries = if visible {
            let options = MTLResourceOptions::StorageModeShared | MTLResourceOptions::CPUCacheModeWriteCombined;
            let buffer = gpu.newBufferWithLength_options(count * ir::ENTRY, options);
            let buffer = buffer.ok_or(windows_core::Error::from(E_OUTOFMEMORY))?;
            // SAFETY: the buffer's own memory, `count` entries long.
            unsafe { std::ptr::write_bytes(buffer.contents().as_ptr().cast::<ir::Entry>(), 0, count) };
            Some(Shared(buffer))
        } else {
            None
        };
        let start = entries.as_ref().map_or(0, |b| b.contents().as_ptr() as usize);
        let mut slots = Vec::new();
        slots.try_reserve_exact(count).map_err(|_| windows_core::Error::from(E_OUTOFMEMORY))?;
        slots.extend(
            (0..count)
                .map(|i| Slot { view: Mutex::default(), entry: if start == 0 { 0 } else { start + i * ir::ENTRY } }),
        );
        Ok(DescriptorHeap { device, desc, entries, slots: slots.into_boxed_slice() }.into())
    }

    pub(crate) fn GetDesc(&self) -> D3D12_DESCRIPTOR_HEAP_DESC {
        self.desc
    }

    pub(crate) fn GetCPUDescriptorHandleForHeapStart(&self) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.slots.as_ptr() as usize }
    }

    /// The same address as the CPU handle (see the module).
    pub(crate) fn GetGPUDescriptorHandleForHeapStart(&self) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.slots.as_ptr() as u64 }
    }

    /// A shader-visible heap's entries: the Metal buffer, and the GPU
    /// address of the entry of the slot at `handle` (a GPU handle of this
    /// heap). None for another heap's handle.
    #[allow(dead_code)]
    pub(crate) fn entries(&self, handle: D3D12_GPU_DESCRIPTOR_HANDLE) -> Option<(&ProtocolObject<dyn MTLBuffer>, u64)> {
        let buffer = self.entries.as_ref()?;
        let index = handle.ptr.checked_sub(self.slots.as_ptr() as u64)? / u64::from(INCREMENT);
        (index < self.slots.len() as u64).then(|| (&**buffer, buffer.gpuAddress() + index * ir::ENTRY as u64))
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
    unsafe { slot(handle) }.map_or(View::None, Slot::read)
}

/// Writes `view` at `destination`.
///
/// # Safety
/// As [`slot`].
pub unsafe fn write(destination: D3D12_CPU_DESCRIPTOR_HANDLE, view: View) {
    // SAFETY: the caller's.
    if let Some(slot) = unsafe { slot(destination) } {
        slot.write(view);
    }
}

/// `CopyDescriptorsSimple`: `count` descriptors from `source` to
/// `destination`.
///
/// # Safety
/// Both are handles of heaps that are alive, with `count` descriptors from
/// there.
pub unsafe fn copy(destination: D3D12_CPU_DESCRIPTOR_HANDLE, source: D3D12_CPU_DESCRIPTOR_HANDLE, count: u32) {
    let step = INCREMENT as usize;
    for i in 0..count as usize {
        let at = |h: D3D12_CPU_DESCRIPTOR_HANDLE| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: h.ptr + i * step };
        // SAFETY: the caller's.
        unsafe { write(at(destination), read(at(source))) };
    }
}

/// A Metal view of `texture`: `pixel` format, `kind`, the levels and
/// slices given (None for the rest of them), a swizzle; the texture itself
/// where that is all of it as it is.
fn view_of(
    texture: &Texture,
    pixel: MTLPixelFormat,
    kind: MTLTextureType,
    (level, levels): (u32, Option<u32>),
    (slice, slices): (u32, Option<u32>),
    swizzle: Option<MTLTextureSwizzleChannels>,
) -> Option<Texture> {
    let all_levels = texture.mipmapLevelCount() as u32;
    let all_slices = if texture.textureType() == MTLTextureType::Type3D {
        1
    } else {
        (texture.arrayLength() * if is_cube(texture.textureType()) { 6 } else { 1 }) as u32
    };
    let levels = levels.unwrap_or(all_levels.saturating_sub(level));
    let slices = slices.unwrap_or(all_slices.saturating_sub(slice));
    let past = |first: u32, count: u32, all: u32| u64::from(first) + u64::from(count) > u64::from(all);
    if levels == 0 || slices == 0 || past(level, levels, all_levels) || past(slice, slices, all_slices) {
        tracing::error!(level, levels, slice, slices, "mac-loader-metal: a view past its texture's levels or slices");
        return None;
    }
    if pixel == texture.pixelFormat()
        && kind == texture.textureType()
        && (level, levels, slice, slices) == (0, all_levels, 0, all_slices)
        && swizzle.is_none()
    {
        return Some(texture.clone());
    }
    let (levels, slices) =
        (NSRange::new(level as usize, levels as usize), NSRange::new(slice as usize, slices as usize));
    // SAFETY: the ranges are inside the texture (checked above); Metal checks the type and format.
    let view = unsafe {
        match swizzle {
            Some(swizzle) => texture
                .newTextureViewWithPixelFormat_textureType_levels_slices_swizzle(pixel, kind, levels, slices, swizzle),
            None => texture.newTextureViewWithPixelFormat_textureType_levels_slices(pixel, kind, levels, slices),
        }
    };
    view.map(Shared)
}

fn is_cube(kind: MTLTextureType) -> bool {
    kind == MTLTextureType::TypeCube || kind == MTLTextureType::TypeCubeArray
}

/// The pixel format a view in `format` of `texture` reads: a depth
/// texture's own (or its stencil, for the stencil formats), a format of
/// the texture's family otherwise (its own for `UNKNOWN`).
fn pixel_format(texture: &Texture, format: DXGI_FORMAT) -> Option<MTLPixelFormat> {
    let own = texture.pixelFormat();
    if format::is_depth(own.0 as u64) {
        // X32_TYPELESS_G8X24_UINT, X24_TYPELESS_G8_UINT: the stencil.
        let stencil = matches!(format.0, 22 | 47) && own.0 as u64 == format::mtl::DEPTH32_FLOAT_STENCIL8;
        return Some(if stencil { MTLPixelFormat(format::mtl::X32_STENCIL8 as usize) } else { own });
    }
    if format == DXGI_FORMAT_UNKNOWN {
        return Some(own);
    }
    let Some(f) = format::get(format) else {
        tracing::error!(format = format.0, "mac-loader-metal: a view in a format Metal does not hold");
        return None;
    };
    Some(MTLPixelFormat(f.metal as usize))
}

/// D3D12's component mapping as a Metal swizzle: None for the identity.
fn swizzle(mapping: u32) -> Option<MTLTextureSwizzleChannels> {
    const IDENTITY: u32 = 0x1688;
    if mapping == IDENTITY || mapping == 0 {
        return None;
    }
    // Each component: 0 to 3 a channel, 4 zero, 5 one (Metal: zero, one, red, green, blue, alpha).
    let one = |i: u32| {
        let c = (mapping >> (3 * i)) & 7;
        MTLTextureSwizzle(match c {
            0..=3 => c as u8 + 2,
            4 => 0,
            _ => 1,
        })
    };
    Some(MTLTextureSwizzleChannels { red: one(0), green: one(1), blue: one(2), alpha: one(3) })
}

/// Ours behind `resource`, and its texture.
fn texture_of(resource: &ID3D12Resource) -> Option<Texture> {
    Resource::of(resource)?.texture().cloned()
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
    let desc = unsafe { desc.as_ref() };
    let view = resource.and_then(|resource| render_target_view(resource, desc)).map_or(View::None, View::RenderTarget);
    // SAFETY: the caller's.
    unsafe { write(destination, view) };
}

/// A render target view of `resource` as `desc` describes it (or all of
/// its first mip level, in its own format).
fn render_target_view(resource: &ID3D12Resource, desc: Option<&D3D12_RENDER_TARGET_VIEW_DESC>) -> Option<RenderTarget> {
    let texture = texture_of(resource)?;
    let Some(desc) = desc else {
        return Some(RenderTarget { texture, level: 0, slice: 0 });
    };
    // SAFETY: each arm reads the member `ViewDimension` says is there.
    let (level, slice) = unsafe {
        match desc.ViewDimension {
            D3D12_RTV_DIMENSION_TEXTURE1D => (desc.Anonymous.Texture1D.MipSlice, 0),
            D3D12_RTV_DIMENSION_TEXTURE1DARRAY => {
                (desc.Anonymous.Texture1DArray.MipSlice, desc.Anonymous.Texture1DArray.FirstArraySlice)
            }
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
            Shared(texture.newTextureViewWithPixelFormat(MTLPixelFormat(f.metal as usize))?)
        }
        _ => texture,
    };
    Some(RenderTarget { texture, level, slice })
}

/// `CreateDepthStencilView`.
///
/// # Safety
/// As [`render_target`].
pub unsafe fn depth_stencil(
    resource: Option<&ID3D12Resource>,
    desc: *const D3D12_DEPTH_STENCIL_VIEW_DESC,
    destination: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    // SAFETY: the caller's.
    let desc = unsafe { desc.as_ref() };
    let view = resource.and_then(|resource| depth_stencil_view(resource, desc)).map_or(View::None, View::DepthStencil);
    // SAFETY: the caller's.
    unsafe { write(destination, view) };
}

fn depth_stencil_view(resource: &ID3D12Resource, desc: Option<&D3D12_DEPTH_STENCIL_VIEW_DESC>) -> Option<DepthStencil> {
    let texture = texture_of(resource)?;
    if !format::is_depth(texture.pixelFormat().0 as u64) {
        tracing::error!("mac-loader-metal: a depth stencil view of a texture made without ALLOW_DEPTH_STENCIL");
        return None;
    }
    let Some(desc) = desc else {
        return Some(DepthStencil { texture, level: 0, slice: 0, read_only: D3D12_DSV_FLAG_NONE });
    };
    // SAFETY: each arm reads the member `ViewDimension` says is there.
    let (level, slice) = unsafe {
        match desc.ViewDimension {
            D3D12_DSV_DIMENSION_TEXTURE1D => (desc.Anonymous.Texture1D.MipSlice, 0),
            D3D12_DSV_DIMENSION_TEXTURE1DARRAY => {
                (desc.Anonymous.Texture1DArray.MipSlice, desc.Anonymous.Texture1DArray.FirstArraySlice)
            }
            D3D12_DSV_DIMENSION_TEXTURE2D => (desc.Anonymous.Texture2D.MipSlice, 0),
            D3D12_DSV_DIMENSION_TEXTURE2DARRAY => {
                (desc.Anonymous.Texture2DArray.MipSlice, desc.Anonymous.Texture2DArray.FirstArraySlice)
            }
            D3D12_DSV_DIMENSION_TEXTURE2DMS => (0, 0),
            D3D12_DSV_DIMENSION_TEXTURE2DMSARRAY => (0, desc.Anonymous.Texture2DMSArray.FirstArraySlice),
            _ => return None,
        }
    };
    Some(DepthStencil { texture, level, slice, read_only: desc.Flags })
}

/// What a buffer view reads: the elements' size, from its format, stride
/// or rawness.
fn element_size(format: DXGI_FORMAT, stride: u32, raw: bool) -> Option<u64> {
    if raw {
        return Some(4);
    }
    if stride > 0 {
        return Some(u64::from(stride));
    }
    format::size(format).filter(|s| s.width == 1 && s.height == 1).map(|s| u64::from(s.bytes))
}

/// A view of `count` elements of `size` bytes of `resource`'s buffer from
/// element `first`, typed (a texture view of the buffer, written to where
/// `write`) for a format other than `UNKNOWN`.
fn buffer_view(
    resource: &ID3D12Resource,
    first: u64,
    count: u32,
    size: u64,
    format: DXGI_FORMAT,
    raw: bool,
    write: bool,
) -> Option<View> {
    let buffer = Resource::of(resource)?.buffer()?.clone();
    let length = buffer.length() as u64;
    let offset = first.checked_mul(size)?;
    if offset >= length {
        return None;
    }
    let bytes = (u64::from(count) * size).min(length - offset);
    let address = buffer.gpuAddress() + offset;
    let typed = if format != DXGI_FORMAT_UNKNOWN && !raw {
        Some(typed_view(&buffer, offset, bytes / size, size, format, write)?)
    } else {
        None
    };
    Some(View::Buffer { buffer, address, size: bytes, typed })
}

/// A texture view of `elements` texels of a buffer from `offset`: Metal
/// starts one at an offset of its alignment for the format, so the view
/// starts there, and the shaders skip the elements before `offset`.
fn typed_view(
    buffer: &ProtocolObject<dyn MTLBuffer>,
    offset: u64,
    elements: u64,
    size: u64,
    format: DXGI_FORMAT,
    write: bool,
) -> Option<(Texture, u64)> {
    let Some(f) = format::get(format) else {
        tracing::error!(format = format.0, "mac-loader-metal: a typed buffer view in a format Metal does not hold");
        return None;
    };
    let pixel = MTLPixelFormat(f.metal as usize);
    let align = (metal::gpu()?.minimumTextureBufferAlignmentForPixelFormat(pixel) as u64).max(1);
    let start = offset - offset % align;
    let skip = (offset - start) / size;
    let width = elements + skip;
    let mut usage = MTLTextureUsage::ShaderRead;
    if write {
        usage |= MTLTextureUsage::ShaderWrite;
    }
    // SAFETY: a width of texels inside the buffer (the caller's elements, from an offset inside it).
    let td = unsafe {
        MTLTextureDescriptor::textureBufferDescriptorWithPixelFormat_width_resourceOptions_usage(
            pixel,
            width as usize,
            buffer.resourceOptions(),
            usage,
        )
    };
    let texture = buffer.newTextureWithDescriptor_offset_bytesPerRow(&td, start as usize, (width * size) as usize)?;
    Some((Shared(texture), skip))
}

/// `CreateShaderResourceView`.
///
/// # Safety
/// As [`render_target`].
pub unsafe fn shader_resource(
    resource: Option<&ID3D12Resource>,
    desc: *const D3D12_SHADER_RESOURCE_VIEW_DESC,
    destination: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    // SAFETY: the caller's.
    let desc = unsafe { desc.as_ref() };
    let view = resource.and_then(|resource| shader_resource_view(resource, desc)).unwrap_or_default();
    // SAFETY: the caller's.
    unsafe { write(destination, view) };
}

fn shader_resource_view(resource: &ID3D12Resource, desc: Option<&D3D12_SHADER_RESOURCE_VIEW_DESC>) -> Option<View> {
    let ours = Resource::of(resource)?;
    let Some(desc) = desc else {
        // All of it as it is: a buffer needs a description.
        let texture = ours.texture()?.clone();
        return Some(View::Texture { texture, min_lod: 0.0 });
    };
    use MTLTextureType as T;
    // SAFETY: each arm reads the member `ViewDimension` says is there.
    let (kind, levels, slices, min_lod) = unsafe {
        let a = &desc.Anonymous;
        match desc.ViewDimension {
            D3D12_SRV_DIMENSION_BUFFER => {
                let b = a.Buffer;
                let raw = b.Flags.contains(D3D12_BUFFER_SRV_FLAG_RAW);
                let size = element_size(desc.Format, b.StructureByteStride, raw)?;
                let format = if b.StructureByteStride > 0 { DXGI_FORMAT_UNKNOWN } else { desc.Format };
                return buffer_view(resource, b.FirstElement, b.NumElements, size, format, raw, false);
            }
            D3D12_SRV_DIMENSION_TEXTURE1D => {
                let t = a.Texture1D;
                (T::Type1D, (t.MostDetailedMip, t.MipLevels), (0, Some(1)), t.ResourceMinLODClamp)
            }
            D3D12_SRV_DIMENSION_TEXTURE1DARRAY => {
                let t = a.Texture1DArray;
                (
                    T::Type1DArray,
                    (t.MostDetailedMip, t.MipLevels),
                    (t.FirstArraySlice, Some(t.ArraySize)),
                    t.ResourceMinLODClamp,
                )
            }
            D3D12_SRV_DIMENSION_TEXTURE2D => {
                let t = a.Texture2D;
                (T::Type2D, (t.MostDetailedMip, t.MipLevels), (0, Some(1)), t.ResourceMinLODClamp)
            }
            D3D12_SRV_DIMENSION_TEXTURE2DARRAY => {
                let t = a.Texture2DArray;
                (
                    T::Type2DArray,
                    (t.MostDetailedMip, t.MipLevels),
                    (t.FirstArraySlice, Some(t.ArraySize)),
                    t.ResourceMinLODClamp,
                )
            }
            D3D12_SRV_DIMENSION_TEXTURE2DMS => (T::Type2DMultisample, (0, 1), (0, Some(1)), 0.0),
            D3D12_SRV_DIMENSION_TEXTURE2DMSARRAY => {
                let t = a.Texture2DMSArray;
                (T::Type2DMultisampleArray, (0, 1), (t.FirstArraySlice, Some(t.ArraySize)), 0.0)
            }
            D3D12_SRV_DIMENSION_TEXTURE3D => {
                let t = a.Texture3D;
                (T::Type3D, (t.MostDetailedMip, t.MipLevels), (0, Some(1)), t.ResourceMinLODClamp)
            }
            D3D12_SRV_DIMENSION_TEXTURECUBE => {
                let t = a.TextureCube;
                (T::TypeCube, (t.MostDetailedMip, t.MipLevels), (0, Some(6)), t.ResourceMinLODClamp)
            }
            D3D12_SRV_DIMENSION_TEXTURECUBEARRAY => {
                let t = a.TextureCubeArray;
                let slices = t.NumCubes.checked_mul(6)?;
                (
                    T::TypeCubeArray,
                    (t.MostDetailedMip, t.MipLevels),
                    (t.First2DArrayFace, Some(slices)),
                    t.ResourceMinLODClamp,
                )
            }
            _ => {
                super::stub::missing("ID3D12Device::CreateShaderResourceView (this view dimension)");
                return None;
            }
        }
    };
    let texture = ours.texture()?;
    let pixel = pixel_format(texture, desc.Format)?;
    // MipLevels u32::MAX: the rest of them.
    let levels = (levels.0, (levels.1 != u32::MAX).then_some(levels.1));
    let slices = (slices.0, slices.1.filter(|&n| n != u32::MAX));
    let texture = view_of(texture, pixel, kind, levels, slices, swizzle(desc.Shader4ComponentMapping))?;
    Some(View::Texture { texture, min_lod })
}

/// `CreateUnorderedAccessView`.
///
/// # Safety
/// As [`render_target`].
pub unsafe fn unordered_access(
    resource: Option<&ID3D12Resource>,
    counter: Option<&ID3D12Resource>,
    desc: *const D3D12_UNORDERED_ACCESS_VIEW_DESC,
    destination: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    if counter.is_some() {
        super::stub::missing("ID3D12Device::CreateUnorderedAccessView (with a counter)");
    }
    // SAFETY: the caller's.
    let desc = unsafe { desc.as_ref() };
    let view = resource.and_then(|resource| unordered_access_view(resource, desc)).unwrap_or_default();
    // SAFETY: the caller's.
    unsafe { write(destination, view) };
}

fn unordered_access_view(resource: &ID3D12Resource, desc: Option<&D3D12_UNORDERED_ACCESS_VIEW_DESC>) -> Option<View> {
    let ours = Resource::of(resource)?;
    let Some(desc) = desc else {
        let texture = ours.texture()?;
        let texture = view_of(texture, texture.pixelFormat(), texture.textureType(), (0, Some(1)), (0, None), None)?;
        return Some(View::Texture { texture, min_lod: 0.0 });
    };
    use MTLTextureType as T;
    // SAFETY: each arm reads the member `ViewDimension` says is there.
    let (kind, level, slices) = unsafe {
        let a = &desc.Anonymous;
        match desc.ViewDimension {
            D3D12_UAV_DIMENSION_BUFFER => {
                let b = a.Buffer;
                let raw = b.Flags.contains(D3D12_BUFFER_UAV_FLAG_RAW);
                let size = element_size(desc.Format, b.StructureByteStride, raw)?;
                let format = if b.StructureByteStride > 0 { DXGI_FORMAT_UNKNOWN } else { desc.Format };
                return buffer_view(resource, b.FirstElement, b.NumElements, size, format, raw, true);
            }
            D3D12_UAV_DIMENSION_TEXTURE1D => (T::Type1D, a.Texture1D.MipSlice, (0, Some(1))),
            D3D12_UAV_DIMENSION_TEXTURE1DARRAY => {
                let t = a.Texture1DArray;
                (T::Type1DArray, t.MipSlice, (t.FirstArraySlice, Some(t.ArraySize)))
            }
            D3D12_UAV_DIMENSION_TEXTURE2D => (T::Type2D, a.Texture2D.MipSlice, (0, Some(1))),
            D3D12_UAV_DIMENSION_TEXTURE2DARRAY => {
                let t = a.Texture2DArray;
                (T::Type2DArray, t.MipSlice, (t.FirstArraySlice, Some(t.ArraySize)))
            }
            D3D12_UAV_DIMENSION_TEXTURE2DMS => (T::Type2DMultisample, 0, (0, Some(1))),
            D3D12_UAV_DIMENSION_TEXTURE2DMSARRAY => {
                let t = a.Texture2DMSArray;
                (T::Type2DMultisampleArray, 0, (t.FirstArraySlice, Some(t.ArraySize)))
            }
            D3D12_UAV_DIMENSION_TEXTURE3D => {
                let t = a.Texture3D;
                if t.FirstWSlice != 0 {
                    super::stub::missing("ID3D12Device::CreateUnorderedAccessView (3D, from a depth slice)");
                }
                (T::Type3D, t.MipSlice, (0, Some(1)))
            }
            _ => {
                super::stub::missing("ID3D12Device::CreateUnorderedAccessView (this view dimension)");
                return None;
            }
        }
    };
    let texture = ours.texture()?;
    let pixel = pixel_format(texture, desc.Format)?;
    let slices = (slices.0, slices.1.filter(|&n| n != u32::MAX));
    let texture = view_of(texture, pixel, kind, (level, Some(1)), slices, None)?;
    Some(View::Texture { texture, min_lod: 0.0 })
}

/// `CreateConstantBufferView`.
///
/// # Safety
/// As [`render_target`].
pub unsafe fn constant_buffer(desc: *const D3D12_CONSTANT_BUFFER_VIEW_DESC, destination: D3D12_CPU_DESCRIPTOR_HANDLE) {
    // SAFETY: the caller's.
    let view = match unsafe { desc.as_ref() } {
        Some(d) if d.BufferLocation != 0 => {
            View::Constants { address: d.BufferLocation, size: u64::from(d.SizeInBytes) }
        }
        _ => View::None,
    };
    // SAFETY: the caller's.
    unsafe { write(destination, view) };
}

/// `CreateSampler` and `CreateSampler2`.
///
/// # Safety
/// As [`render_target`].
pub unsafe fn sampler(desc: &D3D12_SAMPLER_DESC2, destination: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let view = match sampler_state(desc) {
        Some(sampler) => View::Sampler { sampler, lod_bias: desc.MipLODBias },
        None => View::None,
    };
    // SAFETY: the caller's.
    unsafe { write(destination, view) };
}

/// A sampler description as `CreateSampler2` takes it.
pub fn sampler2(d: &D3D12_SAMPLER_DESC) -> D3D12_SAMPLER_DESC2 {
    D3D12_SAMPLER_DESC2 {
        Filter: d.Filter,
        AddressU: d.AddressU,
        AddressV: d.AddressV,
        AddressW: d.AddressW,
        MipLODBias: d.MipLODBias,
        MaxAnisotropy: d.MaxAnisotropy,
        ComparisonFunc: d.ComparisonFunc,
        Anonymous: D3D12_SAMPLER_DESC2_0 { FloatBorderColor: d.BorderColor },
        MinLOD: d.MinLOD,
        MaxLOD: d.MaxLOD,
        Flags: D3D12_SAMPLER_FLAG_NONE,
    }
}

/// The sampler states made so far, by description: titles write the same
/// few samplers again and again, and Metal holds a limited number of them
/// for argument buffers.
static SAMPLERS: Mutex<Option<HashMap<[u32; 13], Shared<ProtocolObject<dyn MTLSamplerState>>>>> = Mutex::new(None);

/// The Metal sampler state of `d`. The LOD bias is not in it: the
/// converted shaders apply it from the descriptor's entry.
pub fn sampler_state(d: &D3D12_SAMPLER_DESC2) -> Option<Shared<ProtocolObject<dyn MTLSamplerState>>> {
    // SAFETY: both members of the union are four 32-bit values.
    let border = unsafe { d.Anonymous.UintBorderColor };
    let key = [
        d.Filter.0 as u32,
        d.AddressU.0 as u32,
        d.AddressV.0 as u32,
        d.AddressW.0 as u32,
        d.MaxAnisotropy,
        d.ComparisonFunc.0 as u32,
        border[0],
        border[1],
        border[2],
        border[3],
        d.MinLOD.to_bits(),
        d.MaxLOD.to_bits(),
        d.Flags.0 as u32,
    ];
    let mut made = SAMPLERS.lock().unwrap_or_else(|e| e.into_inner());
    let made = made.get_or_insert_with(HashMap::new);
    if let Some(sampler) = made.get(&key) {
        return Some(sampler.clone());
    }
    let sampler = Shared(metal::gpu()?.newSamplerStateWithDescriptor(&sampler_descriptor(d))?);
    made.insert(key, sampler.clone());
    Some(sampler)
}

fn sampler_descriptor(d: &D3D12_SAMPLER_DESC2) -> objc2::rc::Retained<MTLSamplerDescriptor> {
    let sd = MTLSamplerDescriptor::new();
    let filter = d.Filter.0 as u32;
    let linear = |shift: u32| filter >> shift & 3 == 1;
    let anisotropic = filter & 0x40 != 0;
    let reduction = filter >> 7 & 3;
    let min_mag = |linear: bool| {
        if linear || anisotropic { MTLSamplerMinMagFilter::Linear } else { MTLSamplerMinMagFilter::Nearest }
    };
    sd.setMinFilter(min_mag(linear(4)));
    sd.setMagFilter(min_mag(linear(2)));
    sd.setMipFilter(if linear(0) { MTLSamplerMipFilter::Linear } else { MTLSamplerMipFilter::Nearest });
    if anisotropic {
        // Metal takes 1 to 16, as D3D12 does.
        sd.setMaxAnisotropy(d.MaxAnisotropy.clamp(1, 16) as usize);
    }
    let address = |mode: D3D12_TEXTURE_ADDRESS_MODE| match mode {
        D3D12_TEXTURE_ADDRESS_MODE_MIRROR => MTLSamplerAddressMode::MirrorRepeat,
        D3D12_TEXTURE_ADDRESS_MODE_CLAMP => MTLSamplerAddressMode::ClampToEdge,
        D3D12_TEXTURE_ADDRESS_MODE_BORDER => MTLSamplerAddressMode::ClampToBorderColor,
        D3D12_TEXTURE_ADDRESS_MODE_MIRROR_ONCE => MTLSamplerAddressMode::MirrorClampToEdge,
        _ => MTLSamplerAddressMode::Repeat,
    };
    sd.setSAddressMode(address(d.AddressU));
    sd.setTAddressMode(address(d.AddressV));
    sd.setRAddressMode(address(d.AddressW));
    // Metal has three border colours: the nearest of them, by alpha and then by colour.
    // SAFETY: both members of the union are four 32-bit values.
    let [r, g, b, a] = if d.Flags.contains(D3D12_SAMPLER_FLAG_UINT_BORDER_COLOR) {
        unsafe { d.Anonymous.UintBorderColor }.map(|c| c.min(1) as f32)
    } else {
        unsafe { d.Anonymous.FloatBorderColor }
    };
    sd.setBorderColor(if a < 0.5 {
        MTLSamplerBorderColor::TransparentBlack
    } else if r + g + b < 1.5 {
        MTLSamplerBorderColor::OpaqueBlack
    } else {
        MTLSamplerBorderColor::OpaqueWhite
    });
    match reduction {
        // Comparison: D3D12's functions are Metal's plus one (0 is none).
        1 => sd.setCompareFunction(MTLCompareFunction((d.ComparisonFunc.0 as usize).saturating_sub(1))),
        2 | 3 => reduce(&sd, reduction),
        _ => {}
    }
    sd.setLodMinClamp(d.MinLOD.max(0.0));
    sd.setLodMaxClamp(d.MaxLOD.max(d.MinLOD.max(0.0)));
    sd.setNormalizedCoordinates(!d.Flags.contains(D3D12_SAMPLER_FLAG_NON_NORMALIZED_COORDINATES));
    sd.setSupportArgumentBuffers(true);
    sd
}

/// Minimum (2) and maximum (3) filtering, where Metal has it (macOS 26).
fn reduce(sd: &MTLSamplerDescriptor, reduction: u32) {
    use objc2::runtime::NSObjectProtocol;
    if !sd.respondsToSelector(objc2::sel!(setReductionMode:)) {
        super::stub::missing("ID3D12Device::CreateSampler (minimum and maximum filters, before macOS 26)");
        return;
    }
    let mode = if reduction == 2 {
        objc2_metal::MTLSamplerReductionMode::Minimum
    } else {
        objc2_metal::MTLSamplerReductionMode::Maximum
    };
    sd.setReductionMode(mode);
}
