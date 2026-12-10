//! Swap chains over the game window's `CAMetalLayer`
//! (`mac_loader_win32::window::metal_layer`).
//!
//! The back buffers are textures of the format and size asked for, as
//! D3D12 wants: the GPU layer keeps them, views them as render targets and
//! copies into them. `Present` takes the layer's next drawable and draws the
//! current back buffer into it with a small pass (a triangle over the whole
//! drawable that reads the buffer pixel for pixel), then presents it, all in
//! one command buffer on the swap chain's queue, after the work given there
//! before. The pass also turns the buffer's format into one a layer takes
//! (`format::layer`: 8-bit BGRA, 10-bit RGB or 16-bit float).
//!
//! The layer's drawable size is the buffers' size; the layer stretches it to
//! the window (`DXGI_SCALING_STRETCH`). `ResizeBuffers` makes new buffers
//! and sets the drawable size again. Sync interval 0 shows a frame at once
//! (the layer does not wait for the display); 1 or more waits for it.

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::CGSize;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLCommandBuffer, MTLCommandEncoder, MTLDevice, MTLDrawable, MTLLibrary, MTLLoadAction, MTLPixelFormat,
    MTLPrimitiveType, MTLRenderCommandEncoder, MTLRenderPassDescriptor, MTLRenderPipelineDescriptor,
    MTLRenderPipelineState, MTLStoreAction,
};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use windows::Win32::Foundation::{E_INVALIDARG, HWND, S_OK};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_core::{AsImpl, BOOL, GUID, HRESULT, IUnknown, Interface, Result};

use super::metal::{self, Shared};
use super::{Queue, Resource, query};
use crate::format;

/// Frames shown and dropped (no drawable) by every swap chain, for [`super::presents`].
pub(crate) static SHOWN: AtomicU64 = AtomicU64::new(0);
pub(crate) static DROPPED: AtomicU64 = AtomicU64::new(0);

#[windows_core::implement(IDXGISwapChain4)]
pub struct SwapChain {
    factory: IDXGIFactory6,
    /// The D3D12 queue it presents on (its "device", as DXGI calls it).
    queue: ID3D12CommandQueue,
    layer: Shared<CAMetalLayer>,
    window: usize,
    chain: Mutex<Chain>,
}

struct Chain {
    desc: DXGI_SWAP_CHAIN_DESC1,
    buffers: Vec<ID3D12Resource>,
    /// The back buffer drawn next.
    index: u32,
    presents: u32,
    /// Whether the layer waits for the display (`displaySyncEnabled`).
    sync: bool,
    frame_latency: u32,
}

impl SwapChain {
    pub(crate) fn create(
        factory: IDXGIFactory6,
        device: &IUnknown,
        window: HWND,
        mut desc: DXGI_SWAP_CHAIN_DESC1,
    ) -> Result<IDXGISwapChain4> {
        let Ok(queue) = device.cast::<ID3D12CommandQueue>() else {
            tracing::error!("mac-loader-metal: a swap chain is made for a D3D12 command queue");
            return Err(DXGI_ERROR_INVALID_CALL.into());
        };
        let Some(layer) = mac_loader_win32::window::metal_layer(window.0 as usize) else {
            tracing::error!(window = ?window.0, "mac-loader-metal: a swap chain for a window that is not ours");
            return Err(DXGI_ERROR_INVALID_CALL.into());
        };
        // SAFETY: the window module's layer is a `CAMetalLayer *` it keeps for the window's life.
        let layer = unsafe { Retained::retain(layer as *mut CAMetalLayer) }.ok_or(windows_core::Error::from(E_INVALIDARG))?;
        if format::get(desc.Format).is_none_or(|f| f.flags & format::SHOW == 0) {
            tracing::error!(format = desc.Format.0, "mac-loader-metal: not a swap chain format");
            return Err(E_INVALIDARG.into());
        }
        if desc.BufferCount < 2 || desc.BufferCount > 16 || desc.SampleDesc.Count != 1 {
            return Err(DXGI_ERROR_INVALID_CALL.into());
        }
        (desc.Width, desc.Height) = size(window, desc.Width, desc.Height);
        let gpu = metal::gpu().ok_or(windows_core::Error::from(DXGI_ERROR_INVALID_CALL))?;
        layer.setDevice(Some(gpu));
        layer.setPixelFormat(MTLPixelFormat(format::layer(desc.Format) as usize));
        layer.setFramebufferOnly(true);
        layer.setMaximumDrawableCount(desc.BufferCount.clamp(2, 3) as usize);
        layer.setDisplaySyncEnabled(true);
        let buffers = buffers(&queue, gpu, &desc)?;
        layer.setDrawableSize(CGSize { width: f64::from(desc.Width), height: f64::from(desc.Height) });
        tracing::info!(
            width = desc.Width,
            height = desc.Height,
            format = desc.Format.0,
            buffers = desc.BufferCount,
            "mac-loader-metal: swap chain over the window's CAMetalLayer"
        );
        let chain = Chain { desc, buffers, index: 0, presents: 0, sync: true, frame_latency: 3 };
        Ok(SwapChain { factory, queue, layer: Shared(layer), window: window.0 as usize, chain: Mutex::new(chain) }.into())
    }

