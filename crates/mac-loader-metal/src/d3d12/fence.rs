//! Fences over `MTLSharedEvent`: a 64-bit value the GPU (a queue's
//! `Signal`) and the CPU (the fence's own) both raise, and waits on it from
//! either side.

#![allow(non_snake_case)]

use std::ptr::NonNull;
use std::sync::{Arc, Condvar, Mutex};

use block2::RcBlock;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLDevice, MTLEvent, MTLSharedEvent};
use windows::Win32::Foundation::{E_OUTOFMEMORY, HANDLE};
use windows::Win32::Graphics::Direct3D12::*;
use windows_core::Result;

use super::metal::{self, Mtl};

#[windows_core::implement(ID3D12Fence1)]
pub struct Fence {
    pub(crate) device: ID3D12Device,
    pub(crate) event: Mtl<dyn MTLSharedEvent>,
    flags: D3D12_FENCE_FLAGS,
}

impl Fence {
    pub(crate) fn create(
        device: ID3D12Device,
        gpu: &ProtocolObject<dyn MTLDevice>,
        initial: u64,
        flags: D3D12_FENCE_FLAGS,
    ) -> Result<ID3D12Fence1> {
        let event = gpu.newSharedEvent().ok_or(windows_core::Error::from(E_OUTOFMEMORY))?;
        event.setSignaledValue(initial);
        Ok(Fence { device, event, flags }.into())
    }

    /// Runs `then` on Metal's listener thread once the fence reaches `value`
    /// (at once, there, if it has).
    fn when(&self, value: u64, then: impl Fn() + 'static) {
        let block = RcBlock::new(move |_: NonNull<ProtocolObject<dyn MTLSharedEvent>>, _: u64| then());
        // SAFETY: a block of the notification's type; Metal copies it before this returns.
        unsafe { self.event.notifyListener_atValue_block(metal::listener(), value, RcBlock::as_ptr(&block)) };
    }

    pub(crate) fn GetCompletedValue(&self) -> u64 {
        self.event.signaledValue()
    }

    /// The CPU's signal: the value is set now.
    pub(crate) fn Signal(&self, value: u64) -> Result<()> {
        self.event.setSignaledValue(value);
        Ok(())
    }

    /// Sets `event` once the fence reaches `value`; with no event, waits
    /// for it here.
    pub(crate) fn SetEventOnCompletion(&self, value: u64, event: HANDLE) -> Result<()> {
        if self.event.signaledValue() >= value {
            if !event.is_invalid() && !event.0.is_null() {
                // SAFETY: the caller's event handle.
                unsafe { windows::Win32::System::Threading::SetEvent(event) }?;
            }
            return Ok(());
        }
        if !event.0.is_null() {
            let handle = event.0 as usize;
            self.when(value, move || {
                // SAFETY: the caller's event handle, which D3D12's contract keeps open until it is set.
                // A Metal thread has no TEB: the shim's thunk gives it one.
                let _ = unsafe { windows::Win32::System::Threading::SetEvent(HANDLE(handle as *mut _)) };
            });
            return Ok(());
        }
        let reached = Arc::new((Mutex::new(false), Condvar::new()));
        let told = reached.clone();
        self.when(value, move || {
            *told.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
            told.1.notify_all();
        });
        let mut done = reached.0.lock().unwrap_or_else(|e| e.into_inner());
        while !*done {
            done = reached.1.wait(done).unwrap_or_else(|e| e.into_inner());
        }
        Ok(())
    }

    pub(crate) fn GetCreationFlags(&self) -> D3D12_FENCE_FLAGS {
        self.flags
    }

    pub(crate) fn SetName(&self, name: &windows_core::PCWSTR) -> Result<()> {
        self.event.setLabel(metal::label(name).as_deref());
        Ok(())
    }
}
