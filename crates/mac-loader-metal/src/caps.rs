//! What the device says about itself: `ID3D12Device::CheckFeatureSupport`,
//! `IDXGIFactory5::CheckFeatureSupport` and the adapter's description,
//! answered from what Metal reports about the GPU ([`Caps`]).
//!
//! The answers are what the backend does or will do by the end of the plan
//! (HANDOFF.md, "The Metal backend: the plan"), never more than Metal can:
//! - resources: binding tier 3 and heap tier 2 (Metal's argument buffers and
//!   heaps, M3), unified memory that the CPU and the GPU both see;
//! - shaders: model 6.6 at most (what Apple's Metal Shader Converter takes,
//!   M4), waves of 32 lanes, 64-bit integers, no doubles;
//! - barriers: enhanced barriers, which cost nothing here because Metal
//!   tracks every resource's hazards itself (M5);
//! - not yet: mesh shaders and ray tracing (M6), tiled resources, variable
//!   rate shading, sampler feedback, the depth bounds test, view instancing.
//!
//! Plain code over plain numbers, so it is tested on Linux too.

use std::ffi::c_void;

use windows::Win32::Foundation::{E_INVALIDARG, LUID};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::Win32::Graphics::Dxgi::{DXGI_FEATURE, DXGI_FEATURE_PRESENT_ALLOW_TEARING};
use windows_core::{BOOL, Result};

use crate::format;

/// Apple's PCI vendor id, as DXGI reports a GPU's maker.
pub const APPLE: u32 = 0x106B;

/// The feature level the device reports: what the GPU layer asks for.
pub const FEATURE_LEVEL: D3D_FEATURE_LEVEL = D3D_FEATURE_LEVEL_12_0;

/// The highest shader model: what the Metal Shader Converter takes.
pub const SHADER_MODEL: D3D_SHADER_MODEL = D3D_SHADER_MODEL_6_6;

/// The GPU, as Metal describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    /// `MTLDevice.name` ("Apple A18 Pro GPU").
    pub name: String,
    /// `MTLDevice.registryID`: the adapter's LUID.
    pub registry_id: u64,
    /// `MTLDevice.hasUnifiedMemory`: true on every Apple silicon Mac.
    pub unified_memory: bool,
    /// `MTLDevice.recommendedMaxWorkingSetSize`: how much the GPU may use
    /// before it slows (the budget DXGI reports).
    pub working_set: u64,
    /// The newest `MTLGPUFamilyApple<n>` the GPU is a member of (7 for M1,
    /// 9 for the A17 Pro, M3, M4 and A18 Pro).
    pub apple_family: u32,
    /// `MTLDevice.supportsBCTextureCompression`: BC1 to BC7, the game's
    /// texture formats.
    pub bc: bool,
    /// `MTLDevice.supportsRaytracing`.
    pub raytracing: bool,
}

impl Caps {
    /// The adapter's LUID: the registry id's two halves.
    pub fn luid(&self) -> LUID {
        LUID { LowPart: self.registry_id as u32, HighPart: (self.registry_id >> 32) as i32 }
    }

    /// `DXGI_ADAPTER_DESC1::Description`: the name in UTF-16, cut to fit
    /// with its closing zero.
    pub fn description(&self) -> [u16; 128] {
        let mut out = [0u16; 128];
        for (slot, unit) in out[..127].iter_mut().zip(self.name.encode_utf16()) {
            *slot = unit;
        }
        out
    }
}

