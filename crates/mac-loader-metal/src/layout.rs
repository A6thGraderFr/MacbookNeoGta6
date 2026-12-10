//! How D3D12 lays out resources in memory, worked out without a GPU:
//! subresources, copyable footprints (`GetCopyableFootprints`), a buffer's
//! size and alignment in a heap, and which kind of Metal memory a heap's
//! properties ask for.
//!
//! The rules are D3D12's own, so the GPU layer's arithmetic holds: rows of a
//! copy are 256 bytes apart at least (`D3D12_TEXTURE_DATA_PITCH_ALIGNMENT`),
//! each subresource of a copy starts on 512 bytes
//! (`D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT`), and resources sit on 64 KiB in
//! a heap (4 MiB when multisampled).

use windows::Win32::Graphics::Direct3D12::{
    D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE, D3D12_CPU_PAGE_PROPERTY_WRITE_BACK, D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE,
    D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_CUSTOM, D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_GPU_UPLOAD,
    D3D12_HEAP_TYPE_READBACK, D3D12_HEAP_TYPE_UPLOAD, D3D12_PLACED_SUBRESOURCE_FOOTPRINT, D3D12_RESOURCE_DESC,
    D3D12_RESOURCE_DESC1, D3D12_RESOURCE_DIMENSION_BUFFER, D3D12_RESOURCE_DIMENSION_TEXTURE1D,
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_DIMENSION_TEXTURE3D, D3D12_SUBRESOURCE_FOOTPRINT,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;

use crate::format;

/// The distance between rows of a copy, at least (`D3D12_TEXTURE_DATA_PITCH_ALIGNMENT`).
pub const PITCH: u64 = 256;
/// Where each subresource of a copy starts (`D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT`).
pub const PLACEMENT: u64 = 512;
/// A resource's place in a heap (`D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT`).
pub const RESOURCE: u64 = 64 << 10;
/// A multisampled resource's (`D3D12_DEFAULT_MSAA_RESOURCE_PLACEMENT_ALIGNMENT`).
pub const MSAA_RESOURCE: u64 = 4 << 20;

/// `value` rounded up to a multiple of `to` (a power of two).
pub const fn align(value: u64, to: u64) -> u64 {
    (value + to - 1) & !(to - 1)
}

/// The newer description of a resource, from the older one.
pub fn desc1(d: &D3D12_RESOURCE_DESC) -> D3D12_RESOURCE_DESC1 {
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

/// The older description, from the newer one.
pub fn desc(d: &D3D12_RESOURCE_DESC1) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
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
    }
}

pub fn is_buffer(d: &D3D12_RESOURCE_DESC1) -> bool {
    d.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER
}

/// Mip levels: `MipLevels`, or for 0 the whole chain down to 1 by 1 by 1.
pub fn mip_levels(d: &D3D12_RESOURCE_DESC1) -> u32 {
    if d.MipLevels != 0 {
        return u32::from(d.MipLevels);
    }
    let depth = if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { u64::from(d.DepthOrArraySize) } else { 1 };
    let largest = d.Width.max(u64::from(d.Height)).max(depth).max(1);
    64 - largest.leading_zeros()
}

/// Array slices: `DepthOrArraySize`, but one for a 3D texture.
pub fn array_size(d: &D3D12_RESOURCE_DESC1) -> u32 {
    if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 1 } else { u32::from(d.DepthOrArraySize.max(1)) }
}

/// Planes: two for depth and stencil.
pub fn planes(d: &D3D12_RESOURCE_DESC1) -> u32 {
    format::get(d.Format).map_or(1, |f| u32::from(f.planes()))
}

/// Subresources: one for a buffer, else mips times slices times planes.
pub fn subresources(d: &D3D12_RESOURCE_DESC1) -> u32 {
    if is_buffer(d) { 1 } else { mip_levels(d) * array_size(d) * planes(d) }
}

/// A subresource index taken apart (D3D12's `D3D12CalcSubresource` turned round).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subresource {
    pub mip: u32,
    pub slice: u32,
    pub plane: u32,
}

pub fn subresource(d: &D3D12_RESOURCE_DESC1, index: u32) -> Subresource {
    let (mips, slices) = (mip_levels(d).max(1), array_size(d));
    Subresource { mip: index % mips, slice: (index / mips) % slices, plane: index / (mips * slices) }
}

/// The width, height and depth of mip level `mip`.
pub fn extent(d: &D3D12_RESOURCE_DESC1, mip: u32) -> (u32, u32, u32) {
    let at = |n: u64| (n >> mip).max(1) as u32;
    let depth = if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { u64::from(d.DepthOrArraySize) } else { 1 };
    (at(d.Width), at(u64::from(d.Height)), at(depth))
}

/// One subresource's place in a buffer for a copy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footprint {
    pub layout: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    /// Rows of texels (of blocks, for a block-compressed format).
    pub rows: u32,
    /// The bytes of one row with no padding.
    pub row_size: u64,
}

impl Footprint {
    /// Its bytes, from its first to the end of its last row (no padding
    /// after the last).
    pub fn bytes(&self) -> u64 {
        let f = &self.layout.Footprint;
        u64::from(f.RowPitch) * (u64::from(self.rows) * u64::from(f.Depth) - 1) + self.row_size
    }
}

