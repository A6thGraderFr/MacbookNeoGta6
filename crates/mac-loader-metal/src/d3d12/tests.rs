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

/// A committed resource of `desc` in a heap of `kind`.
fn committed(device: &ID3D12Device, kind: D3D12_HEAP_TYPE, desc: &D3D12_RESOURCE_DESC) -> ID3D12Resource {
    let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
    let mut out: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation into `out`.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, D3D12_RESOURCE_STATE_COMMON, None, &mut out) }
        .expect("CreateCommittedResource");
    out.unwrap()
}

fn buffer_desc(size: u64) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    }
}

fn texture_desc(format: DXGI_FORMAT, width: u64, height: u32, slices: u16, mips: u16) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width,
        Height: height,
        DepthOrArraySize: slices,
        MipLevels: mips,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    }
}

/// A buffer's memory, mapped.
fn map(resource: &ID3D12Resource) -> *mut u8 {
    let mut data = std::ptr::null_mut();
    // SAFETY: a plain map into `data`.
    unsafe { resource.Map(0, None, Some(&mut data)) }.expect("Map");
    data.cast()
}

/// Records a list with `record`, runs it on `queue` and waits for it.
fn run(device: &ID3D12Device, queue: &ID3D12CommandQueue, record: impl FnOnce(&ID3D12GraphicsCommandList)) {
    // SAFETY: plain calls on objects made here.
    unsafe {
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
        record(&list);
        list.Close().unwrap();
        queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        queue.Signal(&fence, 1).unwrap();
        wait(&fence, 1);
    }
}

/// A copy location of `resource`'s subresource `index` (the resource borrowed, not held).
fn subresource(resource: &ID3D12Resource, index: u32) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: the same pointer, not released (`ManuallyDrop`).
        pResource: unsafe { std::mem::transmute_copy(resource) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: index },
    }
}

/// A copy location of `footprint` in `buffer`.
fn placed(buffer: &ID3D12Resource, footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: as above.
        pResource: unsafe { std::mem::transmute_copy(buffer) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
    }
}

/// The footprints of every subresource of `desc`, their rows and row sizes, and the total.
fn footprints(
    device: &ID3D12Device,
    desc: &D3D12_RESOURCE_DESC,
    count: u32,
) -> (Vec<D3D12_PLACED_SUBRESOURCE_FOOTPRINT>, Vec<u32>, Vec<u64>, u64) {
    let n = count as usize;
    let (mut layouts, mut rows, mut sizes, mut total) = (vec![Default::default(); n], vec![0; n], vec![0; n], 0);
    // SAFETY: room for `count` of each.
    unsafe {
        device.GetCopyableFootprints(
            desc,
            0,
            count,
            0,
            Some(layouts.as_mut_ptr()),
            Some(rows.as_mut_ptr()),
            Some(sizes.as_mut_ptr()),
            Some(&mut total),
        )
    };
    (layouts, rows, sizes, total)
}

/// A handle `index` descriptors into `heap`.
fn at(device: &ID3D12Device, heap: &ID3D12DescriptorHeap, index: usize) -> D3D12_CPU_DESCRIPTOR_HANDLE {
    // SAFETY: plain queries.
    unsafe {
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + index * step }
    }
}

fn descriptor_heap(device: &ID3D12Device, kind: D3D12_DESCRIPTOR_HEAP_TYPE, visible: bool) -> ID3D12DescriptorHeap {
    let flags = if visible { D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE } else { D3D12_DESCRIPTOR_HEAP_FLAG_NONE };
    // SAFETY: a plain creation.
    unsafe { device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: 8, Flags: flags, NodeMask: 0 }) }
        .unwrap()
}

