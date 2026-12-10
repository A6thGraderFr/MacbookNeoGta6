//! D3D12 and DXGI over Metal: the Metal backend's second milestone (the
//! device and the screen), under way.
//!
//! What is there so far:
//! - the front door it will answer, in the Win32 shim
//!   (`mac_loader_win32::graphics`): `D3D12CreateDevice` and
//!   `CreateDXGIFactory1/2` call the backend the program installs;
//! - `gen/stubs.py`, which writes every method of the D3D12 and DXGI
//!   interfaces the backend's objects implement (the device's chain alone is
//!   fifteen traits) from the vendored `windows` crate, so that only the
//!   methods a milestone needs are written by hand.
//!
//! Next: the objects themselves over `objc2-metal` (factory, adapter,
//! device, queue, fence, command list, descriptor heap, resource, swap chain
//! over the game window's `CAMetalLayer`). See HANDOFF.md, "The Metal
//! backend: the plan".