/// Fills the structure `data` of `size` bytes as type `T`, if that is its
/// size; else `E_INVALIDARG`, as D3D12 answers a wrong size.
///
/// # Safety
/// `data` is writable for `size` bytes.
unsafe fn fill<T: Copy>(data: *mut c_void, size: u32, fill: impl FnOnce(&mut T)) -> Result<()> {
    if data.is_null() || size as usize != size_of::<T>() {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: the caller's: `data` holds a `T` (the caller's own, filled in place: some
    // fields are inputs).
    let value = unsafe { &mut *data.cast::<T>() };
    fill(value);
    Ok(())
}

/// Zeroes the structure (every field "not supported"), then fills it.
///
/// # Safety
/// As [`fill`].
unsafe fn zeroed<T: Copy + Default>(data: *mut c_void, size: u32, set: impl FnOnce(&mut T)) -> Result<()> {
    // SAFETY: the caller's.
    unsafe {
        fill(data, size, |value: &mut T| {
            *value = T::default();
            set(value);
        })
    }
}

/// `ID3D12Device::CheckFeatureSupport`: the feature's structure filled for
/// this GPU, `E_INVALIDARG` for a feature not known here (as an older
/// runtime answers one it does not know) or a structure of the wrong size.
///
/// # Safety
/// `data` is writable for `size` bytes and holds the feature's inputs.
pub unsafe fn check(caps: &Caps, feature: D3D12_FEATURE, data: *mut c_void, size: u32) -> Result<()> {
    // SAFETY: the caller's, for every arm: `data` is `size` bytes.
    unsafe {
        match feature {
            D3D12_FEATURE_D3D12_OPTIONS => zeroed(data, size, |o: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS| {
                o.MinPrecisionSupport = D3D12_SHADER_MIN_PRECISION_SUPPORT_16_BIT;
                o.TiledResourcesTier = D3D12_TILED_RESOURCES_TIER_NOT_SUPPORTED;
                o.ResourceBindingTier = D3D12_RESOURCE_BINDING_TIER_3;
                o.TypedUAVLoadAdditionalFormats = BOOL(1);
                o.ConservativeRasterizationTier = D3D12_CONSERVATIVE_RASTERIZATION_TIER_NOT_SUPPORTED;
                o.MaxGPUVirtualAddressBitsPerResource = 40;
                o.CrossNodeSharingTier = D3D12_CROSS_NODE_SHARING_TIER_NOT_SUPPORTED;
                o.ResourceHeapTier = D3D12_RESOURCE_HEAP_TIER_2;
            }),
            D3D12_FEATURE_ARCHITECTURE => fill(data, size, |o: &mut D3D12_FEATURE_DATA_ARCHITECTURE| {
                o.TileBasedRenderer = BOOL(1);
                o.UMA = BOOL::from(caps.unified_memory);
                o.CacheCoherentUMA = BOOL::from(caps.unified_memory);
            }),
            D3D12_FEATURE_ARCHITECTURE1 => fill(data, size, |o: &mut D3D12_FEATURE_DATA_ARCHITECTURE1| {
                o.TileBasedRenderer = BOOL(1);
                o.UMA = BOOL::from(caps.unified_memory);
                o.CacheCoherentUMA = BOOL::from(caps.unified_memory);
                o.IsolatedMMU = BOOL(1);
            }),
            D3D12_FEATURE_FEATURE_LEVELS => feature_levels(data, size),
            D3D12_FEATURE_FORMAT_SUPPORT => fill(data, size, |o: &mut D3D12_FEATURE_DATA_FORMAT_SUPPORT| {
                (o.Support1, o.Support2) = format::support(caps, o.Format);
            }),
            D3D12_FEATURE_MULTISAMPLE_QUALITY_LEVELS => {
                fill(data, size, |o: &mut D3D12_FEATURE_DATA_MULTISAMPLE_QUALITY_LEVELS| {
                    o.NumQualityLevels = u32::from(multisample(o.Format, o.SampleCount));
                })
            }
            D3D12_FEATURE_FORMAT_INFO => {
                let mut known = true;
                fill(data, size, |o: &mut D3D12_FEATURE_DATA_FORMAT_INFO| match format::get(o.Format) {
                    Some(f) => o.PlaneCount = f.planes(),
                    None => known = false,
                })?;
                if known { Ok(()) } else { Err(E_INVALIDARG.into()) }
            }
            D3D12_FEATURE_GPU_VIRTUAL_ADDRESS_SUPPORT => {
                fill(data, size, |o: &mut D3D12_FEATURE_DATA_GPU_VIRTUAL_ADDRESS_SUPPORT| {
                    o.MaxGPUVirtualAddressBitsPerResource = 40;
                    o.MaxGPUVirtualAddressBitsPerProcess = 40;
                })
            }
            D3D12_FEATURE_SHADER_MODEL => shader_model(data, size),
            D3D12_FEATURE_D3D12_OPTIONS1 => fill(data, size, |o: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS1| {
                o.WaveOps = BOOL(1);
                o.WaveLaneCountMin = 32;
                o.WaveLaneCountMax = 32;
                // Apple's GPU cores run 4 SIMD groups of 32 lanes at once; the A18 Pro has 6 cores.
                o.TotalLaneCount = 6 * 4 * 32;
                o.ExpandedComputeResourceStates = BOOL(1);
                o.Int64ShaderOps = BOOL(1);
            }),
            D3D12_FEATURE_ROOT_SIGNATURE => root_signature(data, size),
            D3D12_FEATURE_D3D12_OPTIONS2 => zeroed(data, size, |o: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS2| {
                o.ProgrammableSamplePositionsTier = D3D12_PROGRAMMABLE_SAMPLE_POSITIONS_TIER_NOT_SUPPORTED;
            }),
            D3D12_FEATURE_SHADER_CACHE => zeroed(data, size, |o: &mut D3D12_FEATURE_DATA_SHADER_CACHE| {
                o.SupportFlags = D3D12_SHADER_CACHE_SUPPORT_NONE;
            }),
            D3D12_FEATURE_COMMAND_QUEUE_PRIORITY => {
                fill(data, size, |o: &mut D3D12_FEATURE_DATA_COMMAND_QUEUE_PRIORITY| {
                    o.PriorityForTypeIsSupported = BOOL::from(
                        o.Priority == D3D12_COMMAND_QUEUE_PRIORITY_NORMAL.0 as u32
                            || o.Priority == D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0 as u32,
                    );
                })
            }
            D3D12_FEATURE_D3D12_OPTIONS3 => zeroed(data, size, |o: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS3| {
                o.CastingFullyTypedFormatSupported = BOOL(1);
                o.ViewInstancingTier = D3D12_VIEW_INSTANCING_TIER_NOT_SUPPORTED;
            }),
            D3D12_FEATURE_D3D12_OPTIONS4 => zeroed(data, size, |o: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS4| {
                o.SharedResourceCompatibilityTier = D3D12_SHARED_RESOURCE_COMPATIBILITY_TIER_0;
                o.Native16BitShaderOpsSupported = BOOL(1);
            }),
            D3D12_FEATURE_D3D12_OPTIONS5 => zeroed(data, size, |o: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS5| {
                o.RenderPassesTier = D3D12_RENDER_PASS_TIER_0;
                o.RaytracingTier = D3D12_RAYTRACING_TIER_NOT_SUPPORTED;
            }),
            D3D12_FEATURE_D3D12_OPTIONS6 => zeroed(data, size, |o: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS6| {
                o.VariableShadingRateTier = D3D12_VARIABLE_SHADING_RATE_TIER_NOT_SUPPORTED;
            }),
            D3D12_FEATURE_D3D12_OPTIONS7 => zeroed(data, size, |o: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS7| {
                o.MeshShaderTier = D3D12_MESH_SHADER_TIER_NOT_SUPPORTED;
                o.SamplerFeedbackTier = D3D12_SAMPLER_FEEDBACK_TIER_NOT_SUPPORTED;
            }),
            D3D12_FEATURE_D3D12_OPTIONS8 => zeroed(data, size, |_: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS8| {}),
            D3D12_FEATURE_D3D12_OPTIONS9 => zeroed(data, size, |o: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS9| {
                o.AtomicInt64OnTypedResourceSupported = BOOL(0);
                o.WaveMMATier = D3D12_WAVE_MMA_TIER_NOT_SUPPORTED;
            }),
            D3D12_FEATURE_D3D12_OPTIONS10 => zeroed(data, size, |_: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS10| {}),
            D3D12_FEATURE_D3D12_OPTIONS11 => zeroed(data, size, |_: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS11| {}),
            D3D12_FEATURE_D3D12_OPTIONS12 => zeroed(data, size, |o: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS12| {
                o.MSPrimitivesPipelineStatisticIncludesCulledPrimitives = D3D12_TRI_STATE_FALSE;
                o.EnhancedBarriersSupported = BOOL(1);
            }),
            D3D12_FEATURE_D3D12_OPTIONS13 => zeroed(data, size, |o: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS13| {
                o.UnrestrictedBufferTextureCopyPitchSupported = BOOL(1);
            }),
            D3D12_FEATURE_D3D12_OPTIONS14 => zeroed(data, size, |_: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS14| {}),
            D3D12_FEATURE_D3D12_OPTIONS15 => zeroed(data, size, |_: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS15| {}),
            D3D12_FEATURE_D3D12_OPTIONS16 => zeroed(data, size, |_: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS16| {}),
            D3D12_FEATURE_D3D12_OPTIONS17 => zeroed(data, size, |_: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS17| {}),
            D3D12_FEATURE_D3D12_OPTIONS18 => zeroed(data, size, |_: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS18| {}),
            D3D12_FEATURE_D3D12_OPTIONS19 => zeroed(data, size, |_: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS19| {}),
            D3D12_FEATURE_D3D12_OPTIONS20 => zeroed(data, size, |_: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS20| {}),
            D3D12_FEATURE_D3D12_OPTIONS21 => zeroed(data, size, |_: &mut D3D12_FEATURE_DATA_D3D12_OPTIONS21| {}),
            _ => Err(E_INVALIDARG.into()),
        }
    }
}

/// `D3D12_FEATURE_FEATURE_LEVELS`: the highest of the levels asked for
/// that the device has.
///
/// # Safety
/// As [`check`].
unsafe fn feature_levels(data: *mut c_void, size: u32) -> Result<()> {
    let mut asked = Vec::new();
    // SAFETY: the caller's: the structure, and the array of levels it points to.
    unsafe {
        fill(data, size, |o: &mut D3D12_FEATURE_DATA_FEATURE_LEVELS| {
            if !o.pFeatureLevelsRequested.is_null() {
                asked.extend_from_slice(std::slice::from_raw_parts(o.pFeatureLevelsRequested, o.NumFeatureLevels as usize));
            }
        })?;
        let best = asked.iter().copied().filter(|l| l.0 <= FEATURE_LEVEL.0).max_by_key(|l| l.0);
        match best {
            Some(level) => fill(data, size, |o: &mut D3D12_FEATURE_DATA_FEATURE_LEVELS| o.MaxSupportedFeatureLevel = level),
            None => Err(E_INVALIDARG.into()),
        }
    }
}

/// `D3D12_FEATURE_SHADER_MODEL`: the highest model up to the one asked for.
///
/// # Safety
/// As [`check`].
unsafe fn shader_model(data: *mut c_void, size: u32) -> Result<()> {
    // SAFETY: the caller's.
    unsafe {
        fill(data, size, |o: &mut D3D12_FEATURE_DATA_SHADER_MODEL| {
            if o.HighestShaderModel.0 > SHADER_MODEL.0 {
                o.HighestShaderModel = SHADER_MODEL;
            }
        })
    }
}

/// `D3D12_FEATURE_ROOT_SIGNATURE`: version 1.1 at most.
///
/// # Safety
/// As [`check`].
unsafe fn root_signature(data: *mut c_void, size: u32) -> Result<()> {
    // SAFETY: the caller's.
    unsafe {
        fill(data, size, |o: &mut D3D12_FEATURE_DATA_ROOT_SIGNATURE| {
            if o.HighestVersion.0 > D3D_ROOT_SIGNATURE_VERSION_1_1.0 {
                o.HighestVersion = D3D_ROOT_SIGNATURE_VERSION_1_1;
            }
        })
    }
}

/// Whether `format` renders with `count` samples: 1 always (for a known
/// format), 2 and 4 where it can be a multisampled target, as on every
/// Apple GPU; 8 is not on Apple's.
pub fn multisample(format: DXGI_FORMAT, count: u32) -> bool {
    let Some(f) = format::get(format) else { return false };
    match count {
        1 => true,
        2 | 4 => f.flags & format::MSAA != 0,
        _ => false,
    }
}

/// `IDXGIFactory5::CheckFeatureSupport`: presents may tear (a swap chain
/// whose layer does not wait for the display).
///
/// # Safety
/// `data` is writable for `size` bytes.
pub unsafe fn check_dxgi(feature: DXGI_FEATURE, data: *mut c_void, size: u32) -> Result<()> {
    match feature {
        // SAFETY: the caller's.
        DXGI_FEATURE_PRESENT_ALLOW_TEARING => unsafe { fill(data, size, |o: &mut BOOL| *o = BOOL(1)) },
        _ => Err(E_INVALIDARG.into()),
    }
}

#[cfg(test)]
mod tests;
