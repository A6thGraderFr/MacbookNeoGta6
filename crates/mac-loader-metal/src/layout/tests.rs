use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::*;

fn texture(
    dimension: D3D12_RESOURCE_DIMENSION,
    format: DXGI_FORMAT,
    size: (u64, u32, u16),
    mips: u16,
) -> D3D12_RESOURCE_DESC1 {
    D3D12_RESOURCE_DESC1 {
        Dimension: dimension,
        Width: size.0,
        Height: size.1,
        DepthOrArraySize: size.2,
        MipLevels: mips,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    }
}

#[test]
fn subresources_counted_and_taken_apart() {
    let d = texture(D3D12_RESOURCE_DIMENSION_TEXTURE2D, DXGI_FORMAT_R8G8B8A8_UNORM, (256, 128, 6), 0);
    assert_eq!(mip_levels(&d), 9, "256 down to 1");
    assert_eq!(subresources(&d), 54);
    assert_eq!(subresource(&d, 10), Subresource { mip: 1, slice: 1, plane: 0 });
    let depth = texture(D3D12_RESOURCE_DIMENSION_TEXTURE2D, DXGI_FORMAT_D24_UNORM_S8_UINT, (64, 64, 1), 1);
    assert_eq!(subresources(&depth), 2, "depth and stencil planes");
    assert_eq!(subresource(&depth, 1), Subresource { mip: 0, slice: 0, plane: 1 });
    let volume = texture(D3D12_RESOURCE_DIMENSION_TEXTURE3D, DXGI_FORMAT_R16_FLOAT, (32, 32, 64), 0);
    assert_eq!(mip_levels(&volume), 7, "the depth counts in 3D");
    assert_eq!(array_size(&volume), 1);
    assert_eq!(extent(&volume, 2), (8, 8, 16));
    assert_eq!(extent(&volume, 6), (1, 1, 1));
}

#[test]
fn footprints_of_a_texture_with_mips() {
    let d = texture(D3D12_RESOURCE_DIMENSION_TEXTURE2D, DXGI_FORMAT_R8G8B8A8_UNORM, (100, 50, 1), 3);
    let (all, total) = footprints(&d, 0, 3, 0).unwrap();
    let f0 = all[0].layout;
    assert_eq!((f0.Offset, f0.Footprint.Width, f0.Footprint.Height, f0.Footprint.RowPitch), (0, 100, 50, 512));
    assert_eq!((all[0].rows, all[0].row_size), (50, 400));
    assert_eq!(all[0].bytes(), 512 * 49 + 400);
    // Mip 1 starts on 512 bytes after mip 0's last row.
    assert_eq!(all[1].layout.Offset, align(512 * 49 + 400, 512));
    assert_eq!(
        (all[1].layout.Footprint.Width, all[1].layout.Footprint.Height, all[1].layout.Footprint.RowPitch),
        (50, 25, 256)
    );
    assert_eq!(all[2].layout.Footprint.Width, 25);
    assert_eq!(total, all[2].layout.Offset + all[2].bytes());
    // From a base offset, and from the middle.
    let (late, _) = footprints(&d, 1, 2, 4096).unwrap();
    assert_eq!(late[0].layout.Offset, 4096);
    assert_eq!(late[0].layout.Footprint, all[1].layout.Footprint);
}

#[test]
fn footprints_of_block_compressed_formats() {
    let d = texture(D3D12_RESOURCE_DIMENSION_TEXTURE2D, DXGI_FORMAT_BC1_UNORM, (30, 10, 1), 0);
    let (all, _) = footprints(&d, 0, mip_levels(&d), 0).unwrap();
    // 30 by 10 is 8 by 3 blocks of 8 bytes; the footprint is in whole blocks.
    assert_eq!((all[0].layout.Footprint.Width, all[0].layout.Footprint.Height), (32, 12));
    assert_eq!((all[0].rows, all[0].row_size, all[0].layout.Footprint.RowPitch), (3, 64, 256));
    // The last mip, 1 by 1, is still one block.
    let last = all.last().unwrap();
    assert_eq!((last.layout.Footprint.Width, last.layout.Footprint.Height, last.rows, last.row_size), (4, 4, 1, 8));
}

