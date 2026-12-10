use std::ffi::c_void;

use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows_core::Interface;

use super::*;

fn ranges() -> [D3D12_DESCRIPTOR_RANGE1; 2] {
    [
        D3D12_DESCRIPTOR_RANGE1 {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: u32::MAX,
            BaseShaderRegister: 0,
            RegisterSpace: 1,
            Flags: D3D12_DESCRIPTOR_RANGE_FLAG_DESCRIPTORS_VOLATILE,
            OffsetInDescriptorsFromTableStart: 0,
        },
        D3D12_DESCRIPTOR_RANGE1 {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
            NumDescriptors: 8,
            BaseShaderRegister: 2,
            RegisterSpace: 0,
            Flags: D3D12_DESCRIPTOR_RANGE_FLAG_NONE,
            OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
        },
    ]
}

fn static_sampler() -> D3D12_STATIC_SAMPLER_DESC {
    D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_MIRROR,
        MipLODBias: -0.5,
        MaxAnisotropy: 16,
        ComparisonFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL,
        BorderColor: D3D12_STATIC_BORDER_COLOR_OPAQUE_WHITE,
        MinLOD: 0.0,
        MaxLOD: 1000.0,
        ShaderRegister: 3,
        RegisterSpace: 0,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
    }
}

/// The kind of root signature the GPU layer's pipelines make (1.1: a table,
/// constants, a root CBV and a static sampler).
fn the_gpu_layers(ranges: &[D3D12_DESCRIPTOR_RANGE1], samplers: &[D3D12_STATIC_SAMPLER_DESC]) -> Signature {
    let parameters = [
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 {
                    NumDescriptorRanges: ranges.len() as u32,
                    pDescriptorRanges: ranges.as_ptr(),
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 16 },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_VERTEX,
        },
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                    ShaderRegister: 1,
                    RegisterSpace: 0,
                    Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_STATIC,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumParameters: parameters.len() as u32,
                pParameters: parameters.as_ptr(),
                NumStaticSamplers: samplers.len() as u32,
                pStaticSamplers: samplers.as_ptr(),
                Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT
                    | D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED,
            },
        },
    };
    // SAFETY: the arrays live for the call.
    unsafe { Signature::from_versioned(&desc) }.expect("a good description")
}

#[test]
fn a_description_owned() {
    let (ranges, samplers) = (ranges(), [static_sampler()]);
    let s = the_gpu_layers(&ranges, &samplers);
    assert_eq!(s.version, V1_1);
    assert_eq!(s.flags, 0x1 | 0x400);
    assert_eq!(s.parameters.len(), 3);
    let Kind::Table(table) = &s.parameters[0].kind else { panic!("a table") };
    assert_eq!(table[0], Range { kind: 0, count: u32::MAX, register: 0, space: 1, flags: 1, offset: 0 });
    assert_eq!(table[1].offset, u32::MAX, "appended");
    assert_eq!(
        s.parameters[1],
        Parameter { visibility: 1, kind: Kind::Constants { register: 0, space: 0, count: 16 } }
    );
    assert_eq!(s.parameters[2].kind, Kind::Descriptor { kind: 2, register: 1, space: 0, flags: 8 });
    assert_eq!(s.samplers[0].address, [3, 1, 2]);
    assert_eq!((s.samplers[0].mip_lod_bias, s.samplers[0].register, s.samplers[0].visibility), (-0.5, 3, 5));
}

#[test]
fn the_blob_round_trip_each_version() {
    let (ranges, samplers) = (ranges(), [static_sampler()]);
    let mut s = the_gpu_layers(&ranges, &samplers);
    for version in [V1_0, V1_1, V1_2] {
        s.version = version;
        if version == V1_0 {
            // 1.0 has no flags on ranges and root descriptors.
            for p in &mut s.parameters {
                match &mut p.kind {
                    Kind::Table(ranges) => ranges.iter_mut().for_each(|r| r.flags = 0),
                    Kind::Descriptor { flags, .. } => *flags = 0,
                    Kind::Constants { .. } => {}
                }
            }
        }
        s.samplers[0].flags = if version == V1_2 { 1 } else { 0 };
        let blob = s.serialize();
        assert_eq!(Signature::parse(&blob).as_ref(), Ok(&s), "version {version}");
    }
}

