//! Command allocators and command lists.
//!
//! A list records [`Command`]s; the queue plays them into a Metal command
//! buffer when the list is run ([`encode`]). Recording first and encoding at
//! `ExecuteCommandLists` is what D3D12 needs: a closed list may be run many
//! times, while a Metal command buffer is committed once.
//!
//! So far a list records clears of render targets. Barriers, old and
//! enhanced, are accepted and need nothing: Metal tracks the hazards of
//! every resource made here itself (the default, `MTLHazardTrackingModeTracked`),
//! so a texture drawn to and then read is waited for. Draws, dispatches and
//! copies come with M5.

#![allow(non_snake_case)]

use std::sync::Mutex;

use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLLoadAction, MTLRenderPassDescriptor, MTLStoreAction,
};
use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Graphics::Direct3D12::*;
use windows_core::{Ref, Result};

use super::descriptors::{self, RenderTarget, View};

/// What a list records.
#[derive(Clone, Debug)]
pub enum Command {
    /// `ClearRenderTargetView` of a whole view.
    Clear { target: RenderTarget, color: [f32; 4] },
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
    pub(crate) fn create(device: ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE, open: bool) -> ID3D12GraphicsCommandList7 {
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
    pub(crate) fn Reset(&self, _allocator: Ref<ID3D12CommandAllocator>, _state: Ref<ID3D12PipelineState>) -> Result<()> {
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
        let View::RenderTarget(target) = (unsafe { descriptors::read(*view) }) else { return };
        // SAFETY: the caller's: four floats.
        let color = if color.is_null() { [0.0; 4] } else { unsafe { *color.cast::<[f32; 4]>() } };
        self.record(Command::Clear { target, color });
    }
}

/// Plays `commands` into `buffer`.
pub fn encode(buffer: &ProtocolObject<dyn MTLCommandBuffer>, commands: &[Command]) {
    for command in commands {
        match command {
            Command::Clear { target, color } => {
                let pass = MTLRenderPassDescriptor::new();
                // SAFETY: attachment 0 is always there.
                let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
                attachment.setTexture(Some(&target.texture));
                attachment.setLevel(target.level as usize);
                attachment.setSlice(target.slice as usize);
                attachment.setLoadAction(MTLLoadAction::Clear);
                attachment.setStoreAction(MTLStoreAction::Store);
                let [red, green, blue, alpha] = color.map(f64::from);
                attachment.setClearColor(MTLClearColor { red, green, blue, alpha });
                match buffer.renderCommandEncoderWithDescriptor(&pass) {
                    Some(encoder) => encoder.endEncoding(),
                    None => tracing::error!("mac-loader-metal: a clear's render pass was refused"),
                }
            }
        }
    }
}
