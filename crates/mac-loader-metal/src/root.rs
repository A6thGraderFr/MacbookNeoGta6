//! Root signatures: what a pipeline's shaders read, and from where (tables
//! of descriptors, root constants, root descriptors, static samplers).
//!
//! The GPU layer describes one, has `D3D12SerializeRootSignature` (or the
//! versioned form) turn it into a blob, and makes the root signature from
//! the blob (`CreateRootSignature`). Here the blob is D3D12's own binary
//! form, a DXBC container holding an `RTS0` part, laid out as Microsoft's
//! serializer lays it out, so a blob from anywhere (a shader compiled with
//! its root signature, say) reads the same way. The container's hash is
//! left zero: only this backend reads these blobs.
//!
//! [`Signature`] is the description owned; M4 turns it into the layout the
//! converted shaders expect.

use std::ffi::c_void;

use windows::Win32::Foundation::{E_INVALIDARG, E_POINTER, S_OK};
use windows::Win32::Graphics::Direct3D::{ID3DBlob, ID3DBlob_Impl};
use windows::Win32::Graphics::Direct3D12::*;
use windows_core::{HRESULT, Interface};

/// `D3D_ROOT_SIGNATURE_VERSION_1_0`, `_1_1` and `_1_2`.
pub const V1_0: u32 = 1;
pub const V1_1: u32 = 2;
pub const V1_2: u32 = 3;

/// A root signature, owned.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Signature {
    /// Its version, [`V1_0`] to [`V1_2`].
    pub version: u32,
    /// `D3D12_ROOT_SIGNATURE_FLAGS`.
    pub flags: u32,
    pub parameters: Vec<Parameter>,
    pub samplers: Vec<Sampler>,
}

/// A root parameter and the stages that see it (`D3D12_SHADER_VISIBILITY`).
#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    pub visibility: u32,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A descriptor table: ranges of a descriptor heap.
    Table(Vec<Range>),
    /// 32-bit values in the root itself.
    Constants { register: u32, space: u32, count: u32 },
    /// A root descriptor, a GPU address: `kind` is the parameter type, CBV
    /// (2), SRV (3) or UAV (4).
    Descriptor { kind: u32, register: u32, space: u32, flags: u32 },
}

/// A range of a table (`D3D12_DESCRIPTOR_RANGE1`): `kind` is SRV (0), UAV
/// (1), CBV (2) or sampler (3); `count` u32::MAX for unbounded; `offset`
/// u32::MAX to follow the previous range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub kind: u32,
    pub count: u32,
    pub register: u32,
    pub space: u32,
    pub flags: u32,
    pub offset: u32,
}

/// A static sampler (`D3D12_STATIC_SAMPLER_DESC1`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sampler {
    pub filter: u32,
    pub address: [u32; 3],
    pub mip_lod_bias: f32,
    pub max_anisotropy: u32,
    pub comparison: u32,
    pub border: u32,
    pub min_lod: f32,
    pub max_lod: f32,
    pub register: u32,
    pub space: u32,
    pub visibility: u32,
    pub flags: u32,
}

const TABLE: u32 = D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE.0 as u32;
const CONSTANTS: u32 = D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS.0 as u32;
const SAMPLER_RANGE: u32 = D3D12_DESCRIPTOR_RANGE_TYPE_SAMPLER.0 as u32;

/// Reads `count` items at `items`; an empty slice for none.
///
/// # Safety
/// `items` is null with `count` 0, or points at `count` items.
unsafe fn items<'a, T>(items: *const T, count: u32) -> Result<&'a [T], String> {
    match (items.is_null(), count) {
        (_, 0) => Ok(&[]),
        (true, _) => Err("a null array with a count".to_owned()),
        // SAFETY: the caller's.
        (false, n) => Ok(unsafe { std::slice::from_raw_parts(items, n as usize) }),
    }
}

fn sampler(s: &D3D12_STATIC_SAMPLER_DESC, flags: u32) -> Sampler {
    Sampler {
        filter: s.Filter.0 as u32,
        address: [s.AddressU.0 as u32, s.AddressV.0 as u32, s.AddressW.0 as u32],
        mip_lod_bias: s.MipLODBias,
        max_anisotropy: s.MaxAnisotropy,
        comparison: s.ComparisonFunc.0 as u32,
        border: s.BorderColor.0 as u32,
        min_lod: s.MinLOD,
        max_lod: s.MaxLOD,
        register: s.ShaderRegister,
        space: s.RegisterSpace,
        visibility: s.ShaderVisibility.0 as u32,
        flags,
    }
}

