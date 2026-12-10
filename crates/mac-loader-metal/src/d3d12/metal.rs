//! The Metal side the objects share: the GPU, what it reports
//! ([`crate::caps::Caps`]), the listener fences notify through, and a
//! wrapper for Metal objects that are used from several threads.

use std::ops::Deref;
use std::sync::OnceLock;

use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice, MTLGPUFamily, MTLSharedEventListener};

use crate::caps::Caps;

// MTLCreateSystemDefaultDevice finds no GPU in a program that does not link Core Graphics.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {}

/// A Metal object behind a protocol (`id<MTLTexture>`), retained.
pub type Mtl<P> = Retained<ProtocolObject<P>>;

/// A retained Metal object used from any thread. Metal's devices, queues,
/// events, pipelines and resources may be (Apple: "Metal's thread
/// safety"), though `objc2-metal` marks only some of them `Send` and
/// `Sync`; command buffers and encoders are not, and never leave the call
/// that makes them.
pub struct Shared<T: ?Sized>(pub Retained<T>);

// SAFETY: see the type: only Metal's thread-safe objects are wrapped.
unsafe impl<T: ?Sized> Send for Shared<T> {}
// SAFETY: as above.
unsafe impl<T: ?Sized> Sync for Shared<T> {}

impl<T: ?Sized> Deref for Shared<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Message> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared(self.0.clone())
    }
}

impl<T: ?Sized + Message> std::fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Shared({:p})", Retained::as_ptr(&self.0))
    }
}

/// The GPU (`MTLCreateSystemDefaultDevice`), asked for once. None where the
/// Mac has no Metal device (a virtual machine without one).
pub fn gpu() -> Option<&'static Mtl<dyn MTLDevice>> {
    static GPU: OnceLock<Option<Mtl<dyn MTLDevice>>> = OnceLock::new();
    GPU.get_or_init(|| {
        let gpu = MTLCreateSystemDefaultDevice();
        match &gpu {
            Some(gpu) => tracing::info!(gpu = %gpu.name(), "mac-loader-metal: the GPU"),
            None => tracing::error!("mac-loader-metal: Metal found no GPU (MTLCreateSystemDefaultDevice)"),
        }
        gpu
    })
    .as_ref()
}

/// What the GPU reports about itself.
pub fn caps(gpu: &ProtocolObject<dyn MTLDevice>) -> Caps {
    let apple_family = (1..=10)
        .rev()
        .find(|&n| gpu.supportsFamily(MTLGPUFamily(MTLGPUFamily::Apple1.0 + n as isize - 1)))
        .unwrap_or(0);
    Caps {
        name: gpu.name().to_string(),
        registry_id: gpu.registryID(),
        unified_memory: gpu.hasUnifiedMemory(),
        working_set: gpu.recommendedMaxWorkingSetSize(),
        apple_family,
        bc: gpu.supportsBCTextureCompression(),
        raytracing: gpu.supportsRaytracing(),
    }
}

/// What the GPU reports, asked once ([`gpu`]'s).
pub fn gpu_caps() -> Option<&'static Caps> {
    static CAPS: OnceLock<Option<Caps>> = OnceLock::new();
    CAPS.get_or_init(|| gpu().map(|gpu| caps(gpu))).as_ref()
}

/// The listener every fence's notifications go through (one dispatch queue
/// of Metal's own).
pub fn listener() -> &'static MTLSharedEventListener {
    static LISTENER: OnceLock<Retained<MTLSharedEventListener>> = OnceLock::new();
    LISTENER.get_or_init(MTLSharedEventListener::new)
}

/// A D3D12 object's name (`SetName`) as a Metal label.
pub fn label(name: &windows_core::PCWSTR) -> Option<Retained<NSString>> {
    if name.is_null() {
        return None;
    }
    // SAFETY: `SetName` takes a NUL-terminated UTF-16 string.
    let text = unsafe { name.to_string() }.ok()?;
    Some(NSString::from_str(&text))
}
