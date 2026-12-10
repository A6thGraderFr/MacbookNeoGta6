//! The objects on the Mac's GPU, through the `windows` crate as the GPU
//! layer calls them. Each test is skipped (and says so) where Metal finds
//! no GPU, as in a virtual machine without one.

use objc2_metal::{
    MTLBlitCommandEncoder, MTLBuffer, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLDevice, MTLOrigin, MTLTexture,
    MTLPixelFormat, MTLResourceOptions, MTLSize,
};
use windows::Win32::Foundation::{E_FAIL, HANDLE};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_core::{AsImpl, Interface};

use super::*;

/// The device, through the shim's `D3D12CreateDevice` as the GPU layer makes it.
fn device() -> Option<ID3D12Device> {
    if gpu().is_none() {
        eprintln!("no Metal GPU here: skipped");
        return None;
    }
    assert!(crate::install());
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: a plain creation into `device`.
    unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.expect("D3D12CreateDevice");
    device
}

fn queue(device: &ID3D12Device) -> ID3D12CommandQueue {
    let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() };
    // SAFETY: a plain creation.
    unsafe { device.CreateCommandQueue(&desc) }.expect("CreateCommandQueue")
}

/// Waits here until `fence` has `value`.
fn wait(fence: &ID3D12Fence, value: u64) {
    // SAFETY: no event: the call waits.
    unsafe { fence.SetEventOnCompletion(value, HANDLE::default()) }.unwrap();
    // SAFETY: a plain query.
    assert!(unsafe { fence.GetCompletedValue() } >= value);
}

#[test]
fn one_device_per_process() {
    let Some(first) = device() else { return };
    let second = device().unwrap();
    assert_eq!(first.as_raw(), second.as_raw(), "D3D12 hands out the same device again");
    // A level above the device's.
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: as above.
    let refused = unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_2, &mut device) };
    assert_eq!(refused.unwrap_err().code(), DXGI_ERROR_UNSUPPORTED);
    // The newer interfaces of the same device.
    assert!(first.cast::<ID3D12Device10>().is_ok());
    // SAFETY: plain queries.
    unsafe {
        assert_eq!(first.GetNodeCount(), 1);
        let mut arch = D3D12_FEATURE_DATA_ARCHITECTURE1::default();
        first.CheckFeatureSupport(D3D12_FEATURE_ARCHITECTURE1, (&raw mut arch).cast(), size_of_val(&arch) as u32).unwrap();
        assert!(arch.UMA.as_bool());
    }
}

#[test]
fn the_adapter() {
    let Some(device) = device() else { return };
    // SAFETY: plain creation and queries.
    unsafe {
        let factory: IDXGIFactory6 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).unwrap();
        let desc = adapter.GetDesc1().unwrap();
        assert_eq!(desc.VendorId, crate::caps::APPLE);
        let end = desc.Description.iter().position(|&c| c == 0).unwrap();
        let name = String::from_utf16_lossy(&desc.Description[..end]);
        eprintln!("adapter: {name}, {} MB", desc.DedicatedVideoMemory >> 20);
        assert!(!name.is_empty());
        assert_eq!(
            factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(1, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).unwrap_err().code(),
            DXGI_ERROR_NOT_FOUND
        );
        let by_luid: IDXGIAdapter3 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).unwrap();
        let mut memory = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        by_luid.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut memory).unwrap();
        assert!(memory.Budget > 0);
        assert!(adapter.GetParent::<IDXGIFactory1>().is_ok());
        assert_eq!(adapter.EnumOutputs(0).unwrap_err().code(), DXGI_ERROR_NOT_FOUND);
    }
}

#[test]
fn fences_from_the_cpu_and_the_gpu() {
    let Some(device) = device() else { return };
    let queue = queue(&device);
    // SAFETY: plain calls on objects made here.
    unsafe {
        let fence: ID3D12Fence = device.CreateFence(5, D3D12_FENCE_FLAG_NONE).unwrap();
        assert_eq!(fence.GetCompletedValue(), 5);
        fence.Signal(7).unwrap();
        assert_eq!(fence.GetCompletedValue(), 7);
        queue.Signal(&fence, 9).unwrap();
        wait(&fence, 9);

        // The queue waits for another fence, which the CPU raises later: the signal after the wait
        // comes only then.
        let gate: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        queue.Wait(&gate, 1).unwrap();
        queue.Signal(&fence, 10).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(fence.GetCompletedValue(), 9, "the queue waits for the gate");
        gate.Signal(1).unwrap();
        wait(&fence, 10);
    }
}

