//! DXGI's formats as Metal's: each `DXGI_FORMAT` the backend knows, the
//! `MTLPixelFormat` that holds it, and what a texture of it can do on an
//! Apple GPU (render, blend, store from a shader, multisample, depth).
//!
//! The Metal side is the raw `MTLPixelFormat` number, so the table is plain
//! data, tested on Linux; on a Mac a test checks the numbers against
//! `objc2-metal`'s. Notes:
//! - Apple GPUs have no 24-bit depth: `D24_UNORM_S8_UINT` is held as
//!   32-bit float depth with 8-bit stencil, which keeps every value.
//! - A typeless format is held as one of its family; views name the type.
//! - The three-channel 32-bit formats (`R32G32B32_*`) have no Metal
//!   texture format: buffers only.

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FORMAT_SUPPORT1, D3D12_FORMAT_SUPPORT1_BACK_BUFFER_CAST, D3D12_FORMAT_SUPPORT1_BLENDABLE,
    D3D12_FORMAT_SUPPORT1_BUFFER, D3D12_FORMAT_SUPPORT1_CAST_WITHIN_BIT_LAYOUT, D3D12_FORMAT_SUPPORT1_DEPTH_STENCIL,
    D3D12_FORMAT_SUPPORT1_DISPLAY, D3D12_FORMAT_SUPPORT1_IA_INDEX_BUFFER, D3D12_FORMAT_SUPPORT1_IA_VERTEX_BUFFER,
    D3D12_FORMAT_SUPPORT1_MIP, D3D12_FORMAT_SUPPORT1_MULTISAMPLE_LOAD, D3D12_FORMAT_SUPPORT1_MULTISAMPLE_RENDERTARGET,
    D3D12_FORMAT_SUPPORT1_MULTISAMPLE_RESOLVE, D3D12_FORMAT_SUPPORT1_NONE, D3D12_FORMAT_SUPPORT1_RENDER_TARGET,
    D3D12_FORMAT_SUPPORT1_SHADER_GATHER, D3D12_FORMAT_SUPPORT1_SHADER_GATHER_COMPARISON, D3D12_FORMAT_SUPPORT1_SHADER_LOAD,
    D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE, D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE_COMPARISON, D3D12_FORMAT_SUPPORT1_TEXTURE1D,
    D3D12_FORMAT_SUPPORT1_TEXTURE2D, D3D12_FORMAT_SUPPORT1_TEXTURE3D, D3D12_FORMAT_SUPPORT1_TEXTURECUBE,
    D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW, D3D12_FORMAT_SUPPORT2, D3D12_FORMAT_SUPPORT2_NONE,
    D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD, D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

use crate::caps::Caps;

/// Read by shaders (loads and samples): every format that is not typeless.
pub const READ: u16 = 256;
/// A render target.
pub const RENDER: u16 = 1;
/// Blending into it.
pub const BLEND: u16 = 2;
/// Shader stores and typed loads (a typed UAV).
pub const STORE: u16 = 4;
/// A multisampled render target (2 or 4 samples).
pub const MSAA: u16 = 8;
/// A depth buffer.
pub const DEPTH: u16 = 16;
/// With stencil: a second plane.
pub const STENCIL: u16 = 32;
/// Block-compressed (BC): needs [`Caps::bc`].
pub const BC: u16 = 64;
/// The format swap chains show (`DISPLAY`).
pub const SHOW: u16 = 128;

/// A DXGI format as Metal holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// The DXGI format (its number).
    pub dxgi: u32,
    /// The `MTLPixelFormat` that holds it (its number).
    pub metal: u64,
    /// What it can do: [`RENDER`], [`BLEND`] and the rest.
    pub flags: u16,
}

impl Format {
    /// Planes, as `D3D12_FEATURE_FORMAT_INFO` counts them: depth and stencil are two.
    pub fn planes(&self) -> u8 {
        if self.flags & STENCIL != 0 { 2 } else { 1 }
    }
}

