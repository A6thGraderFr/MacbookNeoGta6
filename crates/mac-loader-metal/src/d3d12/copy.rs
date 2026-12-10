//! Copies (`CopyBufferRegion`, `CopyTextureRegion`, `CopyResource`) as Metal
//! blits.
//!
//! A list records each copy as a [`Blit`] that names the Metal buffers and
//! textures and where in them; the queue encodes consecutive blits into one
//! blit encoder ([`encode`]). Between a buffer and a texture, the buffer is
//! laid out as D3D12's footprint says (`GetCopyableFootprints`): rows of
//! texels, or of 4x4 blocks for the block-compressed formats, `RowPitch`
//! apart, Metal's `bytesPerRow`.
//!
//! A depth and stencil texture is copied a plane at a time, as D3D12 does:
//! plane 0 the depth (4-byte floats), plane 1 the stencil (bytes), Metal's
//! `DepthFromDepthStencil` and `StencilFromDepthStencil`. A 24-bit depth
//! buffer is held in 32-bit floats here, so its depth plane's bytes would
//! need converting; that is not written yet, and logged.

use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLBlitOption, MTLBuffer, MTLOrigin, MTLPixelFormat, MTLSize, MTLTexture, MTLTextureType,
};
use windows::Win32::Graphics::Direct3D12::*;

use super::Resource;
use super::metal::Shared;
use crate::{format, layout};

pub type Buffer = Shared<ProtocolObject<dyn MTLBuffer>>;
pub type Texture = Shared<ProtocolObject<dyn MTLTexture>>;

/// A point or a size in texels: x, y, z (width, height, depth).
pub type Xyz = [u64; 3];

/// Which plane of a depth and stencil texture a copy takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plane {
    /// The texture has one (colour, or depth only).
    All,
    Depth,
    Stencil,
}

/// A place in a texture.
#[derive(Clone, Debug)]
pub struct Place {
    pub texture: Texture,
    pub slice: u64,
    pub level: u64,
    pub origin: Xyz,
    pub plane: Plane,
}

/// A place in a buffer laid out as a footprint.
#[derive(Clone, Debug)]
pub struct Rows {
    pub buffer: Buffer,
    pub offset: u64,
    pub row_pitch: u64,
    pub image_pitch: u64,
}

/// A copy as Metal blits it.
#[derive(Clone, Debug)]
pub enum Blit {
    Buffer {
        source: Buffer,
        source_offset: u64,
        destination: Buffer,
        destination_offset: u64,
        size: u64,
    },
    /// All of a texture to one of the same size (`CopyResource`).
    Textures {
        source: Texture,
        destination: Texture,
    },
    ToTexture {
        source: Rows,
        size: Xyz,
        destination: Place,
    },
    ToBuffer {
        source: Place,
        size: Xyz,
        destination: Rows,
    },
    Region {
        source: Place,
        size: Xyz,
        destination: Place,
    },
}

/// `CopyBufferRegion`.
pub fn buffer_region(
    destination: &ID3D12Resource,
    destination_offset: u64,
    source: &ID3D12Resource,
    source_offset: u64,
    size: u64,
) -> Option<Blit> {
    let destination = Resource::of(destination)?.buffer()?.clone();
    let source = Resource::of(source)?.buffer()?.clone();
    let inside =
        |buffer: &Buffer, offset: u64| offset.checked_add(size).is_some_and(|end| end <= buffer.length() as u64);
    if size == 0 || !inside(&source, source_offset) || !inside(&destination, destination_offset) {
        tracing::error!(
            source_offset,
            destination_offset,
            size,
            "mac-loader-metal: CopyBufferRegion past a buffer's end"
        );
        return None;
    }
    Some(Blit::Buffer { source, source_offset, destination, destination_offset, size })
}

/// `CopyResource`: all of a buffer or a texture.
pub fn resource(destination: &ID3D12Resource, source: &ID3D12Resource) -> Option<Blit> {
    let (destination, source) = (Resource::of(destination)?, Resource::of(source)?);
    if let (Some(d), Some(s)) = (destination.buffer(), source.buffer()) {
        let size = d.length().min(s.length()) as u64;
        return Some(Blit::Buffer {
            source: s.clone(),
            source_offset: 0,
            destination: d.clone(),
            destination_offset: 0,
            size,
        });
    }
    let destination = destination.texture()?.clone();
    let source = in_format(source.texture()?, destination.pixelFormat())?;
    Some(Blit::Textures { source, destination })
}