#[test]
fn lists_open_and_close() {
    let Some(device) = device() else { return };
    // SAFETY: plain calls on objects made here.
    unsafe {
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let open: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
        open.Close().unwrap();
        assert_eq!(open.Close().unwrap_err().code(), E_FAIL, "closed twice");
        let device4 = device.cast::<ID3D12Device4>().unwrap();
        let closed: ID3D12GraphicsCommandList =
            device4.CreateCommandList1(0, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_FLAG_NONE).unwrap();
        assert!(closed.Close().is_err(), "made closed");
        closed.Reset(&allocator, None).unwrap();
        closed.Close().unwrap();
        assert_eq!(closed.GetType(), D3D12_COMMAND_LIST_TYPE_DIRECT);
    }
}

/// A clear recorded in a list, run on a queue, reaches the texture.
#[test]
fn a_clear_reaches_the_texture() {
    let Some(device) = device() else { return };
    let queue = queue(&device);
    let gpu = gpu().unwrap();
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 4,
        Height: 4,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..Default::default()
    };
    let texture = Resource::texture_2d(device.clone(), gpu, desc).unwrap();
    // SAFETY: plain calls on objects made here; the handles are the heap's own.
    unsafe {
        let heap: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: 2,
                ..Default::default()
            })
            .unwrap();
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
        let start = heap.GetCPUDescriptorHandleForHeapStart();
        let second = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start.ptr + step };
        device.CreateRenderTargetView(&texture.cast::<ID3D12Resource>().unwrap(), None, second);

        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
        list.ResourceBarrier(&[]);
        list.ClearRenderTargetView(second, &[1.0, 0.5, 0.0, 1.0], None);
        list.Close().unwrap();
        queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        queue.Signal(&fence, 1).unwrap();
        wait(&fence, 1);
    }
    // Read the texture back with Metal itself.
    // SAFETY: every resource is ours.
    let metal = unsafe { AsImpl::<Resource>::as_impl(&texture) }.texture.clone().unwrap();
    assert_eq!(metal.pixelFormat(), MTLPixelFormat::RGBA8Unorm);
    let out = gpu.newBufferWithLength_options(64, MTLResourceOptions::StorageModeShared).unwrap();
    let queue = gpu.newCommandQueue().unwrap();
    let buffer = queue.commandBuffer().unwrap();
    let blit = buffer.blitCommandEncoder().unwrap();
    // SAFETY: the whole 4×4 texture into 64 bytes, 16 a row.
    unsafe {
        blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
            &metal,
            0,
            0,
            MTLOrigin { x: 0, y: 0, z: 0 },
            MTLSize { width: 4, height: 4, depth: 1 },
            &out,
            0,
            16,
            64,
        );
    }
    blit.endEncoding();
    buffer.commit();
    buffer.waitUntilCompleted();
    // SAFETY: 64 bytes of a shared buffer the GPU is done with.
    let pixels = unsafe { std::slice::from_raw_parts(out.contents().as_ptr().cast::<u8>(), 64) };
    for pixel in pixels.chunks(4) {
        assert_eq!(pixel[0], 255);
        assert!(matches!(pixel[1], 127 | 128), "{pixel:?}");
        assert_eq!((pixel[2], pixel[3]), (0, 255));
    }
}

#[test]
fn the_present_pass_compiles() {
    if gpu().is_none() {
        eprintln!("no Metal GPU here: skipped");
        return;
    }
    for format in [MTLPixelFormat::BGRA8Unorm, MTLPixelFormat::BGRA8Unorm_sRGB, MTLPixelFormat::RGBA16Float, MTLPixelFormat::RGB10A2Unorm] {
        assert!(swapchain::pipeline(format).is_ok(), "{format:?}");
    }
}

#[test]
fn every_object_counted() {
    let names: Vec<_> = counts().iter().map(|(name, _, _)| *name).collect();
    for object in ["Factory", "Adapter", "SwapChain", "Device", "Queue", "Fence", "Allocator", "CommandList", "DescriptorHeap", "Resource"] {
        assert!(names.contains(&object), "{object}");
    }
}