/// `MTLPixelFormat` numbers (Metal's `MTLPixelFormat.h`).
pub mod mtl {
    pub const A8_UNORM: u64 = 1;
    pub const R8_UNORM: u64 = 10;
    pub const R8_SNORM: u64 = 12;
    pub const R8_UINT: u64 = 13;
    pub const R8_SINT: u64 = 14;
    pub const R16_UNORM: u64 = 20;
    pub const R16_SNORM: u64 = 22;
    pub const R16_UINT: u64 = 23;
    pub const R16_SINT: u64 = 24;
    pub const R16_FLOAT: u64 = 25;
    pub const RG8_UNORM: u64 = 30;
    pub const RG8_SNORM: u64 = 32;
    pub const RG8_UINT: u64 = 33;
    pub const RG8_SINT: u64 = 34;
    pub const B5G6R5_UNORM: u64 = 40;
    pub const BGR5A1_UNORM: u64 = 43;
    pub const R32_UINT: u64 = 53;
    pub const R32_SINT: u64 = 54;
    pub const R32_FLOAT: u64 = 55;
    pub const RG16_UNORM: u64 = 60;
    pub const RG16_SNORM: u64 = 62;
    pub const RG16_UINT: u64 = 63;
    pub const RG16_SINT: u64 = 64;
    pub const RG16_FLOAT: u64 = 65;
    pub const RGBA8_UNORM: u64 = 70;
    pub const RGBA8_UNORM_SRGB: u64 = 71;
    pub const RGBA8_SNORM: u64 = 72;
    pub const RGBA8_UINT: u64 = 73;
    pub const RGBA8_SINT: u64 = 74;
    pub const BGRA8_UNORM: u64 = 80;
    pub const BGRA8_UNORM_SRGB: u64 = 81;
    pub const RGB10A2_UNORM: u64 = 90;
    pub const RGB10A2_UINT: u64 = 91;
    pub const RG11B10_FLOAT: u64 = 92;
    pub const RGB9E5_FLOAT: u64 = 93;
    pub const RG32_UINT: u64 = 103;
    pub const RG32_SINT: u64 = 104;
    pub const RG32_FLOAT: u64 = 105;
    pub const RGBA16_UNORM: u64 = 110;
    pub const RGBA16_SNORM: u64 = 112;
    pub const RGBA16_UINT: u64 = 113;
    pub const RGBA16_SINT: u64 = 114;
    pub const RGBA16_FLOAT: u64 = 115;
    pub const RGBA32_UINT: u64 = 123;
    pub const RGBA32_SINT: u64 = 124;
    pub const RGBA32_FLOAT: u64 = 125;
    pub const BC1_RGBA: u64 = 130;
    pub const BC1_RGBA_SRGB: u64 = 131;
    pub const BC2_RGBA: u64 = 132;
    pub const BC2_RGBA_SRGB: u64 = 133;
    pub const BC3_RGBA: u64 = 134;
    pub const BC3_RGBA_SRGB: u64 = 135;
    pub const BC4_R_UNORM: u64 = 140;
    pub const BC4_R_SNORM: u64 = 141;
    pub const BC5_RG_UNORM: u64 = 142;
    pub const BC5_RG_SNORM: u64 = 143;
    pub const BC6H_RGB_FLOAT: u64 = 150;
    pub const BC6H_RGB_UFLOAT: u64 = 151;
    pub const BC7_RGBA_UNORM: u64 = 152;
    pub const BC7_RGBA_UNORM_SRGB: u64 = 153;
    pub const DEPTH16_UNORM: u64 = 250;
    pub const DEPTH32_FLOAT: u64 = 252;
    pub const DEPTH32_FLOAT_STENCIL8: u64 = 260;
    pub const X32_STENCIL8: u64 = 261;
}

const COLOR: u16 = READ | RENDER | BLEND | STORE | MSAA;
const INT: u16 = READ | RENDER | STORE | MSAA;
const BCN: u16 = READ | BC;