/// `texture`, or a view of it in `pixel` (copies are between textures of
/// one format; D3D12 copies between the formats of a family).
fn in_format(texture: &Texture, pixel: MTLPixelFormat) -> Option<Texture> {
    if texture.pixelFormat() == pixel {
        return Some(texture.clone());
    }
    let view = texture.newTextureViewWithPixelFormat(pixel).map(Shared);
    if view.is_none() {
        tracing::error!(
            from = texture.pixelFormat().0,
            to = pixel.0,
            "mac-loader-metal: a copy between formats Metal will not view as each other"
        );
    }
    view
}

/// The subresource a location names: its place (at `origin`), and its
/// mip level's extent.
fn place(location: &D3D12_TEXTURE_COPY_LOCATION, origin: Xyz) -> Option<(Place, Xyz)> {
    let resource = Resource::of(location.pResource.as_ref()?)?;
    let texture = resource.texture()?.clone();
    let d = resource.described();
    // SAFETY: the location's type says it holds a subresource index.
    let index = unsafe { location.Anonymous.SubresourceIndex };
    if index >= layout::subresources(d) {
        return None;
    }
    let sub = layout::subresource(d, index);
    let plane = match (texture.pixelFormat().0 as u64, sub.plane) {
        (format::mtl::DEPTH32_FLOAT_STENCIL8, 0) => Plane::Depth,
        (format::mtl::DEPTH32_FLOAT_STENCIL8, _) => Plane::Stencil,
        _ => Plane::All,
    };
    // R24G8_TYPELESS, D24_UNORM_S8_UINT, R24_UNORM_X8_TYPELESS, X24_TYPELESS_G8_UINT.
    if plane == Plane::Depth && (44..=47).contains(&d.Format.0) {
        super::stub::missing("ID3D12GraphicsCommandList::CopyTextureRegion (the depth of a 24-bit depth buffer)");
        return None;
    }
    let (w, h, depth) = layout::extent(d, sub.mip);
    let slice = if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 0 } else { u64::from(sub.slice) };
    let place = Place { texture, slice, level: u64::from(sub.mip), origin, plane };
    Some((place, [u64::from(w), u64::from(h), u64::from(depth)]))
}

/// The buffer a footprint location names, the footprint, and its rows'
/// texels per block.
fn footprint(
    location: &D3D12_TEXTURE_COPY_LOCATION,
) -> Option<(Buffer, D3D12_PLACED_SUBRESOURCE_FOOTPRINT, format::Size)> {
    let buffer = Resource::of(location.pResource.as_ref()?)?.buffer()?.clone();
    // SAFETY: the location's type says it holds a footprint.
    let f = unsafe { location.Anonymous.PlacedFootprint };
    let block = format::size(f.Footprint.Format)?;
    Some((buffer, f, block))
}

/// Where texel `at` of a footprint is in its buffer.
fn rows(buffer: Buffer, f: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT, block: format::Size, at: Xyz) -> Rows {
    let row_pitch = u64::from(f.Footprint.RowPitch);
    let image_pitch = row_pitch * u64::from(f.Footprint.Height.div_ceil(block.height));
    let offset = f.Offset
        + at[2] * image_pitch
        + at[1] / u64::from(block.height) * row_pitch
        + at[0] / u64::from(block.width) * u64::from(block.bytes);
    Rows { buffer, offset, row_pitch, image_pitch }
}

/// Whether `size` texels from `rows` lie inside its buffer (Metal does not
/// check: a copy past the end would reach other memory).
fn fits(rows: &Rows, block: format::Size, size: Xyz) -> bool {
    let lines = size[1].div_ceil(u64::from(block.height));
    let line = size[0].div_ceil(u64::from(block.width)) * u64::from(block.bytes);
    let end = rows.offset + (size[2] - 1) * rows.image_pitch + (lines - 1) * rows.row_pitch + line;
    let fits = line <= rows.row_pitch && end <= rows.buffer.length() as u64;
    if !fits {
        tracing::error!(offset = rows.offset, end, "mac-loader-metal: CopyTextureRegion past its buffer's end");
    }
    fits
}

/// A box's corner and size; all of `whole` for none. None for an empty box.
fn area(area: Option<&D3D12_BOX>, whole: Xyz) -> Option<(Xyz, Xyz)> {
    let Some(b) = area else {
        return Some(([0; 3], whole));
    };
    let from = [b.left, b.top, b.front].map(u64::from);
    let to = [b.right, b.bottom, b.back].map(u64::from);
    let size = [0, 1, 2].map(|i| to[i].saturating_sub(from[i]));
    size.iter().all(|&n| n > 0).then_some((from, size))
}

/// `size` cut to what lies inside `extent` from `origin` (a block-aligned
/// footprint is wider than a small mip level of a block-compressed
/// texture). None when nothing is left.
fn inside(size: Xyz, origin: Xyz, extent: Xyz) -> Option<Xyz> {
    let size = [0, 1, 2].map(|i| size[i].min(extent[i].saturating_sub(origin[i])));
    size.iter().all(|&n| n > 0).then_some(size)
}