#[test]
fn the_blobs_layout() {
    let (ranges, samplers) = (ranges(), [static_sampler()]);
    let blob = the_gpu_layers(&ranges, &samplers).serialize();
    let word = |at: usize| u32::from_le_bytes(blob[at..at + 4].try_into().unwrap());
    assert_eq!(&blob[..4], b"DXBC");
    assert_eq!(word(24) as usize, blob.len(), "the container's size");
    assert_eq!((word(28), word(32)), (1, 36), "one part, after the header");
    assert_eq!(&blob[36..40], b"RTS0");
    let part = &blob[44..];
    assert_eq!(word(40) as usize, part.len());
    let word = |at: usize| u32::from_le_bytes(part[at..at + 4].try_into().unwrap());
    // The header: version, 3 parameters at 24, 1 sampler, flags.
    assert_eq!([word(0), word(4), word(8), word(12), word(20)], [2, 3, 24, 1, 0x401]);
    // Parameters of 12 bytes: the table's payload follows them (at 60), its ranges after its header (at 68).
    assert_eq!([word(24), word(28), word(32)], [0, 0, 60]);
    assert_eq!([word(60), word(64)], [2, 68]);
    // Two 1.1 ranges of 24 bytes, then the constants (3 words) and the CBV (3 words).
    assert_eq!([word(36), word(44)], [1, 68 + 48]);
    assert_eq!([word(48), word(56)], [2, 68 + 48 + 12]);
    // The samplers after every payload: 52 bytes each.
    assert_eq!(word(16) as usize, 68 + 48 + 12 + 12);
    assert_eq!(part.len(), word(16) as usize + 52);
}

#[test]
fn bad_blobs_and_descriptions() {
    assert!(Signature::parse(b"").is_err());
    assert!(Signature::parse(b"DXBC").is_err());
    let mut blob = Signature { version: V1_1, ..Default::default() }.serialize();
    assert_eq!(Signature::parse(&blob), Ok(Signature { version: V1_1, ..Default::default() }));
    blob[44] = 9; // the version
    assert!(Signature::parse(&blob).is_err());
    // A part that claims more parameters than it holds.
    let mut blob = Signature { version: V1_0, ..Default::default() }.serialize();
    blob[48] = 200;
    assert!(Signature::parse(&blob).is_err());
    // Samplers and other descriptors in one table.
    let mixed = [
        D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SAMPLER,
            NumDescriptors: 1,
            ..Default::default()
        },
        D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV, NumDescriptors: 1, ..Default::default() },
    ];
    let parameter = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 2, pDescriptorRanges: mixed.as_ptr() },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: &parameter, ..Default::default() };
    // SAFETY: the arrays live for the call.
    assert!(unsafe { Signature::from_1_0(&desc) }.is_err());
    let nulls = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, ..Default::default() };
    // SAFETY: a null array, which is refused.
    assert!(unsafe { Signature::from_1_0(&nulls) }.is_err());
}

fn blob_bytes(raw: *mut c_void) -> Vec<u8> {
    // SAFETY: a blob handed out with one reference, taken over here.
    let blob = unsafe { ID3DBlob::from_raw(raw) };
    // SAFETY: the blob's own bytes.
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()) }.to_vec()
}

#[test]
fn the_serializers_as_the_gpu_layer_calls_them() {
    let ranges = [D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_CBV,
        NumDescriptors: 2,
        ..Default::default()
    }];
    let parameter = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: ranges.as_ptr() },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: &parameter, ..Default::default() };
    let (mut blob, mut error) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: a description and room for both blobs.
    let hr = unsafe { serialize((&raw const desc).cast(), V1_0 as i32, &mut blob, &mut error) };
    assert_eq!(hr, 0);
    assert!(error.is_null());
    let signature = Signature::parse(&blob_bytes(blob)).unwrap();
    assert_eq!(
        signature.parameters[0].kind,
        Kind::Table(vec![Range { kind: 2, count: 2, register: 0, space: 0, flags: 0, offset: 0 }])
    );
    // Version 1.1 through the old function is refused, with a message.
    // SAFETY: as above.
    let hr = unsafe { serialize((&raw const desc).cast(), V1_1 as i32, &mut blob, &mut error) };
    assert_eq!(hr, E_INVALIDARG.0);
    assert!(blob.is_null());
    let message = blob_bytes(error);
    assert!(message.ends_with(&[0]) && String::from_utf8_lossy(&message).contains("1.0"));
    // The versioned form.
    let versioned = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: D3D_ROOT_SIGNATURE_VERSION_1_0,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 { Desc_1_0: desc },
    };
    // SAFETY: as above; no error blob asked for.
    let hr = unsafe { serialize_versioned((&raw const versioned).cast(), &mut blob, std::ptr::null_mut()) };
    assert_eq!(hr, 0);
    assert_eq!(Signature::parse(&blob_bytes(blob)), Ok(signature));
    // A null description.
    // SAFETY: refused before anything is read.
    assert_eq!(unsafe { serialize_versioned(std::ptr::null(), &mut blob, std::ptr::null_mut()) }, E_INVALIDARG.0);
}