/// A shader-visible heap's entries as the shaders read them.
fn entries(heap: &ID3D12DescriptorHeap) -> Vec<crate::ir::Entry> {
    // SAFETY: every descriptor heap is ours; the entries are the heap's 8, which the GPU does not write.
    unsafe {
        let ours = AsImpl::<DescriptorHeap>::as_impl(heap);
        let (buffer, address) = ours.entries(heap.GetGPUDescriptorHandleForHeapStart()).expect("a shader-visible heap");
        assert_eq!(address, buffer.gpuAddress());
        std::slice::from_raw_parts(buffer.contents().as_ptr().cast::<crate::ir::Entry>(), 8).to_vec()
    }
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
    let texture = committed(&device, D3D12_HEAP_TYPE_DEFAULT, &desc);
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
        device.CreateRenderTargetView(&texture, None, second);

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
    let metal = Resource::of(&texture).unwrap().texture().unwrap().clone();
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
    for object in [
        "Factory",
        "Adapter",
        "SwapChain",
        "Device",
        "Queue",
        "Fence",
        "Allocator",
        "CommandList",
        "DescriptorHeap",
        "Resource",
        "Heap",
        "RootSignature",
    ] {
        assert!(names.contains(&object), "{object}");
    }
}

/// Bytes go from an upload buffer to the GPU's memory and back to a readback buffer.
#[test]
fn buffers_up_and_back() {
    let Some(device) = device() else { return };
    let queue = queue(&device);
    let upload = committed(&device, D3D12_HEAP_TYPE_UPLOAD, &buffer_desc(1024));
    let default = committed(&device, D3D12_HEAP_TYPE_DEFAULT, &buffer_desc(1024));
    let readback = committed(&device, D3D12_HEAP_TYPE_READBACK, &buffer_desc(1024));
    // SAFETY: plain queries; the mapped memory is 1024 bytes the GPU does not use meanwhile.
    unsafe {
        assert_ne!(upload.GetGPUVirtualAddress(), 0);
        assert_ne!(default.GetGPUVirtualAddress(), upload.GetGPUVirtualAddress());
        let mut data = std::ptr::null_mut();
        assert_eq!(default.Map(0, None, Some(&mut data)).unwrap_err().code(), E_INVALIDARG, "the GPU's alone");
        let mut heap = D3D12_HEAP_PROPERTIES::default();
        readback.GetHeapProperties(Some(&mut heap), None).unwrap();
        assert_eq!(heap.Type, D3D12_HEAP_TYPE_READBACK);
        assert_eq!(default.GetDesc().Alignment, 65536);
        let bytes = std::slice::from_raw_parts_mut(map(&upload), 1024);
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (i * 7 + 3) as u8;
        }
    }
    run(&device, &queue, |list| unsafe {
        // SAFETY: the buffers are alive until the list has run.
        list.CopyBufferRegion(&default, 0, &upload, 0, 1024);
        list.CopyResource(&readback, &default);
        // Past the end: dropped.
        list.CopyBufferRegion(&readback, 1000, &upload, 0, 100);
    });
    // SAFETY: the GPU is done with it.
    let back = unsafe { std::slice::from_raw_parts(map(&readback), 1024) };
    assert!(back.iter().enumerate().all(|(i, &b)| b == (i * 7 + 3) as u8));
}

/// Every subresource of `desc` (`count` of them) through footprints into a texture and back out.
fn round_trip(device: &ID3D12Device, queue: &ID3D12CommandQueue, desc: &D3D12_RESOURCE_DESC, count: u32) {
    let (layouts, rows, sizes, total) = footprints(device, desc, count);
    assert_ne!(total, u64::MAX);
    let upload = committed(device, D3D12_HEAP_TYPE_UPLOAD, &buffer_desc(total));
    let readback = committed(device, D3D12_HEAP_TYPE_READBACK, &buffer_desc(total));
    let texture = committed(device, D3D12_HEAP_TYPE_DEFAULT, desc);
    let byte = |i: usize, row: usize, x: usize| (i * 31 + row * 7 + x) as u8;
    let each = |memory: *mut u8, mut f: Box<dyn FnMut(&mut u8, u8) + '_>| {
        for i in 0..count as usize {
            let f_ = &layouts[i];
            for row in 0..(rows[i] * f_.Footprint.Depth) as usize {
                let start = f_.Offset as usize + row * f_.Footprint.RowPitch as usize;
                // SAFETY: inside the footprints' total.
                let line = unsafe { std::slice::from_raw_parts_mut(memory.add(start), sizes[i] as usize) };
                for (x, b) in line.iter_mut().enumerate() {
                    f(b, byte(i, row, x));
                }
            }
        }
    };
    each(map(&upload), Box::new(|b, v| *b = v));
    run(device, queue, |list| unsafe {
        // SAFETY: the resources are alive until the list has run.
        for i in 0..count as usize {
            list.CopyTextureRegion(&subresource(&texture, i as u32), 0, 0, 0, &placed(&upload, layouts[i]), None);
        }
        for i in 0..count as usize {
            list.CopyTextureRegion(&placed(&readback, layouts[i]), 0, 0, 0, &subresource(&texture, i as u32), None);
        }
    });
    let mut wrong = 0;
    each(map(&readback), Box::new(|b, v| wrong += usize::from(*b != v)));
    assert_eq!(wrong, 0, "bytes that did not come back, format {}", desc.Format.0);
}