/// Every format the backend knows, by DXGI number.
#[rustfmt::skip]
const TABLE: &[Format] = &[
    f(1, mtl::RGBA32_FLOAT, 0),                       // R32G32B32A32_TYPELESS
    f(2, mtl::RGBA32_FLOAT, READ | RENDER | STORE),          // R32G32B32A32_FLOAT
    f(3, mtl::RGBA32_UINT, READ | RENDER | STORE),           // R32G32B32A32_UINT
    f(4, mtl::RGBA32_SINT, READ | RENDER | STORE),           // R32G32B32A32_SINT
    f(9, mtl::RGBA16_FLOAT, 0),                       // R16G16B16A16_TYPELESS
    f(10, mtl::RGBA16_FLOAT, COLOR | SHOW),           // R16G16B16A16_FLOAT
    f(11, mtl::RGBA16_UNORM, COLOR),                  // R16G16B16A16_UNORM
    f(12, mtl::RGBA16_UINT, INT),                     // R16G16B16A16_UINT
    f(13, mtl::RGBA16_SNORM, COLOR),                  // R16G16B16A16_SNORM
    f(14, mtl::RGBA16_SINT, INT),                     // R16G16B16A16_SINT
    f(15, mtl::RG32_FLOAT, 0),                        // R32G32_TYPELESS
    f(16, mtl::RG32_FLOAT, READ | RENDER | STORE | MSAA),    // R32G32_FLOAT
    f(17, mtl::RG32_UINT, INT),                       // R32G32_UINT
    f(18, mtl::RG32_SINT, INT),                       // R32G32_SINT
    f(19, mtl::DEPTH32_FLOAT_STENCIL8, STENCIL),      // R32G8X24_TYPELESS
    f(20, mtl::DEPTH32_FLOAT_STENCIL8, READ | DEPTH | STENCIL | MSAA), // D32_FLOAT_S8X24_UINT
    f(21, mtl::DEPTH32_FLOAT_STENCIL8, READ | STENCIL),      // R32_FLOAT_X8X24_TYPELESS
    f(22, mtl::X32_STENCIL8, READ | STENCIL),                // X32_TYPELESS_G8X24_UINT
    f(23, mtl::RGB10A2_UNORM, 0),                     // R10G10B10A2_TYPELESS
    f(24, mtl::RGB10A2_UNORM, COLOR | SHOW),          // R10G10B10A2_UNORM
    f(25, mtl::RGB10A2_UINT, INT),                    // R10G10B10A2_UINT
    f(26, mtl::RG11B10_FLOAT, COLOR),                 // R11G11B10_FLOAT
    f(27, mtl::RGBA8_UNORM, 0),                       // R8G8B8A8_TYPELESS
    f(28, mtl::RGBA8_UNORM, COLOR | SHOW),            // R8G8B8A8_UNORM
    f(29, mtl::RGBA8_UNORM_SRGB, READ | RENDER | BLEND | MSAA | SHOW), // R8G8B8A8_UNORM_SRGB
    f(30, mtl::RGBA8_UINT, INT),                      // R8G8B8A8_UINT
    f(31, mtl::RGBA8_SNORM, COLOR),                   // R8G8B8A8_SNORM
    f(32, mtl::RGBA8_SINT, INT),                      // R8G8B8A8_SINT
    f(33, mtl::RG16_FLOAT, 0),                        // R16G16_TYPELESS
    f(34, mtl::RG16_FLOAT, COLOR),                    // R16G16_FLOAT
    f(35, mtl::RG16_UNORM, COLOR),                    // R16G16_UNORM
    f(36, mtl::RG16_UINT, INT),                       // R16G16_UINT
    f(37, mtl::RG16_SNORM, COLOR),                    // R16G16_SNORM
    f(38, mtl::RG16_SINT, INT),                       // R16G16_SINT
    f(39, mtl::R32_FLOAT, 0),                         // R32_TYPELESS
    f(40, mtl::DEPTH32_FLOAT, READ | DEPTH | MSAA),          // D32_FLOAT
    f(41, mtl::R32_FLOAT, COLOR),                     // R32_FLOAT
    f(42, mtl::R32_UINT, INT),                        // R32_UINT
    f(43, mtl::R32_SINT, INT),                        // R32_SINT
    f(44, mtl::DEPTH32_FLOAT_STENCIL8, STENCIL),      // R24G8_TYPELESS
    f(45, mtl::DEPTH32_FLOAT_STENCIL8, READ | DEPTH | STENCIL | MSAA), // D24_UNORM_S8_UINT
    f(46, mtl::DEPTH32_FLOAT_STENCIL8, READ | STENCIL),      // R24_UNORM_X8_TYPELESS
    f(47, mtl::X32_STENCIL8, READ | STENCIL),                // X24_TYPELESS_G8_UINT
    f(48, mtl::RG8_UNORM, 0),                         // R8G8_TYPELESS
    f(49, mtl::RG8_UNORM, COLOR),                     // R8G8_UNORM
    f(50, mtl::RG8_UINT, INT),                        // R8G8_UINT
    f(51, mtl::RG8_SNORM, COLOR),                     // R8G8_SNORM
    f(52, mtl::RG8_SINT, INT),                        // R8G8_SINT
    f(53, mtl::R16_FLOAT, 0),                         // R16_TYPELESS
    f(54, mtl::R16_FLOAT, COLOR),                     // R16_FLOAT
    f(55, mtl::DEPTH16_UNORM, READ | DEPTH | MSAA),          // D16_UNORM
    f(56, mtl::R16_UNORM, COLOR),                     // R16_UNORM
    f(57, mtl::R16_UINT, INT),                        // R16_UINT
    f(58, mtl::R16_SNORM, COLOR),                     // R16_SNORM
    f(59, mtl::R16_SINT, INT),                        // R16_SINT
    f(60, mtl::R8_UNORM, 0),                          // R8_TYPELESS
    f(61, mtl::R8_UNORM, COLOR),                      // R8_UNORM
    f(62, mtl::R8_UINT, INT),                         // R8_UINT
    f(63, mtl::R8_SNORM, COLOR),                      // R8_SNORM
    f(64, mtl::R8_SINT, INT),                         // R8_SINT
    f(65, mtl::A8_UNORM, READ),                          // A8_UNORM
    f(67, mtl::RGB9E5_FLOAT, READ),                      // R9G9B9E5_SHAREDEXP
    f(70, mtl::BC1_RGBA, BC),                          // BC1_TYPELESS
    f(71, mtl::BC1_RGBA, BCN),                         // BC1_UNORM
    f(72, mtl::BC1_RGBA_SRGB, BCN),                    // BC1_UNORM_SRGB
    f(73, mtl::BC2_RGBA, BC),                          // BC2_TYPELESS
    f(74, mtl::BC2_RGBA, BCN),                         // BC2_UNORM
    f(75, mtl::BC2_RGBA_SRGB, BCN),                    // BC2_UNORM_SRGB
    f(76, mtl::BC3_RGBA, BC),                          // BC3_TYPELESS
    f(77, mtl::BC3_RGBA, BCN),                         // BC3_UNORM
    f(78, mtl::BC3_RGBA_SRGB, BCN),                    // BC3_UNORM_SRGB
    f(79, mtl::BC4_R_UNORM, BC),                       // BC4_TYPELESS
    f(80, mtl::BC4_R_UNORM, BCN),                      // BC4_UNORM
    f(81, mtl::BC4_R_SNORM, BCN),                      // BC4_SNORM
    f(82, mtl::BC5_RG_UNORM, BC),                      // BC5_TYPELESS
    f(83, mtl::BC5_RG_UNORM, BCN),                     // BC5_UNORM
    f(84, mtl::BC5_RG_SNORM, BCN),                     // BC5_SNORM
    f(85, mtl::B5G6R5_UNORM, READ | RENDER | BLEND | MSAA),  // B5G6R5_UNORM
    f(86, mtl::BGR5A1_UNORM, READ | RENDER | BLEND | MSAA),  // B5G5R5A1_UNORM
    f(87, mtl::BGRA8_UNORM, COLOR | SHOW),            // B8G8R8A8_UNORM
    f(88, mtl::BGRA8_UNORM, READ | RENDER | BLEND | MSAA),   // B8G8R8X8_UNORM
    f(90, mtl::BGRA8_UNORM, 0),                       // B8G8R8A8_TYPELESS
    f(91, mtl::BGRA8_UNORM_SRGB, READ | RENDER | BLEND | MSAA | SHOW), // B8G8R8A8_UNORM_SRGB
    f(92, mtl::BGRA8_UNORM, 0),                       // B8G8R8X8_TYPELESS
    f(93, mtl::BGRA8_UNORM_SRGB, READ | RENDER | BLEND | MSAA), // B8G8R8X8_UNORM_SRGB
    f(94, mtl::BC6H_RGB_UFLOAT, BC),                   // BC6H_TYPELESS
    f(95, mtl::BC6H_RGB_UFLOAT, BCN),                  // BC6H_UF16
    f(96, mtl::BC6H_RGB_FLOAT, BCN),                   // BC6H_SF16
    f(97, mtl::BC7_RGBA_UNORM, BC),                    // BC7_TYPELESS
    f(98, mtl::BC7_RGBA_UNORM, BCN),                   // BC7_UNORM
    f(99, mtl::BC7_RGBA_UNORM_SRGB, BCN),              // BC7_UNORM_SRGB
];

