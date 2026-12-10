//! Command allocators and command lists.
//!
//! A list records [`Command`]s; the queue plays them into a Metal command
//! buffer when the list is run ([`encode`]). Recording first and encoding at
//! `ExecuteCommandLists` is what D3D12 needs: a closed list may be run many
//! times, while a Metal command buffer is committed once.
//!
//! So far a list records clears of render targets and depth buffers, and
//! copies ([`copy`]); consecutive copies share one blit encoder. Barriers,
//! old and enhanced, are accepted and need nothing: Metal tracks the
//! hazards of every resource made here itself (committed ones by default,
//! placed ones through their heap, `MTLHazardTrackingModeTracked`), so a
//! texture written and then read is waited for. Draws and dispatches come
//! with M5.

#![allow(non_snake_case)]

use std::sync::Mutex;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLLoadAction, MTLRenderPassDescriptor,
    MTLStoreAction, MTLTexture, MTLTextureType,
};
use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Graphics::Direct3D12::*;
use windows_core::{Ref, Result};

use super::copy::{self, Blit};
use super::descriptors::{self, DepthStencil, RenderTarget, View};

/// What a list records.
#[derive(Clone, Debug)]
pub enum Command {
    /// `ClearRenderTargetView` of a whole view.
    Clear { target: RenderTarget, color: [f32; 4] },
    /// `ClearDepthStencilView` of a whole view: the depth, the stencil or both.
    ClearDepth { target: DepthStencil, depth: Option<f32>, stencil: Option<u8> },
    /// A copy.
    Copy(Blit),
}

#[windows_core::implement(ID3D12CommandAllocator)]
pub struct Allocator {
    pub(crate) device: ID3D12Device,
    #[allow(dead_code)]
    kind: D3D12_COMMAND_LIST_TYPE,
}

impl Allocator {
    pub(crate) fn create(device: ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE) -> ID3D12CommandAllocator {
        Allocator { device, kind }.into()
    }

    /// The lists keep their own commands, so there is nothing to free.
    pub(crate) fn Reset(&self) -> Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Recording {
    open: bool,
    commands: Vec<Command>,
}

#[windows_core::implement(ID3D12GraphicsCommandList7)]
pub struct CommandList {
    pub(crate) device: ID3D12Device,
    kind: D3D12_COMMAND_LIST_TYPE,
    recording: Mutex<Recording>,
}

impl CommandList {
    pub(crate) fn create(
        device: ID3D12Device,
        kind: D3D12_COMMAND_LIST_TYPE,
        open: bool,
    ) -> ID3D12GraphicsCommandList7 {
        CommandList { device, kind, recording: Mutex::new(Recording { open, commands: Vec::new() }) }.into()
    }

    fn recording(&self) -> std::sync::MutexGuard<'_, Recording> {
        self.recording.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the list holds, for the queue to play.
    pub(crate) fn commands(&self) -> Vec<Command> {
        self.recording().commands.clone()
    }

    fn record(&self, command: Command) {
        let mut recording = self.recording();
        if recording.open {
            recording.commands.push(command);
        } else {
            tracing::warn!("mac-loader-metal: a command recorded into a closed list is dropped");
        }
    }

    pub(crate) fn GetType(&self) -> D3D12_COMMAND_LIST_TYPE {
        self.kind
    }

    pub(crate) fn Close(&self) -> Result<()> {
        let mut recording = self.recording();
        if !recording.open {
            return Err(E_FAIL.into());
        }
        recording.open = false;
        Ok(())
    }

    /// Opens the list again, empty.
    pub(crate) fn Reset(
        &self,
        _allocator: Ref<ID3D12CommandAllocator>,
        _state: Ref<ID3D12PipelineState>,
    ) -> Result<()> {
        let mut recording = self.recording();
        recording.commands.clear();
        recording.open = true;
        Ok(())
    }

    /// Nothing to do: Metal tracks hazards (see the module).
    pub(crate) fn ResourceBarrier(&self, _count: u32, _barriers: *const D3D12_RESOURCE_BARRIER) {}

    /// Nothing to do: Metal tracks hazards, and a texture has no layout to change.
    pub(crate) fn Barrier(&self, _count: u32, _groups: *const D3D12_BARRIER_GROUP) {}

    pub(crate) fn ClearRenderTargetView(
        &self,
        view: &D3D12_CPU_DESCRIPTOR_HANDLE,
        color: *const f32,
        rect_count: u32,
        _rects: *const RECT,
    ) {
        if rect_count != 0 {
            super::stub::missing("ID3D12GraphicsCommandList::ClearRenderTargetView (with rectangles)");
            return;
        }
        // SAFETY: D3D12's rule: the handle is of a heap that is alive.
        let View::RenderTarget(target) = (unsafe { descriptors::read(*view) }) else {
            return;
        };
        // SAFETY: the caller's: four floats.
        let color = if color.is_null() { [0.0; 4] } else { unsafe { *color.cast::<[f32; 4]>() } };
        self.record(Command::Clear { target, color });
    }