fn sampler1(s: &D3D12_STATIC_SAMPLER_DESC1) -> Sampler {
    let plain = D3D12_STATIC_SAMPLER_DESC {
        Filter: s.Filter,
        AddressU: s.AddressU,
        AddressV: s.AddressV,
        AddressW: s.AddressW,
        MipLODBias: s.MipLODBias,
        MaxAnisotropy: s.MaxAnisotropy,
        ComparisonFunc: s.ComparisonFunc,
        BorderColor: s.BorderColor,
        MinLOD: s.MinLOD,
        MaxLOD: s.MaxLOD,
        ShaderRegister: s.ShaderRegister,
        RegisterSpace: s.RegisterSpace,
        ShaderVisibility: s.ShaderVisibility,
    };
    sampler(&plain, s.Flags.0 as u32)
}

impl Signature {
    /// From a version 1.0 description.
    ///
    /// # Safety
    /// The description's arrays are as long as their counts say.
    pub unsafe fn from_1_0(d: &D3D12_ROOT_SIGNATURE_DESC) -> Result<Signature, String> {
        let mut parameters = Vec::new();
        // SAFETY: the caller's.
        for p in unsafe { items(d.pParameters, d.NumParameters) }? {
            let kind = p.ParameterType.0 as u32;
            // SAFETY: each arm reads the member the parameter type names.
            let kind = unsafe {
                match kind {
                    TABLE => {
                        let t = p.Anonymous.DescriptorTable;
                        let ranges = items(t.pDescriptorRanges, t.NumDescriptorRanges)?;
                        Kind::Table(
                            ranges
                                .iter()
                                .map(|r| Range {
                                    kind: r.RangeType.0 as u32,
                                    count: r.NumDescriptors,
                                    register: r.BaseShaderRegister,
                                    space: r.RegisterSpace,
                                    flags: 0,
                                    offset: r.OffsetInDescriptorsFromTableStart,
                                })
                                .collect(),
                        )
                    }
                    CONSTANTS => {
                        let c = p.Anonymous.Constants;
                        Kind::Constants { register: c.ShaderRegister, space: c.RegisterSpace, count: c.Num32BitValues }
                    }
                    2..=4 => {
                        let r = p.Anonymous.Descriptor;
                        Kind::Descriptor { kind, register: r.ShaderRegister, space: r.RegisterSpace, flags: 0 }
                    }
                    _ => return Err(format!("parameter type {kind}")),
                }
            };
            parameters.push(Parameter { visibility: p.ShaderVisibility.0 as u32, kind });
        }
        // SAFETY: the caller's.
        let samplers =
            unsafe { items(d.pStaticSamplers, d.NumStaticSamplers) }?.iter().map(|s| sampler(s, 0)).collect();
        Signature { version: V1_0, flags: d.Flags.0 as u32, parameters, samplers }.checked()
    }

    /// From a version 1.1 or 1.2 description (their parameters are the
    /// same; 1.2's static samplers have flags).
    ///
    /// # Safety
    /// As [`Signature::from_1_0`].
    unsafe fn from_parameters1(
        version: u32,
        flags: u32,
        parameters: *const D3D12_ROOT_PARAMETER1,
        count: u32,
        samplers: Vec<Sampler>,
    ) -> Result<Signature, String> {
        let mut out = Vec::new();
        // SAFETY: the caller's.
        for p in unsafe { items(parameters, count) }? {
            let kind = p.ParameterType.0 as u32;
            // SAFETY: each arm reads the member the parameter type names.
            let kind = unsafe {
                match kind {
                    TABLE => {
                        let t = p.Anonymous.DescriptorTable;
                        let ranges = items(t.pDescriptorRanges, t.NumDescriptorRanges)?;
                        Kind::Table(
                            ranges
                                .iter()
                                .map(|r| Range {
                                    kind: r.RangeType.0 as u32,
                                    count: r.NumDescriptors,
                                    register: r.BaseShaderRegister,
                                    space: r.RegisterSpace,
                                    flags: r.Flags.0 as u32,
                                    offset: r.OffsetInDescriptorsFromTableStart,
                                })
                                .collect(),
                        )
                    }
                    CONSTANTS => {
                        let c = p.Anonymous.Constants;
                        Kind::Constants { register: c.ShaderRegister, space: c.RegisterSpace, count: c.Num32BitValues }
                    }
                    2..=4 => {
                        let r = p.Anonymous.Descriptor;
                        Kind::Descriptor {
                            kind,
                            register: r.ShaderRegister,
                            space: r.RegisterSpace,
                            flags: r.Flags.0 as u32,
                        }
                    }
                    _ => return Err(format!("parameter type {kind}")),
                }
            };
            out.push(Parameter { visibility: p.ShaderVisibility.0 as u32, kind });
        }
        Signature { version, flags, parameters: out, samplers }.checked()
    }