const fn f(dxgi: u32, metal: u64, flags: u16) -> Format {
    Format { dxgi, metal, flags }
}

/// What Metal holds `format` as, if anything.
pub fn get(format: DXGI_FORMAT) -> Option<Format> {
    let n = u32::try_from(format.0).ok()?;
    TABLE.binary_search_by_key(&n, |f| f.dxgi).ok().map(|i| TABLE[i])
}

/// Whether `format` is a typeless one (no shader or target reads it as it is).
pub fn typeless(format: &Format) -> bool {
    format.flags & (READ | RENDER | DEPTH) == 0
}

/// The pixel format a swap chain's layer shows a picture of `format` in: one
/// of the few a `CAMetalLayer` takes (8-bit BGRA, 10-bit RGB, 16-bit float).
pub fn layer(format: DXGI_FORMAT) -> u64 {
    match get(format).map(|f| f.metal) {
        Some(mtl::RGBA16_FLOAT) => mtl::RGBA16_FLOAT,
        Some(mtl::RGB10A2_UNORM) => mtl::RGB10A2_UNORM,
        Some(mtl::RGBA8_UNORM_SRGB | mtl::BGRA8_UNORM_SRGB) => mtl::BGRA8_UNORM_SRGB,
        _ => mtl::BGRA8_UNORM,
    }
}

