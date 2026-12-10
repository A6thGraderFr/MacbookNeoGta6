//! Command queues over `MTLCommandQueue`. Work goes to the GPU in the order
//! it is given: each `ExecuteCommandLists`, `Signal` and `Present` is a
//! command buffer committed to the queue's Metal queue, which runs them in
//! that order. A `Wait` is kept and encoded at the start of the queue's next
//! command buffer, so nothing given after it runs before the fence's value.

#![allow(non_snake_case)]

use std::sync::Mutex;

use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLCommandQueue, MTLDevice, MTLEvent, MTLSharedEvent};
use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
use windows::Win32::Graphics::Direct3D12::*;
use windows_core::{AsImpl, Interface, Ref, Result};

use super::metal::{self, Mtl};
use super::{CommandList, Fence, list};

#[windows_core::implement(ID3D12CommandQueue)]
pub struct Queue {
    pub(crate) device: ID3D12Device,
    pub(crate) queue: Mtl<dyn MTLCommandQueue>,
    desc: D3D12_COMMAND_QUEUE_DESC,
    /// `Wait`s not yet encoded: the next command buffer waits for each.
    waits: Mutex<Vec<(Mtl<dyn MTLSharedEvent>, u64)>>,
}

impl Queue {
    pub(crate) fn create(
        device: ID3D12Device,
        gpu: &ProtocolObject<dyn MTLDevice>,
        desc: D3D12_COMMAND_QUEUE_DESC,
    ) -> Result<ID3D12CommandQueue> {
        // Metal's queues take 64 command buffers in flight by default; a frame here makes a few.
        let queue = gpu.newCommandQueue().ok_or(windows_core::Error::from(E_OUTOFMEMORY))?;
        Ok(Queue { device, queue, desc, waits: Mutex::new(Vec::new()) }.into())
    }

    /// A new command buffer on this queue, waiting first for every `Wait`
    /// given since the last one.
    pub(crate) fn buffer(&self) -> Result<Mtl<dyn MTLCommandBuffer>> {
        let buffer = self.queue.commandBuffer().ok_or(windows_core::Error::from(E_OUTOFMEMORY))?;
        let waits = std::mem::take(&mut *self.waits.lock().unwrap_or_else(|e| e.into_inner()));
        for (event, value) in waits {
            buffer.encodeWaitForEvent_value(ProtocolObject::<dyn MTLEvent>::from_ref(&*event), value);
        }
        Ok(buffer)
    }

    /// Our fence behind `fence`.
    fn fence(fence: &Ref<ID3D12Fence>) -> Result<ID3D12Fence1> {
        fence.ok()?.cast::<ID3D12Fence1>()
    }

    /// Plays each list's commands into one command buffer and commits it.
    pub(crate) fn ExecuteCommandLists(&self, count: u32, lists: *const Option<ID3D12CommandList>) {
        if lists.is_null() || count == 0 {
            return;
        }
        // SAFETY: the caller's: `count` lists.
        let lists = unsafe { std::slice::from_raw_parts(lists, count as usize) };
        let mut commands = Vec::new();
        for list in lists.iter().flatten() {
            match list.cast::<ID3D12GraphicsCommandList7>() {
                // SAFETY: every command list in the process is ours.
                Ok(ours) => commands.extend(unsafe { AsImpl::<CommandList>::as_impl(&ours) }.commands()),
                Err(e) => tracing::error!(error = %e, "mac-loader-metal: ExecuteCommandLists: not a command list of ours"),
            }
        }
        if commands.is_empty() {
            return;
        }
        match self.buffer() {
            Ok(buffer) => {
                list::encode(&buffer, &commands);
                buffer.commit();
            }
            Err(e) => tracing::error!(error = %e, "mac-loader-metal: ExecuteCommandLists: no command buffer"),
        }
    }

    /// The GPU's signal: the fence takes `value` once the work given before has run.
    pub(crate) fn Signal(&self, fence: Ref<ID3D12Fence>, value: u64) -> Result<()> {
        let fence = Queue::fence(&fence)?;
        // SAFETY: every fence in the process is ours.
        let fence = unsafe { AsImpl::<Fence>::as_impl(&fence) };
        let buffer = self.buffer()?;
        buffer.encodeSignalEvent_value(ProtocolObject::<dyn MTLEvent>::from_ref(&*fence.event), value);
        buffer.commit();
        Ok(())
    }

    /// The GPU's wait: what is given after this runs once the fence has `value`.
    pub(crate) fn Wait(&self, fence: Ref<ID3D12Fence>, value: u64) -> Result<()> {
        let fence = Queue::fence(&fence)?;
        // SAFETY: every fence in the process is ours.
        let fence = unsafe { AsImpl::<Fence>::as_impl(&fence) };
        if fence.event.signaledValue() < value {
            self.waits.lock().unwrap_or_else(|e| e.into_inner()).push((fence.event.clone(), value));
        }
        Ok(())
    }

    /// GPU timestamps count nanoseconds.
    pub(crate) fn GetTimestampFrequency(&self) -> Result<u64> {
        Ok(1_000_000_000)
    }

    pub(crate) fn GetDesc(&self) -> D3D12_COMMAND_QUEUE_DESC {
        self.desc
    }

    pub(crate) fn SetName(&self, name: &windows_core::PCWSTR) -> Result<()> {
        if name.is_null() {
            return Err(E_INVALIDARG.into());
        }
        self.queue.setLabel(metal::label(name).as_deref());
        Ok(())
    }
}