    /// From a versioned description (1.0, 1.1 or 1.2).
    ///
    /// # Safety
    /// As [`Signature::from_1_0`], for the member `Version` names.
    pub unsafe fn from_versioned(d: &D3D12_VERSIONED_ROOT_SIGNATURE_DESC) -> Result<Signature, String> {
        let version = d.Version.0 as u32;
        // SAFETY: each arm reads the member `Version` names; the arrays are the caller's.
        unsafe {
            match version {
                V1_0 => Signature::from_1_0(&d.Anonymous.Desc_1_0),
                V1_1 => {
                    let d = d.Anonymous.Desc_1_1;
                    let samplers =
                        items(d.pStaticSamplers, d.NumStaticSamplers)?.iter().map(|s| sampler(s, 0)).collect();
                    Signature::from_parameters1(V1_1, d.Flags.0 as u32, d.pParameters, d.NumParameters, samplers)
                }
                V1_2 => {
                    let d = d.Anonymous.Desc_1_2;
                    let samplers = items(d.pStaticSamplers, d.NumStaticSamplers)?.iter().map(sampler1).collect();
                    Signature::from_parameters1(V1_2, d.Flags.0 as u32, d.pParameters, d.NumParameters, samplers)
                }
                _ => Err(format!("root signature version {version}")),
            }
        }
    }

    /// D3D12's own checks that matter here: a table holds samplers or other
    /// descriptors, not both, and has a range.
    fn checked(self) -> Result<Signature, String> {
        for (i, p) in self.parameters.iter().enumerate() {
            if let Kind::Table(ranges) = &p.kind {
                if ranges.is_empty() {
                    return Err(format!("parameter {i}: a table with no range"));
                }
                let samplers = ranges.iter().filter(|r| r.kind == SAMPLER_RANGE).count();
                if samplers != 0 && samplers != ranges.len() {
                    return Err(format!("parameter {i}: a table mixes samplers with other descriptors"));
                }
                if let Some(r) = ranges.iter().find(|r| r.kind > SAMPLER_RANGE) {
                    return Err(format!("parameter {i}: range type {}", r.kind));
                }
            }
        }
        Ok(self)
    }

    /// The blob: a DXBC container with this signature as its `RTS0` part.
    pub fn serialize(&self) -> Vec<u8> {
        container(b"RTS0", &self.rts0())
    }

    /// The `RTS0` part: a header, the parameters, each parameter's payload
    /// in turn (a table's ranges right after its header), then the static
    /// samplers; offsets count from the part's start.
    fn rts0(&self) -> Vec<u8> {
        let v1 = self.version >= V1_1;
        let mut out = Writer::default();
        let header = out.reserve(6);
        let parameters = out.reserve(3 * self.parameters.len());
        out.set(header, &[self.version, self.parameters.len() as u32, 24, self.samplers.len() as u32, 0, self.flags]);
        for (i, p) in self.parameters.iter().enumerate() {
            let payload = out.len();
            let kind = match &p.kind {
                Kind::Table(ranges) => {
                    let table = out.reserve(2);
                    let at = out.len();
                    for r in ranges {
                        if v1 {
                            out.put(&[r.kind, r.count, r.register, r.space, r.flags, r.offset]);
                        } else {
                            out.put(&[r.kind, r.count, r.register, r.space, r.offset]);
                        }
                    }
                    out.set(table, &[ranges.len() as u32, at]);
                    TABLE
                }
                Kind::Constants { register, space, count } => {
                    out.put(&[*register, *space, *count]);
                    CONSTANTS
                }
                Kind::Descriptor { kind, register, space, flags } => {
                    if v1 {
                        out.put(&[*register, *space, *flags]);
                    } else {
                        out.put(&[*register, *space]);
                    }
                    *kind
                }
            };
            out.set(parameters + 3 * i, &[kind, p.visibility, payload]);
        }
        out.set(header + 4, &[out.len()]);
        for s in &self.samplers {
            out.put(&[s.filter, s.address[0], s.address[1], s.address[2], s.mip_lod_bias.to_bits(), s.max_anisotropy]);
            out.put(&[
                s.comparison,
                s.border,
                s.min_lod.to_bits(),
                s.max_lod.to_bits(),
                s.register,
                s.space,
                s.visibility,
            ]);
            if self.version >= V1_2 {
                out.put(&[s.flags]);
            }
        }
        out.bytes()
    }

