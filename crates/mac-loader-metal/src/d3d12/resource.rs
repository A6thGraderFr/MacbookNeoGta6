//! Resources. So far: textures over `MTLTexture` (a swap chain's back
//! buffers). Buffers, committed and placed resources, and their memory come
//! with M3.

#![allow(non_snake_case)]

use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLResource, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};
use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
use windows::Win32::Graphics::Direct3D12::*;
use windows_core::Result;

use super::metal::{self, Shared};
use crate::format;

#[windows_core::implement(ID3D12Resource2)]
pub struct Resource {
    pub(crate) device: ID3D12Device,
    desc: D3D12_RESOURCE_DESC,
    pub(crate) texture: Option<Shared<ProtocolObject<dyn MTLTexture>>>,
}

impl Resource {
    /// A 2D texture of `desc` (one sample, its mip levels and array slices),
    /// in GPU-only memory; usable as a render target and read by shaders, and
    /// written by them where `desc` allows unordered access.
    pub(crate) fn texture_2d(
        device: ID3D12Device,
        gpu: &ProtocolObject<dyn MTLDevice>,
        desc: D3D12_RESOURCE_DESC,
    ) -> Result<ID3D12Resource2> {
        let Some(f) = format::get(desc.Format) else {
            tracing::error!(format = desc.Format.0, "mac-loader-metal: a texture of a format Metal does not hold");
            return Err(E_INVALIDARG.into());
        };
        if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || desc.Width == 0 || desc.Height == 0 {
            return Err(E_INVALIDARG.into());
        }
        let td = MTLTextureDescriptor::new();
        let slices = usize::from(desc.DepthOrArraySize.max(1));
        td.setTextureType(if slices > 1 { MTLTextureType::Type2DArray } else { MTLTextureType::Type2D });
        td.setPixelFormat(MTLPixelFormat(f.metal as usize));
        let mut usage = MTLTextureUsage::ShaderRead | MTLTextureUsage::PixelFormatView;
        if desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET) {
            usage |= MTLTextureUsage::RenderTarget;
        }
        if desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS) {
            usage |= MTLTextureUsage::ShaderWrite;
        }
        td.setUsage(usage);
        td.setStorageMode(MTLStorageMode::Private);
        // SAFETY: sizes checked above; Metal checks them against its limits.
        unsafe {
            td.setWidth(desc.Width as usize);
            td.setHeight(desc.Height as usize);
            td.setArrayLength(slices);
            td.setMipmapLevelCount(usize::from(desc.MipLevels.max(1)));
        }
        let texture = gpu.newTextureWithDescriptor(&td).ok_or(windows_core::Error::from(E_OUTOFMEMORY))?;
        Ok(Resource { device, desc, texture: Some(Shared(texture)) }.into())
    }

    pub(crate) fn GetDesc(&self) -> D3D12_RESOURCE_DESC {
        self.desc
    }

    pub(crate) fn GetDesc1(&self) -> D3D12_RESOURCE_DESC1 {
        let d = self.desc;
        D3D12_RESOURCE_DESC1 {
            Dimension: d.Dimension,
            Alignment: d.Alignment,
            Width: d.Width,
            Height: d.Height,
            DepthOrArraySize: d.DepthOrArraySize,
            MipLevels: d.MipLevels,
            Format: d.Format,
            SampleDesc: d.SampleDesc,
            Layout: d.Layout,
            Flags: d.Flags,
            ..Default::default()
        }
    }

    /// Textures have no GPU address.
    pub(crate) fn GetGPUVirtualAddress(&self) -> u64 {
        0
    }

    pub(crate) fn SetName(&self, name: &windows_core::PCWSTR) -> Result<()> {
        if let Some(texture) = &self.texture {
            texture.setLabel(metal::label(name).as_deref());
        }
        Ok(())
    }
}
