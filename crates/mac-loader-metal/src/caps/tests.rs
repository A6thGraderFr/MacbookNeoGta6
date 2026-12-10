use super::*;

fn a18() -> Caps {
    Caps {
        name: "Apple A18 Pro GPU".to_owned(),
        registry_id: 0x1_0000_0A2B,
        unified_memory: true,
        working_set: 5 << 30,
        apple_family: 9,
        bc: true,
        raytracing: true,
    }
}

/// Asks for `feature` into a `T` as the GPU layer does.
fn ask<T: Copy>(feature: D3D12_FEATURE, mut data: T) -> Result<T> {
    // SAFETY: `data` is a `T` of its own size.
    unsafe { check(&a18(), feature, (&raw mut data).cast(), size_of::<T>() as u32) }.map(|()| data)
}

#[test]
fn the_luid_and_the_name() {
    let caps = a18();
    let luid = caps.luid();
    assert_eq!((luid.LowPart, luid.HighPart), (0x0A2B, 1));
    let desc = caps.description();
    let end = desc.iter().position(|&c| c == 0).unwrap();
    assert_eq!(String::from_utf16(&desc[..end]).unwrap(), "Apple A18 Pro GPU");
    // A name longer than the field keeps its closing zero.
    let long = Caps { name: "x".repeat(300), ..a18() };
    assert_eq!(long.description()[127], 0);
    assert_eq!(long.description()[126], u16::from(b'x'));
}

#[test]
fn what_the_gpu_layer_asks_at_its_start() {
    let o = ask(D3D12_FEATURE_D3D12_OPTIONS, D3D12_FEATURE_DATA_D3D12_OPTIONS::default()).unwrap();
    assert_eq!(o.ResourceBindingTier, D3D12_RESOURCE_BINDING_TIER_3);
    assert_eq!(o.ResourceHeapTier, D3D12_RESOURCE_HEAP_TIER_2);
    assert!(!o.DoublePrecisionFloatShaderOps.as_bool());
    let o = ask(D3D12_FEATURE_D3D12_OPTIONS1, D3D12_FEATURE_DATA_D3D12_OPTIONS1::default()).unwrap();
    assert!(o.WaveOps.as_bool());
    assert_eq!((o.WaveLaneCountMin, o.WaveLaneCountMax), (32, 32));
    let o = ask(D3D12_FEATURE_ARCHITECTURE1, D3D12_FEATURE_DATA_ARCHITECTURE1::default()).unwrap();
    assert!(o.UMA.as_bool() && o.CacheCoherentUMA.as_bool() && o.TileBasedRenderer.as_bool());
    // Enhanced barriers: the GPU layer refuses a device without them unless told to assume.
    let o = ask(D3D12_FEATURE_D3D12_OPTIONS12, D3D12_FEATURE_DATA_D3D12_OPTIONS12::default()).unwrap();
    assert!(o.EnhancedBarriersSupported.as_bool());
    // Not yet: mesh shaders, ray tracing, the depth bounds test.
    let o = ask(D3D12_FEATURE_D3D12_OPTIONS7, D3D12_FEATURE_DATA_D3D12_OPTIONS7::default()).unwrap();
    assert_eq!(o.MeshShaderTier, D3D12_MESH_SHADER_TIER_NOT_SUPPORTED);
    let o = ask(D3D12_FEATURE_D3D12_OPTIONS5, D3D12_FEATURE_DATA_D3D12_OPTIONS5::default()).unwrap();
    assert_eq!(o.RaytracingTier, D3D12_RAYTRACING_TIER_NOT_SUPPORTED);
    let o = ask(D3D12_FEATURE_D3D12_OPTIONS2, D3D12_FEATURE_DATA_D3D12_OPTIONS2 { DepthBoundsTestSupported: BOOL(1), ..Default::default() }).unwrap();
    assert!(!o.DepthBoundsTestSupported.as_bool(), "the answer replaces what was there");
    assert!(ask(D3D12_FEATURE_D3D12_OPTIONS8, D3D12_FEATURE_DATA_D3D12_OPTIONS8::default()).is_ok());
    assert!(ask(D3D12_FEATURE_D3D12_OPTIONS16, D3D12_FEATURE_DATA_D3D12_OPTIONS16::default()).is_ok());
}

