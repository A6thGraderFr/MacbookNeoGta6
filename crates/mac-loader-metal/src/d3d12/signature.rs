//! Root signature objects (`CreateRootSignature`): the blob read back into
//! a [`root::Signature`], which M4's pipelines lay their shaders' bindings
//! out from.

#![allow(non_snake_case)]

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct3D12::*;
use windows_core::{AsImpl, Result};

use crate::root;

#[windows_core::implement(ID3D12RootSignature)]
pub struct RootSignature {
    pub(crate) device: ID3D12Device,
    #[allow(dead_code)]
    pub(crate) signature: root::Signature,
}

impl RootSignature {
    /// The root signature `blob` holds: a serialized one, or a shader's
    /// container with one in it.
    pub(crate) fn create(device: ID3D12Device, blob: &[u8]) -> Result<ID3D12RootSignature> {
        let signature = root::Signature::parse(blob).map_err(|e| {
            tracing::error!(error = %e, "mac-loader-metal: CreateRootSignature: not a root signature");
            windows_core::Error::from(E_INVALIDARG)
        })?;
        Ok(RootSignature { device, signature }.into())
    }

    /// Ours behind `signature`.
    #[allow(dead_code)]
    pub(crate) fn of(signature: &ID3D12RootSignature) -> &RootSignature {
        // SAFETY: every root signature in the process is ours.
        unsafe { AsImpl::<RootSignature>::as_impl(signature) }
    }
}