/// `CopyTextureRegion`: from `source` (its `area`, or all of it) to
/// `destination` at `at`.
pub fn texture_region(
    destination: &D3D12_TEXTURE_COPY_LOCATION,
    at: Xyz,
    source: &D3D12_TEXTURE_COPY_LOCATION,
    area_: Option<&D3D12_BOX>,
) -> Option<Blit> {
    match (destination.Type, source.Type) {
        (D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT) => {
            let (buffer, f, block) = footprint(source)?;
            let (place, extent) = place(destination, at)?;
            let whole = [f.Footprint.Width, f.Footprint.Height, f.Footprint.Depth].map(u64::from);
            let (from, size) = area(area_, whole)?;
            let size = inside(size, at, extent)?;
            let source = rows(buffer, &f, block, from);
            fits(&source, block, size).then_some(Blit::ToTexture { source, size, destination: place })
        }
        (D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX) => {
            let (buffer, f, block) = footprint(destination)?;
            let (mut place, extent) = place(source, [0; 3])?;
            let (from, size) = area(area_, extent)?;
            let size = inside(size, from, extent)?;
            place.origin = from;
            let destination = rows(buffer, &f, block, at);
            fits(&destination, block, size).then_some(Blit::ToBuffer { source: place, size, destination })
        }
        (D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX) => {
            let (mut from_place, from_extent) = place(source, [0; 3])?;
            let (to_place, to_extent) = place(destination, at)?;
            let (from, size) = area(area_, from_extent)?;
            let size = inside(inside(size, from, from_extent)?, at, to_extent)?;
            from_place.origin = from;
            from_place.texture = in_format(&from_place.texture, to_place.texture.pixelFormat())?;
            Some(Blit::Region { source: from_place, size, destination: to_place })
        }
        _ => None,
    }
}

fn origin(at: Xyz) -> MTLOrigin {
    MTLOrigin { x: at[0] as usize, y: at[1] as usize, z: at[2] as usize }
}

fn size(size: Xyz) -> MTLSize {
    MTLSize { width: size[0] as usize, height: size[1] as usize, depth: size[2] as usize }
}

fn options(plane: Plane) -> MTLBlitOption {
    match plane {
        Plane::All => MTLBlitOption::None,
        Plane::Depth => MTLBlitOption::DepthFromDepthStencil,
        Plane::Stencil => MTLBlitOption::StencilFromDepthStencil,
    }
}

/// The bytes between images Metal takes for `texture`: the footprint's for
/// textures of several images (3D, arrays), none for the others.
fn image_pitch(texture: &Texture, rows: &Rows) -> usize {
    let kind = texture.textureType();
    if kind == MTLTextureType::Type1D || kind == MTLTextureType::Type2D || kind == MTLTextureType::Type2DMultisample {
        0
    } else {
        rows.image_pitch as usize
    }
}

/// Encodes `blit`.
pub fn encode(encoder: &ProtocolObject<dyn MTLBlitCommandEncoder>, blit: &Blit) {
    // SAFETY: each blit's places are inside its buffers and textures (checked when it was recorded), and the
    // texture formats match (views where they did not).
    unsafe {
        match blit {
            Blit::Buffer { source, source_offset, destination, destination_offset, size } => encoder
                .copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                    source,
                    *source_offset as usize,
                    destination,
                    *destination_offset as usize,
                    *size as usize,
                ),
            Blit::Textures { source, destination } => encoder.copyFromTexture_toTexture(source, destination),
            Blit::ToTexture { source, size: s, destination: d } => encoder
                .copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin_options(
                    &source.buffer,
                    source.offset as usize,
                    source.row_pitch as usize,
                    image_pitch(&d.texture, source),
                    size(*s),
                    &d.texture,
                    d.slice as usize,
                    d.level as usize,
                    origin(d.origin),
                    options(d.plane),
                ),
            Blit::ToBuffer { source: s, size: n, destination } => encoder
                .copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage_options(
                    &s.texture,
                    s.slice as usize,
                    s.level as usize,
                    origin(s.origin),
                    size(*n),
                    &destination.buffer,
                    destination.offset as usize,
                    destination.row_pitch as usize,
                    image_pitch(&s.texture, destination),
                    options(s.plane),
                ),
            Blit::Region { source: s, size: n, destination: d } => encoder
                .copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                    &s.texture,
                    s.slice as usize,
                    s.level as usize,
                    origin(s.origin),
                    size(*n),
                    &d.texture,
                    d.slice as usize,
                    d.level as usize,
                    origin(d.origin),
                ),
        }
    }
}