/// `D3D12_FEATURE_FORMAT_SUPPORT`: what a resource of `format` can be on
/// this GPU (nothing for a format Metal does not hold, but the three-channel
/// 32-bit formats as buffers).
pub fn support(caps: &Caps, format: DXGI_FORMAT) -> (D3D12_FORMAT_SUPPORT1, D3D12_FORMAT_SUPPORT2) {
    let none = (D3D12_FORMAT_SUPPORT1_NONE, D3D12_FORMAT_SUPPORT2_NONE);
    let Some(f) = get(format) else {
        return match format.0 {
            // R32G32B32_FLOAT, _UINT, _SINT: vertices and typed buffers.
            6..=8 => (D3D12_FORMAT_SUPPORT1_BUFFER | D3D12_FORMAT_SUPPORT1_IA_VERTEX_BUFFER, D3D12_FORMAT_SUPPORT2_NONE),
            _ => none,
        };
    };
    if f.flags & BC != 0 && !caps.bc {
        return none;
    }
    let mut one = D3D12_FORMAT_SUPPORT1_TEXTURE2D
        | D3D12_FORMAT_SUPPORT1_TEXTURECUBE
        | D3D12_FORMAT_SUPPORT1_MIP
        | D3D12_FORMAT_SUPPORT1_CAST_WITHIN_BIT_LAYOUT;
    let mut two = D3D12_FORMAT_SUPPORT2_NONE;
    if f.flags & (DEPTH | STENCIL) == 0 {
        one |= D3D12_FORMAT_SUPPORT1_TEXTURE1D | D3D12_FORMAT_SUPPORT1_TEXTURE3D;
    }
    if typeless(&f) {
        return (one, two);
    }
    if f.flags & (DEPTH | STENCIL) != 0 {
        one |= D3D12_FORMAT_SUPPORT1_SHADER_LOAD;
        if f.flags & DEPTH != 0 {
            one |= D3D12_FORMAT_SUPPORT1_DEPTH_STENCIL;
        }
        if f.metal != mtl::X32_STENCIL8 {
            one |= D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE
                | D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE_COMPARISON
                | D3D12_FORMAT_SUPPORT1_SHADER_GATHER_COMPARISON;
        }
    } else {
        one |= D3D12_FORMAT_SUPPORT1_SHADER_LOAD | D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE | D3D12_FORMAT_SUPPORT1_SHADER_GATHER;
        if f.flags & BC == 0 {
            one |= D3D12_FORMAT_SUPPORT1_BUFFER | D3D12_FORMAT_SUPPORT1_IA_VERTEX_BUFFER;
        }
        // R16_UINT and R32_UINT: indices.
        if matches!(f.dxgi, 42 | 57) {
            one |= D3D12_FORMAT_SUPPORT1_IA_INDEX_BUFFER;
        }
    }
    if f.flags & RENDER != 0 {
        one |= D3D12_FORMAT_SUPPORT1_RENDER_TARGET;
    }
    if f.flags & BLEND != 0 {
        one |= D3D12_FORMAT_SUPPORT1_BLENDABLE;
    }
    if f.flags & MSAA != 0 {
        one |= D3D12_FORMAT_SUPPORT1_MULTISAMPLE_RENDERTARGET | D3D12_FORMAT_SUPPORT1_MULTISAMPLE_LOAD;
        if f.flags & (DEPTH | STENCIL) == 0 {
            one |= D3D12_FORMAT_SUPPORT1_MULTISAMPLE_RESOLVE;
        }
    }
    if f.flags & SHOW != 0 {
        one |= D3D12_FORMAT_SUPPORT1_DISPLAY | D3D12_FORMAT_SUPPORT1_BACK_BUFFER_CAST;
    }
    if f.flags & STORE != 0 {
        one |= D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW;
        two |= D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD | D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE;
    }
    (one, two)
}