#[test]
fn textures_through_footprints() {
    let Some(device) = device() else { return };
    let queue = queue(&device);
    // An array of two 8x8 slices with every mip level (four).
    let desc = texture_desc(DXGI_FORMAT_R8G8B8A8_UNORM, 8, 8, 2, 0);
    round_trip(&device, &queue, &desc, 8);
    let texture = committed(&device, D3D12_HEAP_TYPE_DEFAULT, &desc);
    // SAFETY: a plain query.
    assert_eq!(unsafe { texture.GetDesc() }.MipLevels, 4, "the mip levels counted");
    // 16-bit floats, 8 bytes a texel, a width that is no power of two.
    round_trip(&device, &queue, &texture_desc(DXGI_FORMAT_R16G16B16A16_FLOAT, 13, 5, 1, 1), 1);
    // Block-compressed, down to the levels smaller than a block.
    if super::metal::gpu_caps().unwrap().bc {
        round_trip(&device, &queue, &texture_desc(DXGI_FORMAT_BC1_UNORM, 8, 8, 1, 0), 4);
        round_trip(&device, &queue, &texture_desc(DXGI_FORMAT_BC7_UNORM, 16, 4, 1, 1), 1);
    }
}

/// A box of one texture into another, at an offset.
#[test]
fn a_region_between_textures() {
    let Some(device) = device() else { return };
    let queue = queue(&device);
    let desc = texture_desc(DXGI_FORMAT_R8G8B8A8_UNORM, 8, 8, 1, 1);
    let (layouts, _, _, total) = footprints(&device, &desc, 1);
    let upload = committed(&device, D3D12_HEAP_TYPE_UPLOAD, &buffer_desc(total));
    let readback = committed(&device, D3D12_HEAP_TYPE_READBACK, &buffer_desc(total));
    let (from, to) = (committed(&device, D3D12_HEAP_TYPE_DEFAULT, &desc), committed(&device, D3D12_HEAP_TYPE_DEFAULT, &desc));
    let pitch = layouts[0].Footprint.RowPitch as usize;
    // SAFETY: inside the buffer: 8 rows of 32 bytes, `pitch` apart.
    unsafe {
        let up = map(&upload);
        for y in 0..8 {
            for x in 0..32 {
                *up.add(y * pitch + x) = (y * 32 + x) as u8;
            }
        }
    }
    let area = D3D12_BOX { left: 4, top: 2, front: 0, right: 8, bottom: 4, back: 1 };
    run(&device, &queue, |list| unsafe {
        // SAFETY: the resources are alive until the list has run.
        list.CopyTextureRegion(&subresource(&from, 0), 0, 0, 0, &placed(&upload, layouts[0]), None);
        list.CopyTextureRegion(&subresource(&to, 0), 1, 5, 0, &subresource(&from, 0), Some(&area));
        list.CopyTextureRegion(&placed(&readback, layouts[0]), 0, 0, 0, &subresource(&to, 0), None);
    });
    let back = map(&readback);
    // SAFETY: as above.
    let texel = |x: usize, y: usize| unsafe { *back.add(y * pitch + x * 4) };
    assert_eq!(texel(1, 5), (2 * 32 + 4 * 4) as u8, "the box's corner, at (1, 5)");
    assert_eq!(texel(4, 6), (3 * 32 + 7 * 4) as u8, "its far corner");
}