    /// Reads a blob: a DXBC container with an `RTS0` part (a root
    /// signature's own blob, or a shader's that carries one).
    pub fn parse(blob: &[u8]) -> Result<Signature, String> {
        let part = part(blob, b"RTS0").ok_or("no RTS0 part in a DXBC container")?;
        Signature::parse_rts0(part)
    }

    fn parse_rts0(part: &[u8]) -> Result<Signature, String> {
        let r = Reader(part);
        let [version, count, at, sampler_count, samplers_at, flags] = r.words::<6>(0)?;
        if !(V1_0..=V1_2).contains(&version) {
            return Err(format!("root signature version {version}"));
        }
        let v1 = version >= V1_1;
        let mut parameters = Vec::with_capacity(count.min(64) as usize);
        for i in 0..count {
            let [kind, visibility, payload] = r.words::<3>(at as usize + 12 * i as usize)?;
            let payload = payload as usize;
            let kind = match kind {
                TABLE => {
                    let [n, ranges] = r.words::<2>(payload)?;
                    let size = if v1 { 24 } else { 20 };
                    let ranges = (0..n as usize)
                        .map(|j| {
                            let at = ranges as usize + size * j;
                            Ok(if v1 {
                                let [kind, count, register, space, flags, offset] = r.words::<6>(at)?;
                                Range { kind, count, register, space, flags, offset }
                            } else {
                                let [kind, count, register, space, offset] = r.words::<5>(at)?;
                                Range { kind, count, register, space, flags: 0, offset }
                            })
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    Kind::Table(ranges)
                }
                CONSTANTS => {
                    let [register, space, count] = r.words::<3>(payload)?;
                    Kind::Constants { register, space, count }
                }
                2..=4 => {
                    if v1 {
                        let [register, space, flags] = r.words::<3>(payload)?;
                        Kind::Descriptor { kind, register, space, flags }
                    } else {
                        let [register, space] = r.words::<2>(payload)?;
                        Kind::Descriptor { kind, register, space, flags: 0 }
                    }
                }
                _ => return Err(format!("parameter type {kind}")),
            };
            parameters.push(Parameter { visibility, kind });
        }
        let size = if version >= V1_2 { 56 } else { 52 };
        let mut samplers = Vec::with_capacity(sampler_count.min(64) as usize);
        for i in 0..sampler_count as usize {
            let at = samplers_at as usize + size * i;
            let [
                filter,
                u,
                v,
                w,
                bias,
                max_anisotropy,
                comparison,
                border,
                min_lod,
                max_lod,
                register,
                space,
                visibility,
            ] = r.words::<13>(at)?;
            let flags = if version >= V1_2 { r.words::<1>(at + 52)?[0] } else { 0 };
            samplers.push(Sampler {
                filter,
                address: [u, v, w],
                mip_lod_bias: f32::from_bits(bias),
                max_anisotropy,
                comparison,
                border,
                min_lod: f32::from_bits(min_lod),
                max_lod: f32::from_bits(max_lod),
                register,
                space,
                visibility,
                flags,
            });
        }
        Signature { version, flags, parameters, samplers }.checked()
    }
}

/// Little-endian words, written in order or into places reserved before.
#[derive(Default)]
struct Writer(Vec<u32>);

impl Writer {
    /// The byte offset the next word goes to.
    fn len(&self) -> u32 {
        4 * self.0.len() as u32
    }
    /// Room for `words`; the index of the first.
    fn reserve(&mut self, words: usize) -> usize {
        self.0.resize(self.0.len() + words, 0);
        self.0.len() - words
    }
    fn set(&mut self, at: usize, words: &[u32]) {
        self.0[at..at + words.len()].copy_from_slice(words);
    }
    fn put(&mut self, words: &[u32]) {
        self.0.extend_from_slice(words);
    }
    fn bytes(self) -> Vec<u8> {
        self.0.into_iter().flat_map(u32::to_le_bytes).collect()
    }
}

/// Little-endian words read at byte offsets, bounds checked.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn words<const N: usize>(&self, at: usize) -> Result<[u32; N], String> {
        let bytes = at.checked_add(4 * N).and_then(|end| self.0.get(at..end)).ok_or("an offset past the part's end")?;
        let mut out = [0; N];
        for (word, chunk) in out.iter_mut().zip(bytes.chunks_exact(4)) {
            *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        Ok(out)
    }
}

/// A DXBC container of one part: the header (`DXBC`, a 16-byte hash left
/// zero, version 1.0, the size, the part count), the part offsets, then
/// each part (its four-character code, its size, its bytes).
pub fn container(code: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let total = 32 + 4 + 8 + data.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"DXBC");
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&36u32.to_le_bytes());
    out.extend_from_slice(code);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out
}