    fn chain(&self) -> std::sync::MutexGuard<'_, Chain> {
        self.chain.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn GetParent(&self, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        query(&self.factory, riid, out)
    }

    pub(crate) fn GetDevice(&self, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        query(&self.queue, riid, out)
    }

    pub(crate) fn GetBuffer(&self, buffer: u32, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        let chain = self.chain();
        let Some(resource) = chain.buffers.get(buffer as usize) else { return Err(DXGI_ERROR_INVALID_CALL.into()) };
        query(resource, riid, out)
    }

    pub(crate) fn GetCurrentBackBufferIndex(&self) -> u32 {
        self.chain().index
    }

    pub(crate) fn Present(&self, sync_interval: u32, flags: DXGI_PRESENT) -> HRESULT {
        if flags.contains(DXGI_PRESENT_TEST) {
            return S_OK;
        }
        match self.present(sync_interval) {
            Ok(()) => S_OK,
            Err(e) => e.code(),
        }
    }

    pub(crate) fn Present1(&self, sync_interval: u32, flags: DXGI_PRESENT, _parameters: *const DXGI_PRESENT_PARAMETERS) -> HRESULT {
        self.Present(sync_interval, flags)
    }

    fn present(&self, sync_interval: u32) -> Result<()> {
        let mut chain = self.chain();
        let sync = sync_interval > 0;
        if sync != chain.sync {
            self.layer.setDisplaySyncEnabled(sync);
            chain.sync = sync;
        }
        let back = chain.buffers[chain.index as usize].clone();
        chain.index = (chain.index + 1) % chain.desc.BufferCount;
        chain.presents = chain.presents.wrapping_add(1);
        drop(chain);
        let Some(picture) = Resource::of(&back).and_then(Resource::texture).cloned() else {
            return Err(DXGI_ERROR_INVALID_CALL.into());
        };
        // Waits up to a second for a drawable (the layer has two or three); none means the window
        // cannot show one now (it is hidden, or the display asleep): the frame is dropped.
        let Some(drawable) = self.layer.nextDrawable() else {
            if DROPPED.fetch_add(1, Ordering::Relaxed) == 0 {
                tracing::warn!("mac-loader-metal: Present: the layer gave no drawable; frame dropped");
            }
            return Ok(());
        };
        let pipeline = pipeline(self.layer.pixelFormat())?;
        let queue = self.queue.cast::<ID3D12CommandQueue>()?;
        // SAFETY: every queue in the process is ours.
        let queue = unsafe { AsImpl::<Queue>::as_impl(&queue) };
        let buffer = queue.buffer()?;
        let pass = MTLRenderPassDescriptor::new();
        // SAFETY: attachment 0 is always there.
        let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        attachment.setTexture(Some(&drawable.texture()));
        attachment.setLoadAction(MTLLoadAction::DontCare);
        attachment.setStoreAction(MTLStoreAction::Store);
        let Some(encoder) = buffer.renderCommandEncoderWithDescriptor(&pass) else {
            return Err(DXGI_ERROR_INVALID_CALL.into());
        };
        encoder.setRenderPipelineState(&pipeline);
        // SAFETY: the pipeline reads texture 0 and draws three vertices made from their index.
        unsafe {
            encoder.setFragmentTexture_atIndex(Some(&picture), 0);
            encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
        }
        encoder.endEncoding();
        buffer.presentDrawable(ProtocolObject::<dyn MTLDrawable>::from_ref(&*drawable));
        buffer.commit();
        SHOWN.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    pub(crate) fn GetDesc1(&self) -> Result<DXGI_SWAP_CHAIN_DESC1> {
        Ok(self.chain().desc)
    }

    pub(crate) fn GetDesc(&self) -> Result<DXGI_SWAP_CHAIN_DESC> {
        let d = self.chain().desc;
        Ok(DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC { Width: d.Width, Height: d.Height, Format: d.Format, ..Default::default() },
            SampleDesc: d.SampleDesc,
            BufferUsage: d.BufferUsage,
            BufferCount: d.BufferCount,
            OutputWindow: HWND(self.window as *mut c_void),
            Windowed: BOOL(1),
            SwapEffect: d.SwapEffect,
            Flags: d.Flags,
        })
    }