#[test]
fn placed_resources() {
    let Some(device) = device() else { return };
    let queue = queue(&device);
    // SAFETY: plain creations and queries.
    unsafe {
        let mut heap: Option<ID3D12Heap> = None;
        let props = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        device
            .CreateHeap(&D3D12_HEAP_DESC { SizeInBytes: 4 << 20, Properties: props, Alignment: 0, Flags: D3D12_HEAP_FLAG_NONE }, &mut heap)
            .unwrap();
        let heap = heap.unwrap();
        assert_eq!(heap.GetDesc().Alignment, 65536);
        let place = |offset: u64, desc: &D3D12_RESOURCE_DESC| {
            let mut out: Option<ID3D12Resource> = None;
            device.CreatePlacedResource(&heap, offset, desc, D3D12_RESOURCE_STATE_COMMON, None, &mut out).map(|()| out.unwrap())
        };
        let texture_desc = texture_desc(DXGI_FORMAT_R8G8B8A8_UNORM, 64, 64, 1, 1);
        let info = device.GetResourceAllocationInfo(0, &[texture_desc]);
        assert!(info.SizeInBytes >= 64 * 64 * 4 && info.Alignment.is_multiple_of(65536), "{info:?}");
        let buffer = place(0, &buffer_desc(256)).unwrap();
        let texture = place(info.Alignment.max(65536), &texture_desc).unwrap();
        assert_eq!(texture.GetDesc().Width, 64);
        assert_eq!(place(4 << 20, &buffer_desc(256)).unwrap_err().code(), E_INVALIDARG, "past the end");
        assert_eq!(place(4096, &buffer_desc(256)).unwrap_err().code(), E_INVALIDARG, "not at 64 KiB");
        assert_eq!(place((4 << 20) - 65536, &buffer_desc(131072)).unwrap_err().code(), E_INVALIDARG, "does not fit");

        let upload = committed(&device, D3D12_HEAP_TYPE_UPLOAD, &buffer_desc(256));
        let readback = committed(&device, D3D12_HEAP_TYPE_READBACK, &buffer_desc(256));
        std::slice::from_raw_parts_mut(map(&upload), 256).fill(0x5a);
        run(&device, &queue, |list| {
            list.CopyBufferRegion(&buffer, 0, &upload, 0, 256);
            list.CopyBufferRegion(&readback, 0, &buffer, 0, 256);
        });
        assert!(std::slice::from_raw_parts(map(&readback), 256).iter().all(|&b| b == 0x5a));
    }
}

#[test]
fn allocation_info() {
    let Some(device) = device() else { return };
    // SAFETY: plain queries.
    unsafe {
        let two = device.GetResourceAllocationInfo(0, &[buffer_desc(100), buffer_desc(70_000)]);
        assert_eq!((two.SizeInBytes, two.Alignment), (65536 + 131072, 65536));
        let descs = [buffer_desc(100), texture_desc(DXGI_FORMAT_R8G8B8A8_UNORM, 256, 256, 1, 0)];
        let mut each = [D3D12_RESOURCE_ALLOCATION_INFO1::default(); 2];
        let all = device.cast::<ID3D12Device4>().unwrap().GetResourceAllocationInfo1(0, 2, descs.as_ptr(), Some(each.as_mut_ptr()));
        assert_eq!(each[0].Offset, 0);
        assert!(each[1].Offset >= 65536 && each[1].SizeInBytes >= 256 * 256 * 4);
        assert_eq!(all.SizeInBytes, each[1].Offset + each[1].SizeInBytes);
        let wrong = device.GetResourceAllocationInfo(0, &[texture_desc(DXGI_FORMAT_UNKNOWN, 4, 4, 1, 1)]);
        assert_eq!(wrong.SizeInBytes, u64::MAX);
    }
}