/// `GetCopyableFootprints`: where subresources `first .. first + count` of
/// a resource of `d` go in a buffer, from `base` on, and the bytes they
/// take (from `base`). None where the range or the description is wrong
/// (D3D12 then answers `u64::MAX` bytes).
pub fn footprints(d: &D3D12_RESOURCE_DESC1, first: u32, count: u32, base: u64) -> Option<(Vec<Footprint>, u64)> {
    if first.checked_add(count)? > subresources(d) {
        return None;
    }
    if is_buffer(d) {
        if d.Width == 0 || d.Width > u64::from(u32::MAX) {
            return None;
        }
        let footprint = Footprint {
            layout: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: base,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: DXGI_FORMAT_UNKNOWN,
                    Width: d.Width as u32,
                    Height: 1,
                    Depth: 1,
                    RowPitch: align(d.Width, PITCH) as u32,
                },
            },
            rows: 1,
            row_size: d.Width,
        };
        return Some((if count == 0 { Vec::new() } else { vec![footprint] }, d.Width * u64::from(count)));
    }
    if ![D3D12_RESOURCE_DIMENSION_TEXTURE1D, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_DIMENSION_TEXTURE3D]
        .contains(&d.Dimension)
        || d.Width == 0
    {
        return None;
    }
    let mut out = Vec::with_capacity(count as usize);
    let (mut offset, mut total) = (0u64, 0u64);
    for index in first..first + count {
        let at = subresource(d, index);
        let (format, size) = format::plane(d.Format, at.plane)?;
        let (width, height, depth) = extent(d, at.mip);
        let width = align(u64::from(width), u64::from(size.width)) as u32;
        let height = align(u64::from(height), u64::from(size.height)) as u32;
        let row_size = u64::from(width / size.width) * u64::from(size.bytes);
        let rows = height / size.height;
        let footprint = Footprint {
            layout: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: base + offset,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: format,
                    Width: width,
                    Height: height,
                    Depth: depth,
                    RowPitch: u32::try_from(align(row_size, PITCH)).ok()?,
                },
            },
            rows,
            row_size,
        };
        total = offset + footprint.bytes();
        offset = align(total, PLACEMENT);
        out.push(footprint);
    }
    Some((out, total))
}

/// `GetCopyableFootprints` as the device answers it: each output may be
/// null; on a wrong range the layouts, rows and sizes are all ones and the
/// total is `u64::MAX`, as on Windows.
///
/// # Safety
/// Each pointer is null or has room for `count` items (`total` for one).
#[allow(clippy::too_many_arguments)]
pub unsafe fn write_footprints(
    d: &D3D12_RESOURCE_DESC1,
    first: u32,
    count: u32,
    base: u64,
    layouts: *mut D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    rows: *mut u32,
    row_sizes: *mut u64,
    total: *mut u64,
) {
    let found = footprints(d, first, count, base);
    for i in 0..count as usize {
        let f = found.as_ref().map(|(all, _)| all[i]);
        // SAFETY: the caller's: room for `count` of each that is not null.
        unsafe {
            if !layouts.is_null() {
                *layouts.add(i) = f.map_or(
                    D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: u64::MAX,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: DXGI_FORMAT_UNKNOWN,
                            Width: u32::MAX,
                            Height: u32::MAX,
                            Depth: u32::MAX,
                            RowPitch: u32::MAX,
                        },
                    },
                    |f| f.layout,
                );
            }
            if !rows.is_null() {
                *rows.add(i) = f.map_or(u32::MAX, |f| f.rows);
            }
            if !row_sizes.is_null() {
                *row_sizes.add(i) = f.map_or(u64::MAX, |f| f.row_size);
            }
        }
    }
    if !total.is_null() {
        // SAFETY: the caller's.
        unsafe { *total = found.map_or(u64::MAX, |(_, total)| total) };
    }
}

/// A buffer's size and alignment in a heap: 64 KiB pieces.
pub fn buffer_allocation(d: &D3D12_RESOURCE_DESC1) -> (u64, u64) {
    (align(d.Width.max(1), RESOURCE), RESOURCE)
}

/// The alignment D3D12 places a resource of `d` at by default.
pub fn default_alignment(d: &D3D12_RESOURCE_DESC1) -> u64 {
    if d.SampleDesc.Count > 1 { MSAA_RESOURCE } else { RESOURCE }
}

/// The kind of Metal memory behind a heap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    /// The GPU's alone (`MTLStorageModePrivate`): D3D12's default heap.
    Private,
    /// Both, cached for the CPU (`MTLStorageModeShared`): readback.
    Shared,
    /// Both, written by the CPU through write-combining
    /// (`MTLCPUCacheModeWriteCombined`): upload.
    SharedWriteCombined,
}

/// What a heap's properties ask for; None for a type or page property
/// D3D12 itself refuses.
pub fn storage(heap: &D3D12_HEAP_PROPERTIES) -> Option<Storage> {
    match heap.Type {
        D3D12_HEAP_TYPE_DEFAULT => Some(Storage::Private),
        D3D12_HEAP_TYPE_UPLOAD | D3D12_HEAP_TYPE_GPU_UPLOAD => Some(Storage::SharedWriteCombined),
        D3D12_HEAP_TYPE_READBACK => Some(Storage::Shared),
        D3D12_HEAP_TYPE_CUSTOM => match heap.CPUPageProperty {
            D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE => Some(Storage::Private),
            D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE => Some(Storage::SharedWriteCombined),
            D3D12_CPU_PAGE_PROPERTY_WRITE_BACK => Some(Storage::Shared),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests;