    pub(crate) fn ClearDepthStencilView(
        &self,
        view: &D3D12_CPU_DESCRIPTOR_HANDLE,
        flags: D3D12_CLEAR_FLAGS,
        depth: f32,
        stencil: u8,
        rect_count: u32,
        _rects: *const RECT,
    ) {
        if rect_count != 0 {
            super::stub::missing("ID3D12GraphicsCommandList::ClearDepthStencilView (with rectangles)");
            return;
        }
        // SAFETY: D3D12's rule: the handle is of a heap that is alive.
        let View::DepthStencil(target) = (unsafe { descriptors::read(*view) }) else {
            return;
        };
        let depth = flags.contains(D3D12_CLEAR_FLAG_DEPTH).then_some(depth);
        let stencil = (flags.contains(D3D12_CLEAR_FLAG_STENCIL) && target.stencil()).then_some(stencil);
        if depth.is_some() || stencil.is_some() {
            self.record(Command::ClearDepth { target, depth, stencil });
        }
    }

    pub(crate) fn CopyBufferRegion(
        &self,
        destination: Ref<ID3D12Resource>,
        destination_offset: u64,
        source: Ref<ID3D12Resource>,
        source_offset: u64,
        size: u64,
    ) {
        let (Some(destination), Some(source)) = (destination.as_ref(), source.as_ref()) else {
            return;
        };
        if let Some(blit) = copy::buffer_region(destination, destination_offset, source, source_offset, size) {
            self.record(Command::Copy(blit));
        }
    }

    pub(crate) fn CopyTextureRegion(
        &self,
        destination: *const D3D12_TEXTURE_COPY_LOCATION,
        x: u32,
        y: u32,
        z: u32,
        source: *const D3D12_TEXTURE_COPY_LOCATION,
        area: *const D3D12_BOX,
    ) {
        // SAFETY: the caller's: two locations, and a box or null.
        let (destination, source, area) = unsafe { (destination.as_ref(), source.as_ref(), area.as_ref()) };
        let (Some(destination), Some(source)) = (destination, source) else {
            return;
        };
        let at = [x, y, z].map(u64::from);
        match copy::texture_region(destination, at, source, area) {
            Some(blit) => self.record(Command::Copy(blit)),
            None => tracing::warn!("mac-loader-metal: a CopyTextureRegion that copies nothing was dropped"),
        }
    }

    pub(crate) fn CopyResource(&self, destination: Ref<ID3D12Resource>, source: Ref<ID3D12Resource>) {
        let (Some(destination), Some(source)) = (destination.as_ref(), source.as_ref()) else {
            return;
        };
        if let Some(blit) = copy::resource(destination, source) {
            self.record(Command::Copy(blit));
        }
    }
}

/// Points an attachment at `texture`'s `level` and `slice` (a depth plane,
/// of a 3D texture).
fn attach(
    attachment: &objc2_metal::MTLRenderPassAttachmentDescriptor,
    texture: &ProtocolObject<dyn MTLTexture>,
    level: u32,
    slice: u32,
) {
    attachment.setTexture(Some(texture));
    attachment.setLevel(level as usize);
    if texture.textureType() == MTLTextureType::Type3D {
        attachment.setDepthPlane(slice as usize);
    } else {
        attachment.setSlice(slice as usize);
    }
    attachment.setStoreAction(MTLStoreAction::Store);
}

/// Encodes a render pass that only clears (its load actions).
fn clear_pass(buffer: &ProtocolObject<dyn MTLCommandBuffer>, pass: &MTLRenderPassDescriptor) {
    match buffer.renderCommandEncoderWithDescriptor(pass) {
        Some(encoder) => encoder.endEncoding(),
        None => tracing::error!("mac-loader-metal: a clear's render pass was refused"),
    }
}

/// Plays `commands` into `buffer`.
pub fn encode(buffer: &ProtocolObject<dyn MTLCommandBuffer>, commands: &[Command]) {
    // The blit encoder of the copies since the last pass.
    let mut blits: Option<Retained<ProtocolObject<dyn MTLBlitCommandEncoder>>> = None;
    for command in commands {
        if !matches!(command, Command::Copy(_))
            && let Some(encoder) = blits.take()
        {
            encoder.endEncoding();
        }
        match command {
            Command::Clear { target, color } => {
                let pass = MTLRenderPassDescriptor::new();
                // SAFETY: attachment 0 is always there.
                let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
                attach(&attachment, &target.texture, target.level, target.slice);
                attachment.setLoadAction(MTLLoadAction::Clear);
                let [red, green, blue, alpha] = color.map(f64::from);
                attachment.setClearColor(MTLClearColor { red, green, blue, alpha });
                clear_pass(buffer, &pass);
            }
            Command::ClearDepth { target, depth, stencil } => {
                let pass = MTLRenderPassDescriptor::new();
                if let Some(depth) = depth {
                    let attachment = pass.depthAttachment();
                    attach(&attachment, &target.texture, target.level, target.slice);
                    attachment.setLoadAction(MTLLoadAction::Clear);
                    attachment.setClearDepth(f64::from(*depth));
                }
                if let Some(stencil) = stencil {
                    let attachment = pass.stencilAttachment();
                    attach(&attachment, &target.texture, target.level, target.slice);
                    attachment.setLoadAction(MTLLoadAction::Clear);
                    attachment.setClearStencil(u32::from(*stencil));
                }
                clear_pass(buffer, &pass);
            }
            Command::Copy(blit) => {
                if blits.is_none() {
                    blits = buffer.blitCommandEncoder();
                }
                match &blits {
                    Some(encoder) => copy::encode(encoder, blit),
                    None => tracing::error!("mac-loader-metal: a copy's blit encoder was refused"),
                }
            }
        }
    }
    if let Some(encoder) = blits {
        encoder.endEncoding();
    }
}