#[test]
fn descriptors_write_the_shaders_entries() {
    let Some(device) = device() else { return };
    let heap = descriptor_heap(&device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, true);
    let cpu = descriptor_heap(&device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, false);
    let buffer = committed(&device, D3D12_HEAP_TYPE_DEFAULT, &buffer_desc(4096));
    let texture = committed(&device, D3D12_HEAP_TYPE_DEFAULT, &texture_desc(DXGI_FORMAT_R8G8B8A8_TYPELESS, 4, 4, 1, 3));
    // SAFETY: plain calls; every handle is one of the two heaps'.
    unsafe {
        let address = buffer.GetGPUVirtualAddress();
        let cbv = D3D12_CONSTANT_BUFFER_VIEW_DESC { BufferLocation: address + 256, SizeInBytes: 256 };
        device.CreateConstantBufferView(Some(&cbv), at(&device, &heap, 0));
        let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: 0x1688,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 1, MipLevels: u32::MAX, PlaneSlice: 0, ResourceMinLODClamp: 0.5 },
            },
        };
        device.CreateShaderResourceView(&texture, Some(&srv), at(&device, &heap, 1));
        let structured = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_UNKNOWN,
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Shader4ComponentMapping: 0x1688,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV { FirstElement: 4, NumElements: 8, StructureByteStride: 16, Flags: D3D12_BUFFER_SRV_FLAG_NONE },
            },
        };
        device.CreateShaderResourceView(&buffer, Some(&structured), at(&device, &heap, 2));
        let typed = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_FLOAT,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV { FirstElement: 3, NumElements: 10, StructureByteStride: 0, Flags: D3D12_BUFFER_SRV_FLAG_NONE },
            },
            ..structured
        };
        device.CreateShaderResourceView(&buffer, Some(&typed), at(&device, &heap, 3));
        device.CreateShaderResourceView(None, Some(&structured), at(&device, &heap, 4));
        let raw = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_UAV { FirstElement: 2, NumElements: 4, Flags: D3D12_BUFFER_UAV_FLAG_RAW, ..Default::default() },
            },
        };
        device.CreateUnorderedAccessView(&buffer, None, Some(&raw), at(&device, &heap, 6));
        // One written where the shaders do not look, and copied to where they do.
        device.CreateConstantBufferView(Some(&cbv), at(&device, &cpu, 0));
        device.CopyDescriptorsSimple(1, at(&device, &heap, 5), at(&device, &cpu, 0), D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);

        let e = entries(&heap);
        assert_eq!(e[0], [address + 256, 0, 256], "a constant buffer");
        assert_eq!(e[1][0], 0);
        assert_ne!(e[1][1], 0, "a texture view's resource ID");
        assert_eq!(e[1][2], u64::from(0.5f32.to_bits()), "its LOD clamp");
        assert_eq!(e[2], [address + 64, 0, 128], "a structured buffer");
        assert_eq!(e[3][0], address + 12, "a typed buffer");
        assert_ne!(e[3][1], 0);
        assert_eq!(e[3][2] & 0xffff_ffff, 40);
        assert_ne!(e[3][2] >> 63, 0);
        assert_eq!(e[4], crate::ir::NONE, "a null view");
        assert_eq!(e[5], e[0], "copied");
        assert_eq!(e[6], [address + 8, 0, 16], "a raw buffer");
        // A heap the shaders do not see has no entries.
        assert!(AsImpl::<DescriptorHeap>::as_impl(&cpu).entries(cpu.GetGPUDescriptorHandleForHeapStart()).is_none());
    }
}

#[test]
fn samplers_and_their_entries() {
    let Some(device) = device() else { return };
    let heap = descriptor_heap(&device, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, true);
    let linear = D3D12_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        MipLODBias: 1.0,
        MaxAnisotropy: 1,
        MaxLOD: f32::MAX,
        ..Default::default()
    };
    let shadow = D3D12_SAMPLER_DESC {
        Filter: D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT,
        ComparisonFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_BORDER,
        BorderColor: [1.0; 4],
        ..linear
    };
    let anisotropic = D3D12_SAMPLER_DESC { Filter: D3D12_FILTER_ANISOTROPIC, MaxAnisotropy: 8, ..linear };
    // SAFETY: plain calls into the heap's handles.
    unsafe {
        device.CreateSampler(&linear, at(&device, &heap, 0));
        device.CreateSampler(&linear, at(&device, &heap, 1));
        device.CreateSampler(&shadow, at(&device, &heap, 2));
        device.CreateSampler(&anisotropic, at(&device, &heap, 3));
    }
    let e = entries(&heap);
    assert_ne!(e[0][1], 0, "a sampler's resource ID");
    assert_eq!(e[0][2], u64::from(1.0f32.to_bits()), "its LOD bias");
    assert_eq!(e[0], e[1], "the same sampler state again");
    assert!(e[2][1] != 0 && e[2][1] != e[0][1]);
    assert!(e[3][1] != 0 && e[3][1] != e[0][1]);
}