    pub(crate) fn GetHwnd(&self) -> Result<HWND> {
        Ok(HWND(self.window as *mut c_void))
    }

    /// New buffers of the new count, size and format (0: as before; a size of 0: the window's).
    pub(crate) fn ResizeBuffers(
        &self,
        count: u32,
        width: u32,
        height: u32,
        new_format: DXGI_FORMAT,
        flags: &DXGI_SWAP_CHAIN_FLAG,
    ) -> Result<()> {
        let mut chain = self.chain();
        let mut desc = chain.desc;
        if count != 0 {
            desc.BufferCount = count;
        }
        if new_format != DXGI_FORMAT_UNKNOWN {
            if format::get(new_format).is_none_or(|f| f.flags & format::SHOW == 0) {
                return Err(E_INVALIDARG.into());
            }
            desc.Format = new_format;
        }
        (desc.Width, desc.Height) = size(HWND(self.window as *mut c_void), width, height);
        desc.Flags = flags.0 as u32;
        let gpu = metal::gpu().ok_or(windows_core::Error::from(DXGI_ERROR_INVALID_CALL))?;
        // The old buffers go (the GPU layer has let them go; Metal keeps a texture the GPU still
        // reads until it is done).
        chain.buffers = buffers(&self.queue, gpu, &desc)?;
        chain.desc = desc;
        chain.index = 0;
        self.layer.setPixelFormat(MTLPixelFormat(format::layer(desc.Format) as usize));
        self.layer.setDrawableSize(CGSize { width: f64::from(desc.Width), height: f64::from(desc.Height) });
        tracing::info!(width = desc.Width, height = desc.Height, format = desc.Format.0, "mac-loader-metal: swap chain resized");
        Ok(())
    }

    /// Windowed always: macOS' own full screen (the window's) does that job.
    pub(crate) fn GetFullscreenState(&self, fullscreen: *mut BOOL, _target: windows_core::OutRef<IDXGIOutput>) -> Result<()> {
        if !fullscreen.is_null() {
            // SAFETY: the caller's.
            unsafe { fullscreen.write(BOOL(0)) };
        }
        Ok(())
    }

    pub(crate) fn SetFullscreenState(&self, _fullscreen: BOOL, _target: windows_core::Ref<IDXGIOutput>) -> Result<()> {
        Ok(())
    }

    pub(crate) fn GetLastPresentCount(&self) -> Result<u32> {
        Ok(self.chain().presents)
    }

    pub(crate) fn SetMaximumFrameLatency(&self, latency: u32) -> Result<()> {
        if latency == 0 || latency > 16 {
            return Err(E_INVALIDARG.into());
        }
        self.chain().frame_latency = latency;
        Ok(())
    }

    pub(crate) fn GetMaximumFrameLatency(&self) -> Result<u32> {
        Ok(self.chain().frame_latency)
    }

    /// sRGB on every format; HDR (scRGB, HDR10) comes with the screen's HDR.
    pub(crate) fn CheckColorSpaceSupport(&self, space: DXGI_COLOR_SPACE_TYPE) -> Result<u32> {
        Ok(if space == DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709 { DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT.0 as u32 } else { 0 })
    }

    pub(crate) fn SetColorSpace1(&self, space: DXGI_COLOR_SPACE_TYPE) -> Result<()> {
        if space == DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709 { Ok(()) } else { Err(E_INVALIDARG.into()) }
    }
}