/// The part `code` of a DXBC container.
pub fn part<'a>(blob: &'a [u8], code: &[u8; 4]) -> Option<&'a [u8]> {
    if blob.get(..4)? != b"DXBC" {
        return None;
    }
    let r = Reader(blob);
    let [count] = r.words::<1>(28).ok()?;
    (0..count.min(256) as usize).find_map(|i| {
        let [at] = r.words::<1>(32 + 4 * i).ok()?;
        let at = at as usize;
        let [size] = r.words::<1>(at + 4).ok()?;
        if blob.get(at..at + 4)? != code {
            return None;
        }
        blob.get(at + 8..at.checked_add(8 + size as usize)?)
    })
}

/// A blob (`ID3DBlob`): serialized root signatures, and error messages.
#[windows_core::implement(ID3DBlob)]
pub struct Blob(Vec<u8>);

impl ID3DBlob_Impl for Blob_Impl {
    fn GetBufferPointer(&self) -> *mut c_void {
        self.0.as_ptr().cast_mut().cast()
    }
    fn GetBufferSize(&self) -> usize {
        self.0.len()
    }
}

impl Blob {
    pub fn create(bytes: Vec<u8>) -> ID3DBlob {
        Blob(bytes).into()
    }
}

/// Hands out a serialized signature, or the reason it could not be as an
/// error blob (a C string, as D3D12's).
///
/// # Safety
/// `blob` is writable; `error` null or writable.
unsafe fn hand_out(made: Result<Signature, String>, blob: *mut *mut c_void, error: *mut *mut c_void) -> HRESULT {
    if blob.is_null() {
        return E_POINTER;
    }
    match made {
        Ok(signature) => {
            // SAFETY: the caller's.
            unsafe {
                *blob = Blob::create(signature.serialize()).into_raw();
                if !error.is_null() {
                    *error = std::ptr::null_mut();
                }
            }
            S_OK
        }
        Err(why) => {
            tracing::warn!("mac-loader-metal: a root signature not serialized: {why}");
            // SAFETY: the caller's.
            unsafe {
                *blob = std::ptr::null_mut();
                if !error.is_null() {
                    let mut text = format!("root signature: {why}").into_bytes();
                    text.push(0);
                    *error = Blob::create(text).into_raw();
                }
            }
            E_INVALIDARG
        }
    }
}

/// `D3D12SerializeRootSignature(desc, version, blob, error)`: version 1.0
/// only, as D3D12's.
///
/// # Safety
/// As the function: `desc` a description whose arrays are as long as their
/// counts, `blob` writable, `error` null or writable.
pub unsafe fn serialize(desc: *const c_void, version: i32, blob: *mut *mut c_void, error: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's.
    let Some(desc) = (unsafe { desc.cast::<D3D12_ROOT_SIGNATURE_DESC>().as_ref() }) else {
        return E_INVALIDARG.0;
    };
    let made = if version == V1_0 as i32 {
        // SAFETY: the caller's.
        unsafe { Signature::from_1_0(desc) }
    } else {
        Err(format!("D3D12SerializeRootSignature takes version 1.0, not {version}"))
    };
    // SAFETY: the caller's.
    unsafe { hand_out(made, blob, error) }.0
}

/// `D3D12SerializeVersionedRootSignature(desc, blob, error)`.
///
/// # Safety
/// As [`serialize`].
pub unsafe fn serialize_versioned(desc: *const c_void, blob: *mut *mut c_void, error: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's.
    let Some(desc) = (unsafe { desc.cast::<D3D12_VERSIONED_ROOT_SIGNATURE_DESC>().as_ref() }) else {
        return E_INVALIDARG.0;
    };
    // SAFETY: the caller's.
    unsafe { hand_out(Signature::from_versioned(desc), blob, error) }.0
}

#[cfg(test)]
mod tests;