#[test]
fn root_signatures() {
    let Some(device) = device() else { return };
    let ranges = [D3D12_DESCRIPTOR_RANGE1 {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: u32::MAX,
        Flags: D3D12_DESCRIPTOR_RANGE_FLAG_DESCRIPTORS_VOLATILE,
        ..Default::default()
    }];
    let parameters = [
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 4 },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 { NumDescriptorRanges: 1, pDescriptorRanges: ranges.as_ptr() },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        },
    ];
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumParameters: 2,
                pParameters: parameters.as_ptr(),
                Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
                ..Default::default()
            },
        },
    };
    // SAFETY: a description, its arrays alive; the blob's bytes are its own.
    unsafe {
        let mut blob = None;
        // Through the shim, as the GPU layer calls it.
        D3D12SerializeVersionedRootSignature(&desc, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        let signature: ID3D12RootSignature = device.CreateRootSignature(0, bytes).unwrap();
        let ours = RootSignature::of(&signature);
        assert_eq!(ours.signature.parameters.len(), 2);
        assert_eq!(ours.signature.version, crate::root::V1_1);
        let refused = device.CreateRootSignature::<ID3D12RootSignature>(0, b"not a root signature");
        assert_eq!(refused.unwrap_err().code(), E_INVALIDARG);
    }
}

/// Clears of a depth buffer, read back a plane at a time.
#[test]
fn depth_clears() {
    let Some(device) = device() else { return };
    let queue = queue(&device);
    let heap = descriptor_heap(&device, D3D12_DESCRIPTOR_HEAP_TYPE_DSV, false);
    for (format, planes) in [(DXGI_FORMAT_D32_FLOAT, 1), (DXGI_FORMAT_D32_FLOAT_S8X24_UINT, 2)] {
        let desc = D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, ..texture_desc(format, 4, 4, 1, 1) };
        let texture = committed(&device, D3D12_HEAP_TYPE_DEFAULT, &desc);
        let (layouts, _, _, total) = footprints(&device, &desc, planes);
        let readback = committed(&device, D3D12_HEAP_TYPE_READBACK, &buffer_desc(total));
        let view = at(&device, &heap, 0);
        // SAFETY: plain calls; the handle is the heap's.
        unsafe { device.CreateDepthStencilView(&texture, None, view) };
        run(&device, &queue, |list| unsafe {
            // SAFETY: the resources are alive until the list has run.
            list.ClearDepthStencilView(view, D3D12_CLEAR_FLAG_DEPTH | D3D12_CLEAR_FLAG_STENCIL, 0.25, 7, None);
            for plane in 0..planes {
                let l = layouts[plane as usize];
                list.CopyTextureRegion(&placed(&readback, l), 0, 0, 0, &subresource(&texture, plane), None);
            }
        });
        let back = map(&readback);
        let pitch = layouts[0].Footprint.RowPitch as usize;
        // SAFETY: inside the readback buffer: four rows of each plane.
        unsafe {
            for y in 0..4 {
                let row = std::slice::from_raw_parts(back.add(layouts[0].Offset as usize + y * pitch).cast::<f32>(), 4);
                assert_eq!(row, [0.25; 4], "depth, format {}", format.0);
            }
            if planes == 2 {
                let stencil = back.add(layouts[1].Offset as usize);
                let pitch = layouts[1].Footprint.RowPitch as usize;
                for y in 0..4 {
                    assert_eq!(std::slice::from_raw_parts(stencil.add(y * pitch), 4), [7; 4], "stencil");
                }
            }
        }
    }
}
