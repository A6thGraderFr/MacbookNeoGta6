//! The entries of a shader-visible descriptor heap as the shaders read
//! them.
//!
//! M4 turns the translator's DXIL into Metal with Apple's Metal Shader
//! Converter. Its shaders find a descriptor table by GPU address and read
//! each descriptor there as three 64-bit words (`IRDescriptorTableEntry` in
//! `metal_irconverter_runtime.h`): a GPU address, a resource ID (a
//! texture's or a sampler's `gpuResourceID`), and words of metadata. So a
//! shader-visible heap keeps one such entry per descriptor, in a Metal
//! buffer, beside the views the CPU side keeps.
//!
//! The metadata here follows the converter's runtime header as written
//! down from memory: a buffer's size in the low 32 bits (for bounds
//! checks); for a typed buffer, its offset in elements into the texture
//! view at bit 32 and a flag at bit 63; a texture's minimum LOD clamp, a
//! sampler's LOD bias, as a float's bits. M4 checks each against the header
//! that ships with the converter, before any shader reads them.

/// One descriptor as the converted shaders read it.
pub type Entry = [u64; 3];

/// The bytes of an [`Entry`].
pub const ENTRY: usize = size_of::<Entry>();

/// No descriptor (a null view).
pub const NONE: Entry = [0; 3];

/// A buffer: a constant buffer, a raw or structured buffer.
pub fn buffer(address: u64, size: u64) -> Entry {
    [address, 0, size.min(u64::from(u32::MAX))]
}

/// A typed buffer: read through a texture view of the buffer (`texture`,
/// its resource ID), which starts `elements` before the view's first one.
pub fn typed_buffer(address: u64, size: u64, texture: u64, elements: u64) -> Entry {
    [address, texture, size.min(u64::from(u32::MAX)) | (elements & 0xff) << 32 | 1 << 63]
}

/// A texture (a view of one).
pub fn texture(id: u64, min_lod: f32) -> Entry {
    [0, id, u64::from(min_lod.to_bits())]
}

/// A sampler.
pub fn sampler(id: u64, lod_bias: f32) -> Entry {
    [0, id, u64::from(lod_bias.to_bits())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries() {
        assert_eq!(ENTRY, 24);
        assert_eq!(buffer(0x1000, 256), [0x1000, 0, 256]);
        assert_eq!(buffer(0x1000, 1 << 40), [0x1000, 0, 0xffff_ffff], "a size past 4 GiB is clamped");
        assert_eq!(typed_buffer(0x2000, 64, 7, 3), [0x2000, 7, 64 | 3 << 32 | 1 << 63]);
        assert_eq!(texture(9, 1.0), [0, 9, 0x3f80_0000]);
        assert_eq!(sampler(5, -0.5), [0, 5, 0xbf00_0000]);
    }
}
