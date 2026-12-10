use windows::Win32::Graphics::Dxgi::Common::*;

use super::*;

#[test]
fn the_table_is_sorted_and_each_format_once() {
    assert!(TABLE.windows(2).all(|w| w[0].dxgi < w[1].dxgi), "binary search needs it sorted");
    assert!(TABLE.iter().all(|f| f.metal != 0));
}

#[test]
fn swap_chain_formats() {
    let rgba8 = get(DXGI_FORMAT_R8G8B8A8_UNORM).unwrap();
    assert_eq!(rgba8.metal, mtl::RGBA8_UNORM);
    assert_eq!(rgba8.flags & (RENDER | SHOW), RENDER | SHOW);
    assert_eq!(get(DXGI_FORMAT_B8G8R8A8_UNORM).unwrap().metal, mtl::BGRA8_UNORM);
    assert_eq!(get(DXGI_FORMAT_R16G16B16A16_FLOAT).unwrap().metal, mtl::RGBA16_FLOAT);
    assert_eq!(get(DXGI_FORMAT_R10G10B10A2_UNORM).unwrap().metal, mtl::RGB10A2_UNORM);
    // What the layer shows each in: one of the formats a CAMetalLayer takes.
    assert_eq!(layer(DXGI_FORMAT_R8G8B8A8_UNORM), mtl::BGRA8_UNORM);
    assert_eq!(layer(DXGI_FORMAT_B8G8R8A8_UNORM), mtl::BGRA8_UNORM);
    assert_eq!(layer(DXGI_FORMAT_R8G8B8A8_UNORM_SRGB), mtl::BGRA8_UNORM_SRGB);
    assert_eq!(layer(DXGI_FORMAT_R16G16B16A16_FLOAT), mtl::RGBA16_FLOAT);
    assert_eq!(layer(DXGI_FORMAT_R10G10B10A2_UNORM), mtl::RGB10A2_UNORM);
}

#[test]
fn depth_has_no_24_bits_on_apple_gpus() {
    let d24 = get(DXGI_FORMAT_D24_UNORM_S8_UINT).unwrap();
    assert_eq!(d24.metal, mtl::DEPTH32_FLOAT_STENCIL8);
    assert_eq!(d24.planes(), 2);
    assert_eq!(get(DXGI_FORMAT_D32_FLOAT).unwrap().planes(), 1);
    assert_eq!(get(DXGI_FORMAT_X24_TYPELESS_G8_UINT).unwrap().metal, mtl::X32_STENCIL8);
}

#[test]
fn typeless_and_unknown() {
    assert!(typeless(&get(DXGI_FORMAT_R8G8B8A8_TYPELESS).unwrap()));
    assert!(typeless(&get(DXGI_FORMAT_R24G8_TYPELESS).unwrap()));
    assert!(typeless(&get(DXGI_FORMAT_BC7_TYPELESS).unwrap()));
    assert!(!typeless(&get(DXGI_FORMAT_R24_UNORM_X8_TYPELESS).unwrap()), "read as depth by shaders");
    assert!(!typeless(&get(DXGI_FORMAT_BC7_UNORM).unwrap()));
    assert!(!typeless(&get(DXGI_FORMAT_A8_UNORM).unwrap()));
    assert!(get(DXGI_FORMAT_UNKNOWN).is_none());
    assert!(get(DXGI_FORMAT_R32G32B32_FLOAT).is_none());
    assert!(get(DXGI_FORMAT(-1)).is_none());
}