/// The size asked for, or for 0 the window's client area.
fn size(window: HWND, width: u32, height: u32) -> (u32, u32) {
    if width != 0 && height != 0 {
        return (width, height);
    }
    let mut rect = [0i32; 4];
    // SAFETY: a window of ours, and a rectangle to fill.
    let known = unsafe { mac_loader_win32::window::GetClientRect(window.0, &mut rect) } != 0;
    let (w, h) = if known { ((rect[2] - rect[0]).max(1) as u32, (rect[3] - rect[1]).max(1) as u32) } else { (1280, 720) };
    (if width == 0 { w } else { width }, if height == 0 { h } else { height })
}

/// The back buffers for `desc`.
fn buffers(
    queue: &ID3D12CommandQueue,
    gpu: &ProtocolObject<dyn MTLDevice>,
    desc: &DXGI_SWAP_CHAIN_DESC1,
) -> Result<Vec<ID3D12Resource>> {
    let device: ID3D12Device = {
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: a plain query for the queue's device.
        unsafe { queue.GetDevice(&mut device) }?;
        device.ok_or(windows_core::Error::from(DXGI_ERROR_INVALID_CALL))?
    };
    let mut flags = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
    if (desc.BufferUsage & DXGI_USAGE_UNORDERED_ACCESS).0 != 0 {
        flags |= D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    }
    let resource = D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(desc.Width),
        Height: desc.Height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: desc.Format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    };
    (0..desc.BufferCount)
        .map(|i| {
            // In the GPU's memory, and viewed in the other formats of their family (an sRGB render
            // target of a plain back buffer), as DXGI's are.
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let buffer = Resource::committed(device.clone(), gpu, &heap, D3D12_HEAP_FLAG_NONE, &resource, true)?;
            // SAFETY: a plain name for the texture.
            let _ = unsafe { buffer.SetName(&windows_core::HSTRING::from(format!("back buffer {i}"))) };
            Ok(buffer.into())
        })
        .collect()
}

/// The pass that draws a back buffer into a drawable: three vertices that
/// cover it, and a fragment that reads the buffer's pixel at its own.
const PRESENT: &str = r"
#include <metal_stdlib>
using namespace metal;

vertex float4 mac_loader_present_vertex(uint id [[vertex_id]]) {
    float2 uv = float2((id << 1) & 2, id & 2);
    return float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
}

fragment float4 mac_loader_present_fragment(float4 position [[position]],
                                            texture2d<float, access::read> picture [[texture(0)]]) {
    uint2 last = uint2(picture.get_width() - 1, picture.get_height() - 1);
    return picture.read(min(uint2(position.xy), last));
}
";

/// The present pass's pipeline for a layer of `format`, made once per format.
pub(crate) fn pipeline(format: MTLPixelFormat) -> Result<Shared<ProtocolObject<dyn MTLRenderPipelineState>>> {
    type Made = Mutex<Vec<(usize, Shared<ProtocolObject<dyn MTLRenderPipelineState>>)>>;
    static MADE: OnceLock<Made> = OnceLock::new();
    let made = MADE.get_or_init(Made::default);
    let mut made = made.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, pipeline)) = made.iter().find(|(f, _)| *f == format.0) {
        return Ok(pipeline.clone());
    }
    let gpu = metal::gpu().ok_or(windows_core::Error::from(DXGI_ERROR_INVALID_CALL))?;
    let failed = |what: &str, e: &dyn std::fmt::Display| {
        tracing::error!(error = %e, "mac-loader-metal: the present pass: {what}");
        windows_core::Error::from(DXGI_ERROR_INVALID_CALL)
    };
    let library = gpu
        .newLibraryWithSource_options_error(&NSString::from_str(PRESENT), None)
        .map_err(|e| failed("its shaders did not compile", &e.localizedDescription()))?;
    let function = |name: &str| library.newFunctionWithName(&NSString::from_str(name));
    let (Some(vertex), Some(fragment)) = (function("mac_loader_present_vertex"), function("mac_loader_present_fragment"))
    else {
        return Err(failed("its functions are missing", &"newFunctionWithName"));
    };
    let desc = MTLRenderPipelineDescriptor::new();
    desc.setVertexFunction(Some(&vertex));
    desc.setFragmentFunction(Some(&fragment));
    // SAFETY: attachment 0 is always there.
    unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) }.setPixelFormat(format);
    let pipeline = gpu
        .newRenderPipelineStateWithDescriptor_error(&desc)
        .map_err(|e| failed("its pipeline was refused", &e.localizedDescription()))?;
    let pipeline = Shared(pipeline);
    made.push((format.0, pipeline.clone()));
    Ok(pipeline)
}