/// How big a format's texels are: the bytes of one block of `width` by
/// `height` texels (1 by 1 but for the block-compressed and packed formats).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub bytes: u32,
    pub width: u32,
    pub height: u32,
}

/// The size of `format`'s texels, for every DXGI format of 1 to 99 but
/// `R1_UNORM` (whether Metal holds it or not: buffers have the
/// three-channel ones).
pub fn size(format: DXGI_FORMAT) -> Option<Size> {
    let texel = |bytes| Some(Size { bytes, width: 1, height: 1 });
    let block = |bytes| Some(Size { bytes, width: 4, height: 4 });
    match format.0 {
        1..=4 => texel(16),
        5..=8 => texel(12),
        9..=22 => texel(8),
        23..=47 | 67 | 87..=93 => texel(4),
        48..=59 | 85 | 86 => texel(2),
        60..=65 => texel(1),
        // R8G8_B8G8 and G8R8_G8B8: two texels in four bytes.
        68 | 69 => Some(Size { bytes: 4, width: 2, height: 1 }),
        70..=72 | 79..=81 => block(8),
        73..=78 | 82..=84 | 94..=99 => block(16),
        _ => None,
    }
}

/// Copies of a depth and stencil resource go one plane at a time: depth in
/// plane 0, four bytes a texel (also for 24-bit depth, padded), and stencil in
/// plane 1, one byte. The format a footprint of `plane` names, and its size.
pub fn plane(format: DXGI_FORMAT, plane: u32) -> Option<(DXGI_FORMAT, Size)> {
    let one = |bytes| Size { bytes, width: 1, height: 1 };
    match (get(format), plane) {
        (Some(f), 0) if f.planes() == 2 => Some((DXGI_FORMAT(39), one(4))), // R32_TYPELESS
        (Some(f), 1) if f.planes() == 2 => Some((DXGI_FORMAT(60), one(1))), // R8_TYPELESS
        (_, 0) => size(format).map(|s| (format, s)),
        _ => None,
    }
}

/// The pixel format of a texture of `format` that is a depth buffer
/// (`ALLOW_DEPTH_STENCIL`): the typeless and colour members of a depth
/// family are held in its depth format, so the depth view and the shader's
/// view are the same texture.
pub fn depth(format: DXGI_FORMAT) -> Option<u64> {
    match format.0 {
        // R32G8X24_TYPELESS to X32_TYPELESS_G8X24_UINT, R24G8_TYPELESS to X24_TYPELESS_G8_UINT.
        19..=22 | 44..=47 => Some(mtl::DEPTH32_FLOAT_STENCIL8),
        // R32_TYPELESS, D32_FLOAT, R32_FLOAT.
        39..=41 => Some(mtl::DEPTH32_FLOAT),
        // R16_TYPELESS, D16_UNORM, R16_UNORM.
        53 | 55 | 56 => Some(mtl::DEPTH16_UNORM),
        _ => None,
    }
}

/// Whether `metal` is a depth (or depth and stencil) pixel format.
pub fn is_depth(metal: u64) -> bool {
    matches!(metal, mtl::DEPTH16_UNORM | mtl::DEPTH32_FLOAT | mtl::DEPTH32_FLOAT_STENCIL8)
}

#[cfg(test)]
mod tests;