#[test]
fn support_by_format() {
    let caps = Caps { bc: true, ..Caps::default() };
    let has = |(one, _): (D3D12_FORMAT_SUPPORT1, D3D12_FORMAT_SUPPORT2), flag: D3D12_FORMAT_SUPPORT1| (one & flag).0 != 0;
    let rgba8 = support(&caps, DXGI_FORMAT_R8G8B8A8_UNORM);
    for flag in [
        D3D12_FORMAT_SUPPORT1_TEXTURE2D,
        D3D12_FORMAT_SUPPORT1_RENDER_TARGET,
        D3D12_FORMAT_SUPPORT1_BLENDABLE,
        D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE,
        D3D12_FORMAT_SUPPORT1_DISPLAY,
        D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW,
        D3D12_FORMAT_SUPPORT1_MULTISAMPLE_RENDERTARGET,
    ] {
        assert!(has(rgba8, flag), "{flag:?}");
    }
    assert!((rgba8.1 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE).0 != 0);
    // sRGB: no shader stores.
    assert!(!has(support(&caps, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB), D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW));
    // Indices.
    assert!(has(support(&caps, DXGI_FORMAT_R16_UINT), D3D12_FORMAT_SUPPORT1_IA_INDEX_BUFFER));
    assert!(has(support(&caps, DXGI_FORMAT_R32_UINT), D3D12_FORMAT_SUPPORT1_IA_INDEX_BUFFER));
    assert!(!has(support(&caps, DXGI_FORMAT_R8_UINT), D3D12_FORMAT_SUPPORT1_IA_INDEX_BUFFER));
    // Depth: a depth target and comparison samples, no colour target, no 3D.
    let d32 = support(&caps, DXGI_FORMAT_D32_FLOAT);
    assert!(has(d32, D3D12_FORMAT_SUPPORT1_DEPTH_STENCIL));
    assert!(has(d32, D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE_COMPARISON));
    assert!(!has(d32, D3D12_FORMAT_SUPPORT1_RENDER_TARGET));
    assert!(!has(d32, D3D12_FORMAT_SUPPORT1_TEXTURE3D));
    // BC: samples, no target; nothing where the GPU has no BC.
    let bc7 = support(&caps, DXGI_FORMAT_BC7_UNORM);
    assert!(has(bc7, D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE));
    assert!(!has(bc7, D3D12_FORMAT_SUPPORT1_RENDER_TARGET));
    assert!(!has(bc7, D3D12_FORMAT_SUPPORT1_BUFFER));
    assert_eq!(support(&Caps::default(), DXGI_FORMAT_BC7_UNORM).0, D3D12_FORMAT_SUPPORT1_NONE);
    // Typeless: a texture, nothing read or drawn.
    let typeless = support(&caps, DXGI_FORMAT_R8G8B8A8_TYPELESS);
    assert!(has(typeless, D3D12_FORMAT_SUPPORT1_TEXTURE2D));
    assert!(!has(typeless, D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE));
    // Three 32-bit channels: buffers only.
    let rgb32 = support(&caps, DXGI_FORMAT_R32G32B32_FLOAT);
    assert!(has(rgb32, D3D12_FORMAT_SUPPORT1_IA_VERTEX_BUFFER));
    assert!(!has(rgb32, D3D12_FORMAT_SUPPORT1_TEXTURE2D));
    assert_eq!(support(&caps, DXGI_FORMAT_NV12).0, D3D12_FORMAT_SUPPORT1_NONE);
}

/// The numbers are Metal's own.
#[cfg(target_os = "macos")]
#[test]
fn metal_numbers() {
    use objc2_metal::MTLPixelFormat as P;
    for (ours, metal) in [
        (mtl::A8_UNORM, P::A8Unorm),
        (mtl::R8_UNORM, P::R8Unorm),
        (mtl::R16_FLOAT, P::R16Float),
        (mtl::RG8_UNORM, P::RG8Unorm),
        (mtl::B5G6R5_UNORM, P::B5G6R5Unorm),
        (mtl::BGR5A1_UNORM, P::BGR5A1Unorm),
        (mtl::R32_FLOAT, P::R32Float),
        (mtl::RG16_FLOAT, P::RG16Float),
        (mtl::RGBA8_UNORM, P::RGBA8Unorm),
        (mtl::RGBA8_UNORM_SRGB, P::RGBA8Unorm_sRGB),
        (mtl::BGRA8_UNORM, P::BGRA8Unorm),
        (mtl::BGRA8_UNORM_SRGB, P::BGRA8Unorm_sRGB),
        (mtl::RGB10A2_UNORM, P::RGB10A2Unorm),
        (mtl::RG11B10_FLOAT, P::RG11B10Float),
        (mtl::RGB9E5_FLOAT, P::RGB9E5Float),
        (mtl::RG32_FLOAT, P::RG32Float),
        (mtl::RGBA16_FLOAT, P::RGBA16Float),
        (mtl::RGBA32_FLOAT, P::RGBA32Float),
        (mtl::BC1_RGBA, P::BC1_RGBA),
        (mtl::BC7_RGBA_UNORM_SRGB, P::BC7_RGBAUnorm_sRGB),
        (mtl::DEPTH16_UNORM, P::Depth16Unorm),
        (mtl::DEPTH32_FLOAT, P::Depth32Float),
        (mtl::DEPTH32_FLOAT_STENCIL8, P::Depth32Float_Stencil8),
        (mtl::X32_STENCIL8, P::X32_Stencil8),
    ] {
        assert_eq!(ours, metal.0 as u64, "{metal:?}");
    }
}