#[test]
fn footprints_of_depth_and_stencil_and_volumes() {
    let d = texture(D3D12_RESOURCE_DIMENSION_TEXTURE2D, DXGI_FORMAT_D24_UNORM_S8_UINT, (64, 64, 1), 1);
    let (all, _) = footprints(&d, 0, 2, 0).unwrap();
    assert_eq!((all[0].layout.Footprint.Format, all[0].row_size), (DXGI_FORMAT_R32_TYPELESS, 256));
    assert_eq!((all[1].layout.Footprint.Format, all[1].row_size), (DXGI_FORMAT_R8_TYPELESS, 64));
    assert_eq!(all[1].layout.Offset, 256 * 64, "the stencil plane after the depth plane");
    let volume = texture(D3D12_RESOURCE_DIMENSION_TEXTURE3D, DXGI_FORMAT_R32_FLOAT, (16, 16, 8), 1);
    let (all, total) = footprints(&volume, 0, 1, 0).unwrap();
    assert_eq!(all[0].layout.Footprint.Depth, 8);
    assert_eq!(total, 256 * (16 * 8 - 1) + 64);
}

#[test]
fn footprints_of_buffers() {
    let d = D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: 1000,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        ..Default::default()
    };
    let (all, total) = footprints(&d, 0, 1, 0).unwrap();
    assert_eq!(total, 1000);
    assert_eq!((all[0].layout.Footprint.Width, all[0].layout.Footprint.RowPitch, all[0].rows), (1000, 1024, 1));
    assert_eq!(buffer_allocation(&d), (65536, 65536));
}

#[test]
fn wrong_ranges_answer_all_ones() {
    let d = texture(D3D12_RESOURCE_DIMENSION_TEXTURE2D, DXGI_FORMAT_R8G8B8A8_UNORM, (16, 16, 1), 1);
    assert!(footprints(&d, 0, 2, 0).is_none());
    let (mut layout, mut rows, mut size, mut total) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0u32, 0u64, 0u64);
    // SAFETY: room for one of each.
    unsafe { write_footprints(&d, 1, 1, 0, &mut layout, &mut rows, &mut size, &mut total) };
    assert_eq!((layout.Offset, rows, size, total), (u64::MAX, u32::MAX, u64::MAX, u64::MAX));
    // SAFETY: as above; only the total asked.
    unsafe {
        write_footprints(&d, 0, 1, 0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), &mut total)
    };
    assert_eq!(total, 15 * 256 + 64);
}

#[test]
fn heaps_memory() {
    let heap = |kind, page| D3D12_HEAP_PROPERTIES { Type: kind, CPUPageProperty: page, ..Default::default() };
    assert_eq!(storage(&heap(D3D12_HEAP_TYPE_DEFAULT, D3D12_CPU_PAGE_PROPERTY_UNKNOWN)), Some(Storage::Private));
    assert_eq!(
        storage(&heap(D3D12_HEAP_TYPE_UPLOAD, D3D12_CPU_PAGE_PROPERTY_UNKNOWN)),
        Some(Storage::SharedWriteCombined)
    );
    assert_eq!(storage(&heap(D3D12_HEAP_TYPE_READBACK, D3D12_CPU_PAGE_PROPERTY_UNKNOWN)), Some(Storage::Shared));
    assert_eq!(storage(&heap(D3D12_HEAP_TYPE_CUSTOM, D3D12_CPU_PAGE_PROPERTY_WRITE_BACK)), Some(Storage::Shared));
    assert_eq!(storage(&heap(D3D12_HEAP_TYPE_CUSTOM, D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE)), Some(Storage::Private));
    assert_eq!(storage(&heap(D3D12_HEAP_TYPE_CUSTOM, D3D12_CPU_PAGE_PROPERTY_UNKNOWN)), None);
    assert_eq!(storage(&heap(D3D12_HEAP_TYPE(9), D3D12_CPU_PAGE_PROPERTY_UNKNOWN)), None);
}
