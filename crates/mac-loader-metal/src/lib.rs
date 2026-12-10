//! D3D12 and DXGI over Metal, under Mac-Loader's GPU layer: the Metal
//! backend (HANDOFF.md, "The Metal backend: the plan").
//!
//! `mac-loader-gpu` drives D3D12. Instead of a second GPU layer for Metal,
//! this crate answers the calls the GPU layer already makes:
//! `D3D12CreateDevice` and `CreateDXGIFactory2` (through the shim's front
//! door, `mac_loader_win32::graphics`) and the interfaces they hand out,
//! written in Rust as COM objects over Metal ([`d3d12`], macOS only). The
//! vtables are the `windows` crate's, so a call such as
//! `device.CreateCommandQueue(...)` in the GPU layer lands in a Rust method
//! here, with no change to the GPU layer.
//!
//! Milestone 2, the device and the screen, is in:
//! - the DXGI factory and its one adapter (the GPU's name, its LUID, its
//!   unified memory as the budget);
//! - the device, with `CheckFeatureSupport` answered for Apple's GPUs
//!   ([`caps`]) and the formats they hold ([`format`]);
//! - command queues over `MTLCommandQueue`, fences over `MTLSharedEvent`;
//! - command allocators and lists that record, and play their commands
//!   into a Metal command buffer when the queue runs them (so far: clears,
//!   and barriers, which Metal's own hazard tracking makes free);
//! - descriptor heaps, render target views;
//! - a swap chain over the game window's `CAMetalLayer`: its back buffers
//!   are textures of the format asked for, shown by a small pass into the
//!   layer's drawable at `Present`.
//!
//! What it does not do yet answers as the API does when it cannot
//! (`E_NOTIMPL`, a null result) and is logged once by name: every method
//! of every interface comes from `gen/stubs.py`, so only the ones a
//! milestone needs are written by hand. Next: M3, memory (committed and
//! placed resources over `MTLBuffer`, `MTLTexture` and `MTLHeap`).

pub mod caps;
pub mod format;
pub mod ir;
pub mod layout;
pub mod root;

#[cfg(target_os = "macos")]
pub mod d3d12;

// The Windows symbols the `windows` crate's COM support names (the process heap, COM's marshaler)
// are the shim's: linked in wherever it builds, the tests on Linux included.
#[cfg(all(unix, target_arch = "x86_64"))]
use mac_loader_win32 as _;

/// Makes the Metal backend answer `D3D12CreateDevice`,
/// `CreateDXGIFactory1/2` and the root signature serializers for the whole
/// process. True if it is installed
/// (now or before); false off macOS, where there is no Metal.
pub fn install() -> bool {
    #[cfg(target_os = "macos")]
    {
        mac_loader_win32::graphics::install(mac_loader_win32::graphics::Backend {
            name: "Metal",
            create_device: d3d12::create_device,
            create_factory: d3d12::create_factory,
            serialize_root_signature: root::serialize,
            serialize_versioned_root_signature: root::serialize_versioned,
        });
        mac_loader_win32::graphics::backend() == Some("Metal")
    }
    #[cfg(not(target_os = "macos"))]
    false
}