#[test]
fn sizes() {
    let size = |n| size(DXGI_FORMAT(n)).map(|s| (s.bytes, s.width, s.height));
    assert_eq!(size(2), Some((16, 1, 1)), "R32G32B32A32_FLOAT");
    assert_eq!(size(6), Some((12, 1, 1)), "R32G32B32_FLOAT");
    assert_eq!(size(10), Some((8, 1, 1)), "R16G16B16A16_FLOAT");
    assert_eq!(size(20), Some((8, 1, 1)), "D32_FLOAT_S8X24_UINT");
    assert_eq!(size(28), Some((4, 1, 1)), "R8G8B8A8_UNORM");
    assert_eq!(size(45), Some((4, 1, 1)), "D24_UNORM_S8_UINT");
    assert_eq!(size(49), Some((2, 1, 1)), "R8G8_UNORM");
    assert_eq!(size(55), Some((2, 1, 1)), "D16_UNORM");
    assert_eq!(size(61), Some((1, 1, 1)), "R8_UNORM");
    assert_eq!(size(66), None, "R1_UNORM");
    assert_eq!(size(68), Some((4, 2, 1)), "R8G8_B8G8_UNORM");
    assert_eq!(size(71), Some((8, 4, 4)), "BC1_UNORM");
    assert_eq!(size(77), Some((16, 4, 4)), "BC3_UNORM");
    assert_eq!(size(80), Some((8, 4, 4)), "BC4_UNORM");
    assert_eq!(size(83), Some((16, 4, 4)), "BC5_UNORM");
    assert_eq!(size(87), Some((4, 1, 1)), "B8G8R8A8_UNORM");
    assert_eq!(size(95), Some((16, 4, 4)), "BC6H_UF16");
    assert_eq!(size(98), Some((16, 4, 4)), "BC7_UNORM");
    assert_eq!(size(0), None);
    assert_eq!(size(100), None);
    // Every format Metal holds has a size.
    for n in 1..100 {
        if get(DXGI_FORMAT(n)).is_some() {
            assert!(super::size(DXGI_FORMAT(n)).is_some(), "{n}");
        }
    }
}

#[test]
fn depth_planes_and_families() {
    let plane = |n, p| plane(DXGI_FORMAT(n), p).map(|(f, s)| (f.0, s.bytes));
    assert_eq!(plane(45, 0), Some((39, 4)), "D24S8 depth: R32_TYPELESS");
    assert_eq!(plane(45, 1), Some((60, 1)), "D24S8 stencil: R8_TYPELESS");
    assert_eq!(plane(20, 0), Some((39, 4)));
    assert_eq!(plane(20, 1), Some((60, 1)));
    assert_eq!(plane(40, 0), Some((40, 4)), "D32_FLOAT: one plane");
    assert_eq!(plane(40, 1), None);
    assert_eq!(plane(28, 0), Some((28, 4)));
    assert_eq!(depth(DXGI_FORMAT(39)), Some(mtl::DEPTH32_FLOAT), "R32_TYPELESS as a depth buffer");
    assert_eq!(depth(DXGI_FORMAT(44)), Some(mtl::DEPTH32_FLOAT_STENCIL8));
    assert_eq!(depth(DXGI_FORMAT(53)), Some(mtl::DEPTH16_UNORM));
    assert_eq!(depth(DXGI_FORMAT(28)), None);
    assert!(is_depth(mtl::DEPTH32_FLOAT) && !is_depth(mtl::R32_FLOAT) && !is_depth(mtl::X32_STENCIL8));
}