#[test]
fn levels_and_models_up_to_what_is_asked() {
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_12_0, D3D_FEATURE_LEVEL_12_1];
    let o = ask(
        D3D12_FEATURE_FEATURE_LEVELS,
        D3D12_FEATURE_DATA_FEATURE_LEVELS { NumFeatureLevels: 3, pFeatureLevelsRequested: levels.as_ptr(), ..Default::default() },
    )
    .unwrap();
    assert_eq!(o.MaxSupportedFeatureLevel, D3D_FEATURE_LEVEL_12_0);
    let only_higher = [D3D_FEATURE_LEVEL_12_2];
    let asked = D3D12_FEATURE_DATA_FEATURE_LEVELS { NumFeatureLevels: 1, pFeatureLevelsRequested: only_higher.as_ptr(), ..Default::default() };
    assert!(ask(D3D12_FEATURE_FEATURE_LEVELS, asked).is_err());

    let model = |m| ask(D3D12_FEATURE_SHADER_MODEL, D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: m }).unwrap().HighestShaderModel;
    assert_eq!(model(D3D_SHADER_MODEL_6_0), D3D_SHADER_MODEL_6_0);
    assert_eq!(model(D3D_SHADER_MODEL_6_6), D3D_SHADER_MODEL_6_6);
    assert_eq!(model(D3D_SHADER_MODEL_6_8), D3D_SHADER_MODEL_6_6);

    let root = |v| ask(D3D12_FEATURE_ROOT_SIGNATURE, D3D12_FEATURE_DATA_ROOT_SIGNATURE { HighestVersion: v }).unwrap().HighestVersion;
    assert_eq!(root(D3D_ROOT_SIGNATURE_VERSION_1_0), D3D_ROOT_SIGNATURE_VERSION_1_0);
    assert_eq!(root(D3D_ROOT_SIGNATURE_VERSION_1_2), D3D_ROOT_SIGNATURE_VERSION_1_1);
}

#[test]
fn formats_through_check_feature_support() {
    use windows::Win32::Graphics::Dxgi::Common::*;
    let support = |f| ask(D3D12_FEATURE_FORMAT_SUPPORT, D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: f, ..Default::default() }).unwrap();
    let rgba8 = support(DXGI_FORMAT_R8G8B8A8_UNORM);
    assert!((rgba8.Support1 & D3D12_FORMAT_SUPPORT1_RENDER_TARGET).0 != 0);
    assert!((rgba8.Support1 & D3D12_FORMAT_SUPPORT1_DISPLAY).0 != 0);
    let d24 = support(DXGI_FORMAT_D24_UNORM_S8_UINT);
    assert!((d24.Support1 & D3D12_FORMAT_SUPPORT1_DEPTH_STENCIL).0 != 0);
    assert!((d24.Support1 & D3D12_FORMAT_SUPPORT1_RENDER_TARGET).0 == 0);

    let info = |f| ask(D3D12_FEATURE_FORMAT_INFO, D3D12_FEATURE_DATA_FORMAT_INFO { Format: f, PlaneCount: 0 });
    assert_eq!(info(DXGI_FORMAT_D24_UNORM_S8_UINT).unwrap().PlaneCount, 2);
    assert_eq!(info(DXGI_FORMAT_D32_FLOAT).unwrap().PlaneCount, 1);
    assert_eq!(info(DXGI_FORMAT_BC7_UNORM).unwrap().PlaneCount, 1);
    assert!(info(DXGI_FORMAT_NV12).is_err());

    let samples = |f, n| {
        ask(D3D12_FEATURE_MULTISAMPLE_QUALITY_LEVELS, D3D12_FEATURE_DATA_MULTISAMPLE_QUALITY_LEVELS { Format: f, SampleCount: n, ..Default::default() })
            .unwrap()
            .NumQualityLevels
    };
    assert_eq!(samples(DXGI_FORMAT_R8G8B8A8_UNORM, 4), 1);
    assert_eq!(samples(DXGI_FORMAT_R8G8B8A8_UNORM, 8), 0);
    assert_eq!(samples(DXGI_FORMAT_BC1_UNORM, 4), 0);
}

#[test]
fn what_is_refused() {
    // A structure of the wrong size.
    let mut small = [0u8; 4];
    // SAFETY: 4 writable bytes, said to be 4.
    let r = unsafe { check(&a18(), D3D12_FEATURE_D3D12_OPTIONS, small.as_mut_ptr().cast(), 4) };
    assert_eq!(r.unwrap_err().code(), E_INVALIDARG);
    // A feature not known here (the GPU layer's D3D12_OPTIONS22, 65).
    let mut options = [0i32; 4];
    // SAFETY: 16 writable bytes.
    let r = unsafe { check(&a18(), D3D12_FEATURE(65), options.as_mut_ptr().cast(), 16) };
    assert_eq!(r.unwrap_err().code(), E_INVALIDARG);
    // No structure at all.
    // SAFETY: a null pointer is refused before it is touched.
    let r = unsafe { check(&a18(), D3D12_FEATURE_D3D12_OPTIONS, std::ptr::null_mut(), 60) };
    assert!(r.is_err());
}

#[test]
fn tearing() {
    let mut allowed = BOOL(0);
    // SAFETY: a BOOL of its size.
    unsafe { check_dxgi(DXGI_FEATURE_PRESENT_ALLOW_TEARING, (&raw mut allowed).cast(), 4) }.unwrap();
    assert!(allowed.as_bool());
}
