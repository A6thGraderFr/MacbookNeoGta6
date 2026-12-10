// Written by gen/stubs.py from the vendored windows crate's traits: do not edit; run the script again.
//
// Every method of every interface the Metal backend's objects implement. A method an object has itself
// (the same name in an `impl` block of its own) is called; the rest answer as the API does when it cannot,
// and log their name once.

#![allow(non_snake_case, unused_variables, clippy::too_many_arguments, clippy::not_unsafe_ptr_arg_deref)]

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::*;

use super::*;

impl IDXGIObject_Impl for Factory_Impl {
    fn SetPrivateData(&self, name: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, name: *const windows_core::GUID, punknown: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn GetPrivateData(&self, name: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn GetParent(&self, riid: *const windows_core::GUID, ppparent: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Foundation::E_NOINTERFACE.into())
    }
}

impl IDXGIFactory_Impl for Factory_Impl {
    fn EnumAdapters(&self, adapter: u32) -> windows_core::Result<IDXGIAdapter> {
        Factory::EnumAdapters(self, adapter)
    }
    fn MakeWindowAssociation(&self, windowhandle: windows::Win32::Foundation::HWND, flags: DXGI_MWA_FLAGS) -> windows_core::Result<()> {
        Factory::MakeWindowAssociation(self, windowhandle, flags)
    }
    fn GetWindowAssociation(&self) -> windows_core::Result<windows::Win32::Foundation::HWND> {
        Factory::GetWindowAssociation(self)
    }
    fn CreateSwapChain(&self, pdevice: windows_core::Ref<windows_core::IUnknown>, pdesc: *const DXGI_SWAP_CHAIN_DESC, ppswapchain: windows_core::OutRef<IDXGISwapChain>) -> windows_core::HRESULT {
        Factory::CreateSwapChain(self, pdevice, pdesc, ppswapchain)
    }
    fn CreateSoftwareAdapter(&self, module: windows::Win32::Foundation::HMODULE) -> windows_core::Result<IDXGIAdapter> {
        crate::d3d12::stub::missing("IDXGIFactory::CreateSoftwareAdapter"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl IDXGIFactory1_Impl for Factory_Impl {
    fn EnumAdapters1(&self, adapter: u32) -> windows_core::Result<IDXGIAdapter1> {
        Factory::EnumAdapters1(self, adapter)
    }
    fn IsCurrent(&self) -> windows_core::BOOL {
        Factory::IsCurrent(self)
    }
}

impl IDXGIFactory2_Impl for Factory_Impl {
    fn IsWindowedStereoEnabled(&self) -> windows_core::BOOL {
        crate::d3d12::stub::missing("IDXGIFactory2::IsWindowedStereoEnabled"); Default::default()
    }
    fn CreateSwapChainForHwnd(&self, pdevice: windows_core::Ref<windows_core::IUnknown>, hwnd: windows::Win32::Foundation::HWND, pdesc: *const DXGI_SWAP_CHAIN_DESC1, pfullscreendesc: *const DXGI_SWAP_CHAIN_FULLSCREEN_DESC, prestricttooutput: windows_core::Ref<IDXGIOutput>) -> windows_core::Result<IDXGISwapChain1> {
        Factory::CreateSwapChainForHwnd(self, pdevice, hwnd, pdesc, pfullscreendesc, prestricttooutput)
    }
    fn CreateSwapChainForCoreWindow(&self, pdevice: windows_core::Ref<windows_core::IUnknown>, pwindow: windows_core::Ref<windows_core::IUnknown>, pdesc: *const DXGI_SWAP_CHAIN_DESC1, prestricttooutput: windows_core::Ref<IDXGIOutput>) -> windows_core::Result<IDXGISwapChain1> {
        crate::d3d12::stub::missing("IDXGIFactory2::CreateSwapChainForCoreWindow"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetSharedResourceAdapterLuid(&self, hresource: windows::Win32::Foundation::HANDLE) -> windows_core::Result<windows::Win32::Foundation::LUID> {
        crate::d3d12::stub::missing("IDXGIFactory2::GetSharedResourceAdapterLuid"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn RegisterStereoStatusWindow(&self, windowhandle: windows::Win32::Foundation::HWND, wmsg: u32) -> windows_core::Result<u32> {
        crate::d3d12::stub::missing("IDXGIFactory2::RegisterStereoStatusWindow"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn RegisterStereoStatusEvent(&self, hevent: windows::Win32::Foundation::HANDLE) -> windows_core::Result<u32> {
        crate::d3d12::stub::missing("IDXGIFactory2::RegisterStereoStatusEvent"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn UnregisterStereoStatus(&self, dwcookie: u32) {
        crate::d3d12::stub::missing("IDXGIFactory2::UnregisterStereoStatus");
    }
    fn RegisterOcclusionStatusWindow(&self, windowhandle: windows::Win32::Foundation::HWND, wmsg: u32) -> windows_core::Result<u32> {
        crate::d3d12::stub::missing("IDXGIFactory2::RegisterOcclusionStatusWindow"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn RegisterOcclusionStatusEvent(&self, hevent: windows::Win32::Foundation::HANDLE) -> windows_core::Result<u32> {
        crate::d3d12::stub::missing("IDXGIFactory2::RegisterOcclusionStatusEvent"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn UnregisterOcclusionStatus(&self, dwcookie: u32) {
        crate::d3d12::stub::missing("IDXGIFactory2::UnregisterOcclusionStatus");
    }
    fn CreateSwapChainForComposition(&self, pdevice: windows_core::Ref<windows_core::IUnknown>, pdesc: *const DXGI_SWAP_CHAIN_DESC1, prestricttooutput: windows_core::Ref<IDXGIOutput>) -> windows_core::Result<IDXGISwapChain1> {
        crate::d3d12::stub::missing("IDXGIFactory2::CreateSwapChainForComposition"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl IDXGIFactory3_Impl for Factory_Impl {
    fn GetCreationFlags(&self) -> DXGI_CREATE_FACTORY_FLAGS {
        Factory::GetCreationFlags(self)
    }
}

impl IDXGIFactory4_Impl for Factory_Impl {
    fn EnumAdapterByLuid(&self, adapterluid: &windows::Win32::Foundation::LUID, riid: *const windows_core::GUID, ppvadapter: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Factory::EnumAdapterByLuid(self, adapterluid, riid, ppvadapter)
    }
    fn EnumWarpAdapter(&self, riid: *const windows_core::GUID, ppvadapter: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGIFactory4::EnumWarpAdapter"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl IDXGIFactory5_Impl for Factory_Impl {
    fn CheckFeatureSupport(&self, feature: DXGI_FEATURE, pfeaturesupportdata: *mut core::ffi::c_void, featuresupportdatasize: u32) -> windows_core::Result<()> {
        Factory::CheckFeatureSupport(self, feature, pfeaturesupportdata, featuresupportdatasize)
    }
}

impl IDXGIFactory6_Impl for Factory_Impl {
    fn EnumAdapterByGpuPreference(&self, adapter: u32, gpupreference: DXGI_GPU_PREFERENCE, riid: *const windows_core::GUID, ppvadapter: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Factory::EnumAdapterByGpuPreference(self, adapter, gpupreference, riid, ppvadapter)
    }
}

impl IDXGIObject_Impl for Adapter_Impl {
    fn SetPrivateData(&self, name: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, name: *const windows_core::GUID, punknown: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn GetPrivateData(&self, name: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn GetParent(&self, riid: *const windows_core::GUID, ppparent: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Adapter::GetParent(self, riid, ppparent)
    }
}

impl IDXGIAdapter_Impl for Adapter_Impl {
    fn EnumOutputs(&self, output: u32) -> windows_core::Result<IDXGIOutput> {
        Adapter::EnumOutputs(self, output)
    }
    fn GetDesc(&self) -> windows_core::Result<DXGI_ADAPTER_DESC> {
        Adapter::GetDesc(self)
    }
    fn CheckInterfaceSupport(&self, interfacename: *const windows_core::GUID) -> windows_core::Result<i64> {
        crate::d3d12::stub::missing("IDXGIAdapter::CheckInterfaceSupport"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl IDXGIAdapter1_Impl for Adapter_Impl {
    fn GetDesc1(&self) -> windows_core::Result<DXGI_ADAPTER_DESC1> {
        Adapter::GetDesc1(self)
    }
}

impl IDXGIAdapter2_Impl for Adapter_Impl {
    fn GetDesc2(&self) -> windows_core::Result<DXGI_ADAPTER_DESC2> {
        Adapter::GetDesc2(self)
    }
}

impl IDXGIAdapter3_Impl for Adapter_Impl {
    fn RegisterHardwareContentProtectionTeardownStatusEvent(&self, hevent: windows::Win32::Foundation::HANDLE) -> windows_core::Result<u32> {
        crate::d3d12::stub::missing("IDXGIAdapter3::RegisterHardwareContentProtectionTeardownStatusEvent"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn UnregisterHardwareContentProtectionTeardownStatus(&self, dwcookie: u32) {
        crate::d3d12::stub::missing("IDXGIAdapter3::UnregisterHardwareContentProtectionTeardownStatus");
    }
    fn QueryVideoMemoryInfo(&self, nodeindex: u32, memorysegmentgroup: DXGI_MEMORY_SEGMENT_GROUP, pvideomemoryinfo: *mut DXGI_QUERY_VIDEO_MEMORY_INFO) -> windows_core::Result<()> {
        Adapter::QueryVideoMemoryInfo(self, nodeindex, memorysegmentgroup, pvideomemoryinfo)
    }
    fn SetVideoMemoryReservation(&self, nodeindex: u32, memorysegmentgroup: DXGI_MEMORY_SEGMENT_GROUP, reservation: u64) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGIAdapter3::SetVideoMemoryReservation"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn RegisterVideoMemoryBudgetChangeNotificationEvent(&self, hevent: windows::Win32::Foundation::HANDLE) -> windows_core::Result<u32> {
        crate::d3d12::stub::missing("IDXGIAdapter3::RegisterVideoMemoryBudgetChangeNotificationEvent"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn UnregisterVideoMemoryBudgetChangeNotification(&self, dwcookie: u32) {
        crate::d3d12::stub::missing("IDXGIAdapter3::UnregisterVideoMemoryBudgetChangeNotification");
    }
}

impl IDXGIAdapter4_Impl for Adapter_Impl {
    fn GetDesc3(&self) -> windows_core::Result<DXGI_ADAPTER_DESC3> {
        Adapter::GetDesc3(self)
    }
}

impl IDXGIObject_Impl for SwapChain_Impl {
    fn SetPrivateData(&self, name: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, name: *const windows_core::GUID, punknown: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn GetPrivateData(&self, name: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn GetParent(&self, riid: *const windows_core::GUID, ppparent: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        SwapChain::GetParent(self, riid, ppparent)
    }
}

impl IDXGIDeviceSubObject_Impl for SwapChain_Impl {
    fn GetDevice(&self, riid: *const windows_core::GUID, ppdevice: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        SwapChain::GetDevice(self, riid, ppdevice)
    }
}

impl IDXGISwapChain_Impl for SwapChain_Impl {
    fn Present(&self, syncinterval: u32, flags: DXGI_PRESENT) -> windows_core::HRESULT {
        SwapChain::Present(self, syncinterval, flags)
    }
    fn GetBuffer(&self, buffer: u32, riid: *const windows_core::GUID, ppsurface: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        SwapChain::GetBuffer(self, buffer, riid, ppsurface)
    }
    fn SetFullscreenState(&self, fullscreen: windows_core::BOOL, ptarget: windows_core::Ref<IDXGIOutput>) -> windows_core::Result<()> {
        SwapChain::SetFullscreenState(self, fullscreen, ptarget)
    }
    fn GetFullscreenState(&self, pfullscreen: *mut windows_core::BOOL, pptarget: windows_core::OutRef<IDXGIOutput>) -> windows_core::Result<()> {
        SwapChain::GetFullscreenState(self, pfullscreen, pptarget)
    }
    fn GetDesc(&self) -> windows_core::Result<DXGI_SWAP_CHAIN_DESC> {
        SwapChain::GetDesc(self)
    }
    fn ResizeBuffers(&self, buffercount: u32, width: u32, height: u32, newformat: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT, swapchainflags: &DXGI_SWAP_CHAIN_FLAG) -> windows_core::Result<()> {
        SwapChain::ResizeBuffers(self, buffercount, width, height, newformat, swapchainflags)
    }
    fn ResizeTarget(&self, pnewtargetparameters: *const windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_DESC) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGISwapChain::ResizeTarget"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetContainingOutput(&self) -> windows_core::Result<IDXGIOutput> {
        crate::d3d12::stub::missing("IDXGISwapChain::GetContainingOutput"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetFrameStatistics(&self, pstats: *mut DXGI_FRAME_STATISTICS) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGISwapChain::GetFrameStatistics"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetLastPresentCount(&self) -> windows_core::Result<u32> {
        SwapChain::GetLastPresentCount(self)
    }
}

impl IDXGISwapChain1_Impl for SwapChain_Impl {
    fn GetDesc1(&self) -> windows_core::Result<DXGI_SWAP_CHAIN_DESC1> {
        SwapChain::GetDesc1(self)
    }
    fn GetFullscreenDesc(&self) -> windows_core::Result<DXGI_SWAP_CHAIN_FULLSCREEN_DESC> {
        crate::d3d12::stub::missing("IDXGISwapChain1::GetFullscreenDesc"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetHwnd(&self) -> windows_core::Result<windows::Win32::Foundation::HWND> {
        SwapChain::GetHwnd(self)
    }
    fn GetCoreWindow(&self, refiid: *const windows_core::GUID, ppunk: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGISwapChain1::GetCoreWindow"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn Present1(&self, syncinterval: u32, presentflags: DXGI_PRESENT, ppresentparameters: *const DXGI_PRESENT_PARAMETERS) -> windows_core::HRESULT {
        SwapChain::Present1(self, syncinterval, presentflags, ppresentparameters)
    }
    fn IsTemporaryMonoSupported(&self) -> windows_core::BOOL {
        crate::d3d12::stub::missing("IDXGISwapChain1::IsTemporaryMonoSupported"); Default::default()
    }
    fn GetRestrictToOutput(&self) -> windows_core::Result<IDXGIOutput> {
        crate::d3d12::stub::missing("IDXGISwapChain1::GetRestrictToOutput"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn SetBackgroundColor(&self, pcolor: *const DXGI_RGBA) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGISwapChain1::SetBackgroundColor"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetBackgroundColor(&self) -> windows_core::Result<DXGI_RGBA> {
        crate::d3d12::stub::missing("IDXGISwapChain1::GetBackgroundColor"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn SetRotation(&self, rotation: windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_ROTATION) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGISwapChain1::SetRotation"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetRotation(&self) -> windows_core::Result<windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_ROTATION> {
        crate::d3d12::stub::missing("IDXGISwapChain1::GetRotation"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl IDXGISwapChain2_Impl for SwapChain_Impl {
    fn SetSourceSize(&self, width: u32, height: u32) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGISwapChain2::SetSourceSize"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetSourceSize(&self, pwidth: *mut u32, pheight: *mut u32) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGISwapChain2::GetSourceSize"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn SetMaximumFrameLatency(&self, maxlatency: u32) -> windows_core::Result<()> {
        SwapChain::SetMaximumFrameLatency(self, maxlatency)
    }
    fn GetMaximumFrameLatency(&self) -> windows_core::Result<u32> {
        SwapChain::GetMaximumFrameLatency(self)
    }
    fn GetFrameLatencyWaitableObject(&self) -> windows::Win32::Foundation::HANDLE {
        crate::d3d12::stub::missing("IDXGISwapChain2::GetFrameLatencyWaitableObject"); Default::default()
    }
    fn SetMatrixTransform(&self, pmatrix: *const DXGI_MATRIX_3X2_F) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGISwapChain2::SetMatrixTransform"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetMatrixTransform(&self, pmatrix: *mut DXGI_MATRIX_3X2_F) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGISwapChain2::GetMatrixTransform"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl IDXGISwapChain3_Impl for SwapChain_Impl {
    fn GetCurrentBackBufferIndex(&self) -> u32 {
        SwapChain::GetCurrentBackBufferIndex(self)
    }
    fn CheckColorSpaceSupport(&self, colorspace: windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_TYPE) -> windows_core::Result<u32> {
        SwapChain::CheckColorSpaceSupport(self, colorspace)
    }
    fn SetColorSpace1(&self, colorspace: windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_TYPE) -> windows_core::Result<()> {
        SwapChain::SetColorSpace1(self, colorspace)
    }
    fn ResizeBuffers1(&self, buffercount: u32, width: u32, height: u32, format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT, swapchainflags: &DXGI_SWAP_CHAIN_FLAG, pcreationnodemask: *const u32, pppresentqueue: *const Option<windows_core::IUnknown>) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGISwapChain3::ResizeBuffers1"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl IDXGISwapChain4_Impl for SwapChain_Impl {
    fn SetHDRMetaData(&self, r#type: DXGI_HDR_METADATA_TYPE, size: u32, pmetadata: *const core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("IDXGISwapChain4::SetHDRMetaData"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Object_Impl for Device_Impl {
    fn GetPrivateData(&self, guid: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn SetPrivateData(&self, guid: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, guid: *const windows_core::GUID, pdata: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetName(&self, name: &windows_core::PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }
}

impl ID3D12Device_Impl for Device_Impl {
    fn GetNodeCount(&self) -> u32 {
        Device::GetNodeCount(self)
    }
    fn CreateCommandQueue(&self, pdesc: *const D3D12_COMMAND_QUEUE_DESC, riid: *const windows_core::GUID, ppcommandqueue: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateCommandQueue(self, pdesc, riid, ppcommandqueue)
    }
    fn CreateCommandAllocator(&self, r#type: D3D12_COMMAND_LIST_TYPE, riid: *const windows_core::GUID, ppcommandallocator: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateCommandAllocator(self, r#type, riid, ppcommandallocator)
    }
    fn CreateGraphicsPipelineState(&self, pdesc: *const D3D12_GRAPHICS_PIPELINE_STATE_DESC, riid: *const windows_core::GUID, pppipelinestate: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device::CreateGraphicsPipelineState"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn CreateComputePipelineState(&self, pdesc: *const D3D12_COMPUTE_PIPELINE_STATE_DESC, riid: *const windows_core::GUID, pppipelinestate: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device::CreateComputePipelineState"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn CreateCommandList(&self, nodemask: u32, r#type: D3D12_COMMAND_LIST_TYPE, pcommandallocator: windows_core::Ref<ID3D12CommandAllocator>, pinitialstate: windows_core::Ref<ID3D12PipelineState>, riid: *const windows_core::GUID, ppcommandlist: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateCommandList(self, nodemask, r#type, pcommandallocator, pinitialstate, riid, ppcommandlist)
    }
    fn CheckFeatureSupport(&self, feature: D3D12_FEATURE, pfeaturesupportdata: *mut core::ffi::c_void, featuresupportdatasize: u32) -> windows_core::Result<()> {
        Device::CheckFeatureSupport(self, feature, pfeaturesupportdata, featuresupportdatasize)
    }
    fn CreateDescriptorHeap(&self, pdescriptorheapdesc: *const D3D12_DESCRIPTOR_HEAP_DESC, riid: *const windows_core::GUID, ppvheap: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateDescriptorHeap(self, pdescriptorheapdesc, riid, ppvheap)
    }
    fn GetDescriptorHandleIncrementSize(&self, descriptorheaptype: D3D12_DESCRIPTOR_HEAP_TYPE) -> u32 {
        Device::GetDescriptorHandleIncrementSize(self, descriptorheaptype)
    }
    fn CreateRootSignature(&self, nodemask: u32, pblobwithrootsignature: *const core::ffi::c_void, bloblengthinbytes: usize, riid: *const windows_core::GUID, ppvrootsignature: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateRootSignature(self, nodemask, pblobwithrootsignature, bloblengthinbytes, riid, ppvrootsignature)
    }
    fn CreateConstantBufferView(&self, pdesc: *const D3D12_CONSTANT_BUFFER_VIEW_DESC, destdescriptor: &D3D12_CPU_DESCRIPTOR_HANDLE) {
        Device::CreateConstantBufferView(self, pdesc, destdescriptor)
    }
    fn CreateShaderResourceView(&self, presource: windows_core::Ref<ID3D12Resource>, pdesc: *const D3D12_SHADER_RESOURCE_VIEW_DESC, destdescriptor: &D3D12_CPU_DESCRIPTOR_HANDLE) {
        Device::CreateShaderResourceView(self, presource, pdesc, destdescriptor)
    }
    fn CreateUnorderedAccessView(&self, presource: windows_core::Ref<ID3D12Resource>, pcounterresource: windows_core::Ref<ID3D12Resource>, pdesc: *const D3D12_UNORDERED_ACCESS_VIEW_DESC, destdescriptor: &D3D12_CPU_DESCRIPTOR_HANDLE) {
        Device::CreateUnorderedAccessView(self, presource, pcounterresource, pdesc, destdescriptor)
    }
    fn CreateRenderTargetView(&self, presource: windows_core::Ref<ID3D12Resource>, pdesc: *const D3D12_RENDER_TARGET_VIEW_DESC, destdescriptor: &D3D12_CPU_DESCRIPTOR_HANDLE) {
        Device::CreateRenderTargetView(self, presource, pdesc, destdescriptor)
    }
    fn CreateDepthStencilView(&self, presource: windows_core::Ref<ID3D12Resource>, pdesc: *const D3D12_DEPTH_STENCIL_VIEW_DESC, destdescriptor: &D3D12_CPU_DESCRIPTOR_HANDLE) {
        Device::CreateDepthStencilView(self, presource, pdesc, destdescriptor)
    }
    fn CreateSampler(&self, pdesc: *const D3D12_SAMPLER_DESC, destdescriptor: &D3D12_CPU_DESCRIPTOR_HANDLE) {
        Device::CreateSampler(self, pdesc, destdescriptor)
    }
    fn CopyDescriptors(&self, numdestdescriptorranges: u32, pdestdescriptorrangestarts: *const D3D12_CPU_DESCRIPTOR_HANDLE, pdestdescriptorrangesizes: *const u32, numsrcdescriptorranges: u32, psrcdescriptorrangestarts: *const D3D12_CPU_DESCRIPTOR_HANDLE, psrcdescriptorrangesizes: *const u32, descriptorheapstype: D3D12_DESCRIPTOR_HEAP_TYPE) {
        Device::CopyDescriptors(self, numdestdescriptorranges, pdestdescriptorrangestarts, pdestdescriptorrangesizes, numsrcdescriptorranges, psrcdescriptorrangestarts, psrcdescriptorrangesizes, descriptorheapstype)
    }
    fn CopyDescriptorsSimple(&self, numdescriptors: u32, destdescriptorrangestart: &D3D12_CPU_DESCRIPTOR_HANDLE, srcdescriptorrangestart: &D3D12_CPU_DESCRIPTOR_HANDLE, descriptorheapstype: D3D12_DESCRIPTOR_HEAP_TYPE) {
        Device::CopyDescriptorsSimple(self, numdescriptors, destdescriptorrangestart, srcdescriptorrangestart, descriptorheapstype)
    }
    fn GetResourceAllocationInfo(&self, visiblemask: u32, numresourcedescs: u32, presourcedescs: *const D3D12_RESOURCE_DESC) -> D3D12_RESOURCE_ALLOCATION_INFO {
        Device::GetResourceAllocationInfo(self, visiblemask, numresourcedescs, presourcedescs)
    }
    fn GetCustomHeapProperties(&self, nodemask: u32, heaptype: D3D12_HEAP_TYPE) -> D3D12_HEAP_PROPERTIES {
        crate::d3d12::stub::missing("ID3D12Device::GetCustomHeapProperties"); Default::default()
    }
    fn CreateCommittedResource(&self, pheapproperties: *const D3D12_HEAP_PROPERTIES, heapflags: D3D12_HEAP_FLAGS, pdesc: *const D3D12_RESOURCE_DESC, initialresourcestate: D3D12_RESOURCE_STATES, poptimizedclearvalue: *const D3D12_CLEAR_VALUE, riidresource: *const windows_core::GUID, ppvresource: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateCommittedResource(self, pheapproperties, heapflags, pdesc, initialresourcestate, poptimizedclearvalue, riidresource, ppvresource)
    }
    fn CreateHeap(&self, pdesc: *const D3D12_HEAP_DESC, riid: *const windows_core::GUID, ppvheap: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateHeap(self, pdesc, riid, ppvheap)
    }
    fn CreatePlacedResource(&self, pheap: windows_core::Ref<ID3D12Heap>, heapoffset: u64, pdesc: *const D3D12_RESOURCE_DESC, initialstate: D3D12_RESOURCE_STATES, poptimizedclearvalue: *const D3D12_CLEAR_VALUE, riid: *const windows_core::GUID, ppvresource: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreatePlacedResource(self, pheap, heapoffset, pdesc, initialstate, poptimizedclearvalue, riid, ppvresource)
    }
    fn CreateReservedResource(&self, pdesc: *const D3D12_RESOURCE_DESC, initialstate: D3D12_RESOURCE_STATES, poptimizedclearvalue: *const D3D12_CLEAR_VALUE, riid: *const windows_core::GUID, ppvresource: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device::CreateReservedResource"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn CreateSharedHandle(&self, pobject: windows_core::Ref<ID3D12DeviceChild>, pattributes: *const windows::Win32::Security::SECURITY_ATTRIBUTES, access: u32, name: &windows_core::PCWSTR) -> windows_core::Result<windows::Win32::Foundation::HANDLE> {
        crate::d3d12::stub::missing("ID3D12Device::CreateSharedHandle"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn OpenSharedHandle(&self, nthandle: windows::Win32::Foundation::HANDLE, riid: *const windows_core::GUID, ppvobj: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device::OpenSharedHandle"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn OpenSharedHandleByName(&self, name: &windows_core::PCWSTR, access: u32) -> windows_core::Result<windows::Win32::Foundation::HANDLE> {
        crate::d3d12::stub::missing("ID3D12Device::OpenSharedHandleByName"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn MakeResident(&self, numobjects: u32, ppobjects: *const Option<ID3D12Pageable>) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device::MakeResident"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn Evict(&self, numobjects: u32, ppobjects: *const Option<ID3D12Pageable>) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device::Evict"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn CreateFence(&self, initialvalue: u64, flags: D3D12_FENCE_FLAGS, riid: *const windows_core::GUID, ppfence: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateFence(self, initialvalue, flags, riid, ppfence)
    }
    fn GetDeviceRemovedReason(&self) -> windows_core::Result<()> {
        Device::GetDeviceRemovedReason(self)
    }
    fn GetCopyableFootprints(&self, presourcedesc: *const D3D12_RESOURCE_DESC, firstsubresource: u32, numsubresources: u32, baseoffset: u64, playouts: *mut D3D12_PLACED_SUBRESOURCE_FOOTPRINT, pnumrows: *mut u32, prowsizeinbytes: *mut u64, ptotalbytes: *mut u64) {
        Device::GetCopyableFootprints(self, presourcedesc, firstsubresource, numsubresources, baseoffset, playouts, pnumrows, prowsizeinbytes, ptotalbytes)
    }
    fn CreateQueryHeap(&self, pdesc: *const D3D12_QUERY_HEAP_DESC, riid: *const windows_core::GUID, ppvheap: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device::CreateQueryHeap"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn SetStablePowerState(&self, enable: windows_core::BOOL) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device::SetStablePowerState"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn CreateCommandSignature(&self, pdesc: *const D3D12_COMMAND_SIGNATURE_DESC, prootsignature: windows_core::Ref<ID3D12RootSignature>, riid: *const windows_core::GUID, ppvcommandsignature: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device::CreateCommandSignature"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetResourceTiling(&self, ptiledresource: windows_core::Ref<ID3D12Resource>, pnumtilesforentireresource: *mut u32, ppackedmipdesc: *mut D3D12_PACKED_MIP_INFO, pstandardtileshapefornonpackedmips: *mut D3D12_TILE_SHAPE, pnumsubresourcetilings: *mut u32, firstsubresourcetilingtoget: u32, psubresourcetilingsfornonpackedmips: *mut D3D12_SUBRESOURCE_TILING) {
        crate::d3d12::stub::missing("ID3D12Device::GetResourceTiling");
    }
    fn GetAdapterLuid(&self) -> windows::Win32::Foundation::LUID {
        Device::GetAdapterLuid(self)
    }
}

impl ID3D12Device1_Impl for Device_Impl {
    fn CreatePipelineLibrary(&self, plibraryblob: *const core::ffi::c_void, bloblength: usize, riid: *const windows_core::GUID, pppipelinelibrary: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device1::CreatePipelineLibrary"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn SetEventOnMultipleFenceCompletion(&self, ppfences: *const Option<ID3D12Fence>, pfencevalues: *const u64, numfences: u32, flags: D3D12_MULTIPLE_FENCE_WAIT_FLAGS, hevent: windows::Win32::Foundation::HANDLE) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device1::SetEventOnMultipleFenceCompletion"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn SetResidencyPriority(&self, numobjects: u32, ppobjects: *const Option<ID3D12Pageable>, ppriorities: *const D3D12_RESIDENCY_PRIORITY) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device1::SetResidencyPriority"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Device2_Impl for Device_Impl {
    fn CreatePipelineState(&self, pdesc: *const D3D12_PIPELINE_STATE_STREAM_DESC, riid: *const windows_core::GUID, pppipelinestate: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device2::CreatePipelineState"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Device3_Impl for Device_Impl {
    fn OpenExistingHeapFromAddress(&self, paddress: *const core::ffi::c_void, riid: *const windows_core::GUID, ppvheap: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device3::OpenExistingHeapFromAddress"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn OpenExistingHeapFromFileMapping(&self, hfilemapping: windows::Win32::Foundation::HANDLE, riid: *const windows_core::GUID, ppvheap: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device3::OpenExistingHeapFromFileMapping"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn EnqueueMakeResident(&self, flags: D3D12_RESIDENCY_FLAGS, numobjects: u32, ppobjects: *const Option<ID3D12Pageable>, pfencetosignal: windows_core::Ref<ID3D12Fence>, fencevaluetosignal: u64) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device3::EnqueueMakeResident"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Device4_Impl for Device_Impl {
    fn CreateCommandList1(&self, nodemask: u32, r#type: D3D12_COMMAND_LIST_TYPE, flags: D3D12_COMMAND_LIST_FLAGS, riid: *const windows_core::GUID, ppcommandlist: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateCommandList1(self, nodemask, r#type, flags, riid, ppcommandlist)
    }
    fn CreateProtectedResourceSession(&self, pdesc: *const D3D12_PROTECTED_RESOURCE_SESSION_DESC, riid: *const windows_core::GUID, ppsession: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device4::CreateProtectedResourceSession"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn CreateCommittedResource1(&self, pheapproperties: *const D3D12_HEAP_PROPERTIES, heapflags: D3D12_HEAP_FLAGS, pdesc: *const D3D12_RESOURCE_DESC, initialresourcestate: D3D12_RESOURCE_STATES, poptimizedclearvalue: *const D3D12_CLEAR_VALUE, pprotectedsession: windows_core::Ref<ID3D12ProtectedResourceSession>, riidresource: *const windows_core::GUID, ppvresource: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateCommittedResource1(self, pheapproperties, heapflags, pdesc, initialresourcestate, poptimizedclearvalue, pprotectedsession, riidresource, ppvresource)
    }
    fn CreateHeap1(&self, pdesc: *const D3D12_HEAP_DESC, pprotectedsession: windows_core::Ref<ID3D12ProtectedResourceSession>, riid: *const windows_core::GUID, ppvheap: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateHeap1(self, pdesc, pprotectedsession, riid, ppvheap)
    }
    fn CreateReservedResource1(&self, pdesc: *const D3D12_RESOURCE_DESC, initialstate: D3D12_RESOURCE_STATES, poptimizedclearvalue: *const D3D12_CLEAR_VALUE, pprotectedsession: windows_core::Ref<ID3D12ProtectedResourceSession>, riid: *const windows_core::GUID, ppvresource: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device4::CreateReservedResource1"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetResourceAllocationInfo1(&self, visiblemask: u32, numresourcedescs: u32, presourcedescs: *const D3D12_RESOURCE_DESC, presourceallocationinfo1: *mut D3D12_RESOURCE_ALLOCATION_INFO1) -> D3D12_RESOURCE_ALLOCATION_INFO {
        Device::GetResourceAllocationInfo1(self, visiblemask, numresourcedescs, presourcedescs, presourceallocationinfo1)
    }
}

impl ID3D12Device5_Impl for Device_Impl {
    fn CreateLifetimeTracker(&self, powner: windows_core::Ref<ID3D12LifetimeOwner>, riid: *const windows_core::GUID, ppvtracker: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device5::CreateLifetimeTracker"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn RemoveDevice(&self) {
        crate::d3d12::stub::missing("ID3D12Device5::RemoveDevice");
    }
    fn EnumerateMetaCommands(&self, pnummetacommands: *mut u32, pdescs: *mut D3D12_META_COMMAND_DESC) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device5::EnumerateMetaCommands"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn EnumerateMetaCommandParameters(&self, commandid: *const windows_core::GUID, stage: D3D12_META_COMMAND_PARAMETER_STAGE, ptotalstructuresizeinbytes: *mut u32, pparametercount: *mut u32, pparameterdescs: *mut D3D12_META_COMMAND_PARAMETER_DESC) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device5::EnumerateMetaCommandParameters"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn CreateMetaCommand(&self, commandid: *const windows_core::GUID, nodemask: u32, pcreationparametersdata: *const core::ffi::c_void, creationparametersdatasizeinbytes: usize, riid: *const windows_core::GUID, ppmetacommand: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device5::CreateMetaCommand"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn CreateStateObject(&self, pdesc: *const D3D12_STATE_OBJECT_DESC, riid: *const windows_core::GUID, ppstateobject: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device5::CreateStateObject"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetRaytracingAccelerationStructurePrebuildInfo(&self, pdesc: *const D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS, pinfo: *mut D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO) {
        crate::d3d12::stub::missing("ID3D12Device5::GetRaytracingAccelerationStructurePrebuildInfo");
    }
    fn CheckDriverMatchingIdentifier(&self, serializeddatatype: D3D12_SERIALIZED_DATA_TYPE, pidentifiertocheck: *const D3D12_SERIALIZED_DATA_DRIVER_MATCHING_IDENTIFIER) -> D3D12_DRIVER_MATCHING_IDENTIFIER_STATUS {
        crate::d3d12::stub::missing("ID3D12Device5::CheckDriverMatchingIdentifier"); Default::default()
    }
}

impl ID3D12Device6_Impl for Device_Impl {
    fn SetBackgroundProcessingMode(&self, mode: D3D12_BACKGROUND_PROCESSING_MODE, measurementsaction: D3D12_MEASUREMENTS_ACTION, heventtosignaluponcompletion: windows::Win32::Foundation::HANDLE, pbfurthermeasurementsdesired: *mut windows_core::BOOL) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device6::SetBackgroundProcessingMode"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Device7_Impl for Device_Impl {
    fn AddToStateObject(&self, paddition: *const D3D12_STATE_OBJECT_DESC, pstateobjecttogrowfrom: windows_core::Ref<ID3D12StateObject>, riid: *const windows_core::GUID, ppnewstateobject: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device7::AddToStateObject"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn CreateProtectedResourceSession1(&self, pdesc: *const D3D12_PROTECTED_RESOURCE_SESSION_DESC1, riid: *const windows_core::GUID, ppsession: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device7::CreateProtectedResourceSession1"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Device8_Impl for Device_Impl {
    fn GetResourceAllocationInfo2(&self, visiblemask: u32, numresourcedescs: u32, presourcedescs: *const D3D12_RESOURCE_DESC1, presourceallocationinfo1: *mut D3D12_RESOURCE_ALLOCATION_INFO1) -> D3D12_RESOURCE_ALLOCATION_INFO {
        Device::GetResourceAllocationInfo2(self, visiblemask, numresourcedescs, presourcedescs, presourceallocationinfo1)
    }
    fn CreateCommittedResource2(&self, pheapproperties: *const D3D12_HEAP_PROPERTIES, heapflags: D3D12_HEAP_FLAGS, pdesc: *const D3D12_RESOURCE_DESC1, initialresourcestate: D3D12_RESOURCE_STATES, poptimizedclearvalue: *const D3D12_CLEAR_VALUE, pprotectedsession: windows_core::Ref<ID3D12ProtectedResourceSession>, riidresource: *const windows_core::GUID, ppvresource: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateCommittedResource2(self, pheapproperties, heapflags, pdesc, initialresourcestate, poptimizedclearvalue, pprotectedsession, riidresource, ppvresource)
    }
    fn CreatePlacedResource1(&self, pheap: windows_core::Ref<ID3D12Heap>, heapoffset: u64, pdesc: *const D3D12_RESOURCE_DESC1, initialstate: D3D12_RESOURCE_STATES, poptimizedclearvalue: *const D3D12_CLEAR_VALUE, riid: *const windows_core::GUID, ppvresource: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreatePlacedResource1(self, pheap, heapoffset, pdesc, initialstate, poptimizedclearvalue, riid, ppvresource)
    }
    fn CreateSamplerFeedbackUnorderedAccessView(&self, ptargetedresource: windows_core::Ref<ID3D12Resource>, pfeedbackresource: windows_core::Ref<ID3D12Resource>, destdescriptor: &D3D12_CPU_DESCRIPTOR_HANDLE) {
        crate::d3d12::stub::missing("ID3D12Device8::CreateSamplerFeedbackUnorderedAccessView");
    }
    fn GetCopyableFootprints1(&self, presourcedesc: *const D3D12_RESOURCE_DESC1, firstsubresource: u32, numsubresources: u32, baseoffset: u64, playouts: *mut D3D12_PLACED_SUBRESOURCE_FOOTPRINT, pnumrows: *mut u32, prowsizeinbytes: *mut u64, ptotalbytes: *mut u64) {
        Device::GetCopyableFootprints1(self, presourcedesc, firstsubresource, numsubresources, baseoffset, playouts, pnumrows, prowsizeinbytes, ptotalbytes)
    }
}

impl ID3D12Device9_Impl for Device_Impl {
    fn CreateShaderCacheSession(&self, pdesc: *const D3D12_SHADER_CACHE_SESSION_DESC, riid: *const windows_core::GUID, ppvsession: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device9::CreateShaderCacheSession"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn ShaderCacheControl(&self, kinds: D3D12_SHADER_CACHE_KIND_FLAGS, control: D3D12_SHADER_CACHE_CONTROL_FLAGS) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device9::ShaderCacheControl"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn CreateCommandQueue1(&self, pdesc: *const D3D12_COMMAND_QUEUE_DESC, creatorid: *const windows_core::GUID, riid: *const windows_core::GUID, ppcommandqueue: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device9::CreateCommandQueue1"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Device10_Impl for Device_Impl {
    fn CreateCommittedResource3(&self, pheapproperties: *const D3D12_HEAP_PROPERTIES, heapflags: D3D12_HEAP_FLAGS, pdesc: *const D3D12_RESOURCE_DESC1, initiallayout: D3D12_BARRIER_LAYOUT, poptimizedclearvalue: *const D3D12_CLEAR_VALUE, pprotectedsession: windows_core::Ref<ID3D12ProtectedResourceSession>, numcastableformats: u32, pcastableformats: *const windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT, riidresource: *const windows_core::GUID, ppvresource: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreateCommittedResource3(self, pheapproperties, heapflags, pdesc, initiallayout, poptimizedclearvalue, pprotectedsession, numcastableformats, pcastableformats, riidresource, ppvresource)
    }
    fn CreatePlacedResource2(&self, pheap: windows_core::Ref<ID3D12Heap>, heapoffset: u64, pdesc: *const D3D12_RESOURCE_DESC1, initiallayout: D3D12_BARRIER_LAYOUT, poptimizedclearvalue: *const D3D12_CLEAR_VALUE, numcastableformats: u32, pcastableformats: *const windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT, riid: *const windows_core::GUID, ppvresource: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Device::CreatePlacedResource2(self, pheap, heapoffset, pdesc, initiallayout, poptimizedclearvalue, numcastableformats, pcastableformats, riid, ppvresource)
    }
    fn CreateReservedResource2(&self, pdesc: *const D3D12_RESOURCE_DESC, initiallayout: D3D12_BARRIER_LAYOUT, poptimizedclearvalue: *const D3D12_CLEAR_VALUE, pprotectedsession: windows_core::Ref<ID3D12ProtectedResourceSession>, numcastableformats: u32, pcastableformats: *const windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT, riid: *const windows_core::GUID, ppvresource: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device10::CreateReservedResource2"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Device11_Impl for Device_Impl {
    fn CreateSampler2(&self, pdesc: *const D3D12_SAMPLER_DESC2, destdescriptor: &D3D12_CPU_DESCRIPTOR_HANDLE) {
        Device::CreateSampler2(self, pdesc, destdescriptor)
    }
}

impl ID3D12Device12_Impl for Device_Impl {
    fn GetResourceAllocationInfo3(&self, visiblemask: u32, numresourcedescs: u32, presourcedescs: *const D3D12_RESOURCE_DESC1, pnumcastableformats: *const u32, ppcastableformats: *const *const windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT, presourceallocationinfo1: *mut D3D12_RESOURCE_ALLOCATION_INFO1) -> D3D12_RESOURCE_ALLOCATION_INFO {
        Device::GetResourceAllocationInfo3(self, visiblemask, numresourcedescs, presourcedescs, pnumcastableformats, ppcastableformats, presourceallocationinfo1)
    }
}

impl ID3D12Device13_Impl for Device_Impl {
    fn OpenExistingHeapFromAddress1(&self, paddress: *const core::ffi::c_void, size: usize, riid: *const windows_core::GUID, ppvheap: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device13::OpenExistingHeapFromAddress1"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Device14_Impl for Device_Impl {
    fn CreateRootSignatureFromSubobjectInLibrary(&self, nodemask: u32, plibraryblob: *const core::ffi::c_void, bloblengthinbytes: usize, subobjectname: &windows_core::PCWSTR, riid: *const windows_core::GUID, ppvrootsignature: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Device14::CreateRootSignatureFromSubobjectInLibrary"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Object_Impl for Queue_Impl {
    fn GetPrivateData(&self, guid: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn SetPrivateData(&self, guid: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, guid: *const windows_core::GUID, pdata: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetName(&self, name: &windows_core::PCWSTR) -> windows_core::Result<()> {
        Queue::SetName(self, name)
    }
}

impl ID3D12DeviceChild_Impl for Queue_Impl {
    fn GetDevice(&self, riid: *const windows_core::GUID, ppvdevice: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::query(&self.device, riid, ppvdevice)
    }
}

impl ID3D12Pageable_Impl for Queue_Impl {}

impl ID3D12CommandQueue_Impl for Queue_Impl {
    fn UpdateTileMappings(&self, presource: windows_core::Ref<ID3D12Resource>, numresourceregions: u32, presourceregionstartcoordinates: *const D3D12_TILED_RESOURCE_COORDINATE, presourceregionsizes: *const D3D12_TILE_REGION_SIZE, pheap: windows_core::Ref<ID3D12Heap>, numranges: u32, prangeflags: *const D3D12_TILE_RANGE_FLAGS, pheaprangestartoffsets: *const u32, prangetilecounts: *const u32, flags: D3D12_TILE_MAPPING_FLAGS) {
        crate::d3d12::stub::missing("ID3D12CommandQueue::UpdateTileMappings");
    }
    fn CopyTileMappings(&self, pdstresource: windows_core::Ref<ID3D12Resource>, pdstregionstartcoordinate: *const D3D12_TILED_RESOURCE_COORDINATE, psrcresource: windows_core::Ref<ID3D12Resource>, psrcregionstartcoordinate: *const D3D12_TILED_RESOURCE_COORDINATE, pregionsize: *const D3D12_TILE_REGION_SIZE, flags: D3D12_TILE_MAPPING_FLAGS) {
        crate::d3d12::stub::missing("ID3D12CommandQueue::CopyTileMappings");
    }
    fn ExecuteCommandLists(&self, numcommandlists: u32, ppcommandlists: *const Option<ID3D12CommandList>) {
        Queue::ExecuteCommandLists(self, numcommandlists, ppcommandlists)
    }
    fn SetMarker(&self, metadata: u32, pdata: *const core::ffi::c_void, size: u32) {
        crate::d3d12::stub::missing("ID3D12CommandQueue::SetMarker");
    }
    fn BeginEvent(&self, metadata: u32, pdata: *const core::ffi::c_void, size: u32) {
        crate::d3d12::stub::missing("ID3D12CommandQueue::BeginEvent");
    }
    fn EndEvent(&self) {
        crate::d3d12::stub::missing("ID3D12CommandQueue::EndEvent");
    }
    fn Signal(&self, pfence: windows_core::Ref<ID3D12Fence>, value: u64) -> windows_core::Result<()> {
        Queue::Signal(self, pfence, value)
    }
    fn Wait(&self, pfence: windows_core::Ref<ID3D12Fence>, value: u64) -> windows_core::Result<()> {
        Queue::Wait(self, pfence, value)
    }
    fn GetTimestampFrequency(&self) -> windows_core::Result<u64> {
        Queue::GetTimestampFrequency(self)
    }
    fn GetClockCalibration(&self, pgputimestamp: *mut u64, pcputimestamp: *mut u64) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12CommandQueue::GetClockCalibration"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetDesc(&self) -> D3D12_COMMAND_QUEUE_DESC {
        Queue::GetDesc(self)
    }
}

impl ID3D12Object_Impl for Fence_Impl {
    fn GetPrivateData(&self, guid: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn SetPrivateData(&self, guid: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, guid: *const windows_core::GUID, pdata: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetName(&self, name: &windows_core::PCWSTR) -> windows_core::Result<()> {
        Fence::SetName(self, name)
    }
}

impl ID3D12DeviceChild_Impl for Fence_Impl {
    fn GetDevice(&self, riid: *const windows_core::GUID, ppvdevice: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::query(&self.device, riid, ppvdevice)
    }
}

impl ID3D12Pageable_Impl for Fence_Impl {}

impl ID3D12Fence_Impl for Fence_Impl {
    fn GetCompletedValue(&self) -> u64 {
        Fence::GetCompletedValue(self)
    }
    fn SetEventOnCompletion(&self, value: u64, hevent: windows::Win32::Foundation::HANDLE) -> windows_core::Result<()> {
        Fence::SetEventOnCompletion(self, value, hevent)
    }
    fn Signal(&self, value: u64) -> windows_core::Result<()> {
        Fence::Signal(self, value)
    }
}

impl ID3D12Fence1_Impl for Fence_Impl {
    fn GetCreationFlags(&self) -> D3D12_FENCE_FLAGS {
        Fence::GetCreationFlags(self)
    }
}

impl ID3D12Object_Impl for Allocator_Impl {
    fn GetPrivateData(&self, guid: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn SetPrivateData(&self, guid: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, guid: *const windows_core::GUID, pdata: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetName(&self, name: &windows_core::PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }
}

impl ID3D12DeviceChild_Impl for Allocator_Impl {
    fn GetDevice(&self, riid: *const windows_core::GUID, ppvdevice: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::query(&self.device, riid, ppvdevice)
    }
}

impl ID3D12Pageable_Impl for Allocator_Impl {}

impl ID3D12CommandAllocator_Impl for Allocator_Impl {
    fn Reset(&self) -> windows_core::Result<()> {
        Allocator::Reset(self)
    }
}

impl ID3D12Object_Impl for CommandList_Impl {
    fn GetPrivateData(&self, guid: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn SetPrivateData(&self, guid: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, guid: *const windows_core::GUID, pdata: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetName(&self, name: &windows_core::PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }
}

impl ID3D12DeviceChild_Impl for CommandList_Impl {
    fn GetDevice(&self, riid: *const windows_core::GUID, ppvdevice: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::query(&self.device, riid, ppvdevice)
    }
}

impl ID3D12CommandList_Impl for CommandList_Impl {
    fn GetType(&self) -> D3D12_COMMAND_LIST_TYPE {
        CommandList::GetType(self)
    }
}

impl ID3D12GraphicsCommandList_Impl for CommandList_Impl {
    fn Close(&self) -> windows_core::Result<()> {
        CommandList::Close(self)
    }
    fn Reset(&self, pallocator: windows_core::Ref<ID3D12CommandAllocator>, pinitialstate: windows_core::Ref<ID3D12PipelineState>) -> windows_core::Result<()> {
        CommandList::Reset(self, pallocator, pinitialstate)
    }
    fn ClearState(&self, ppipelinestate: windows_core::Ref<ID3D12PipelineState>) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::ClearState");
    }
    fn DrawInstanced(&self, vertexcountperinstance: u32, instancecount: u32, startvertexlocation: u32, startinstancelocation: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::DrawInstanced");
    }
    fn DrawIndexedInstanced(&self, indexcountperinstance: u32, instancecount: u32, startindexlocation: u32, basevertexlocation: i32, startinstancelocation: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::DrawIndexedInstanced");
    }
    fn Dispatch(&self, threadgroupcountx: u32, threadgroupcounty: u32, threadgroupcountz: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::Dispatch");
    }
    fn CopyBufferRegion(&self, pdstbuffer: windows_core::Ref<ID3D12Resource>, dstoffset: u64, psrcbuffer: windows_core::Ref<ID3D12Resource>, srcoffset: u64, numbytes: u64) {
        CommandList::CopyBufferRegion(self, pdstbuffer, dstoffset, psrcbuffer, srcoffset, numbytes)
    }
    fn CopyTextureRegion(&self, pdst: *const D3D12_TEXTURE_COPY_LOCATION, dstx: u32, dsty: u32, dstz: u32, psrc: *const D3D12_TEXTURE_COPY_LOCATION, psrcbox: *const D3D12_BOX) {
        CommandList::CopyTextureRegion(self, pdst, dstx, dsty, dstz, psrc, psrcbox)
    }
    fn CopyResource(&self, pdstresource: windows_core::Ref<ID3D12Resource>, psrcresource: windows_core::Ref<ID3D12Resource>) {
        CommandList::CopyResource(self, pdstresource, psrcresource)
    }
    fn CopyTiles(&self, ptiledresource: windows_core::Ref<ID3D12Resource>, ptileregionstartcoordinate: *const D3D12_TILED_RESOURCE_COORDINATE, ptileregionsize: *const D3D12_TILE_REGION_SIZE, pbuffer: windows_core::Ref<ID3D12Resource>, bufferstartoffsetinbytes: u64, flags: D3D12_TILE_COPY_FLAGS) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::CopyTiles");
    }
    fn ResolveSubresource(&self, pdstresource: windows_core::Ref<ID3D12Resource>, dstsubresource: u32, psrcresource: windows_core::Ref<ID3D12Resource>, srcsubresource: u32, format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::ResolveSubresource");
    }
    fn IASetPrimitiveTopology(&self, primitivetopology: windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::IASetPrimitiveTopology");
    }
    fn RSSetViewports(&self, numviewports: u32, pviewports: *const D3D12_VIEWPORT) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::RSSetViewports");
    }
    fn RSSetScissorRects(&self, numrects: u32, prects: *const windows::Win32::Foundation::RECT) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::RSSetScissorRects");
    }
    fn OMSetBlendFactor(&self, blendfactor: *const f32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::OMSetBlendFactor");
    }
    fn OMSetStencilRef(&self, stencilref: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::OMSetStencilRef");
    }
    fn SetPipelineState(&self, ppipelinestate: windows_core::Ref<ID3D12PipelineState>) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetPipelineState");
    }
    fn ResourceBarrier(&self, numbarriers: u32, pbarriers: *const D3D12_RESOURCE_BARRIER) {
        CommandList::ResourceBarrier(self, numbarriers, pbarriers)
    }
    fn ExecuteBundle(&self, pcommandlist: windows_core::Ref<ID3D12GraphicsCommandList>) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::ExecuteBundle");
    }
    fn SetDescriptorHeaps(&self, numdescriptorheaps: u32, ppdescriptorheaps: *const Option<ID3D12DescriptorHeap>) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetDescriptorHeaps");
    }
    fn SetComputeRootSignature(&self, prootsignature: windows_core::Ref<ID3D12RootSignature>) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetComputeRootSignature");
    }
    fn SetGraphicsRootSignature(&self, prootsignature: windows_core::Ref<ID3D12RootSignature>) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetGraphicsRootSignature");
    }
    fn SetComputeRootDescriptorTable(&self, rootparameterindex: u32, basedescriptor: &D3D12_GPU_DESCRIPTOR_HANDLE) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetComputeRootDescriptorTable");
    }
    fn SetGraphicsRootDescriptorTable(&self, rootparameterindex: u32, basedescriptor: &D3D12_GPU_DESCRIPTOR_HANDLE) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetGraphicsRootDescriptorTable");
    }
    fn SetComputeRoot32BitConstant(&self, rootparameterindex: u32, srcdata: u32, destoffsetin32bitvalues: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetComputeRoot32BitConstant");
    }
    fn SetGraphicsRoot32BitConstant(&self, rootparameterindex: u32, srcdata: u32, destoffsetin32bitvalues: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetGraphicsRoot32BitConstant");
    }
    fn SetComputeRoot32BitConstants(&self, rootparameterindex: u32, num32bitvaluestoset: u32, psrcdata: *const core::ffi::c_void, destoffsetin32bitvalues: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetComputeRoot32BitConstants");
    }
    fn SetGraphicsRoot32BitConstants(&self, rootparameterindex: u32, num32bitvaluestoset: u32, psrcdata: *const core::ffi::c_void, destoffsetin32bitvalues: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetGraphicsRoot32BitConstants");
    }
    fn SetComputeRootConstantBufferView(&self, rootparameterindex: u32, bufferlocation: u64) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetComputeRootConstantBufferView");
    }
    fn SetGraphicsRootConstantBufferView(&self, rootparameterindex: u32, bufferlocation: u64) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetGraphicsRootConstantBufferView");
    }
    fn SetComputeRootShaderResourceView(&self, rootparameterindex: u32, bufferlocation: u64) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetComputeRootShaderResourceView");
    }
    fn SetGraphicsRootShaderResourceView(&self, rootparameterindex: u32, bufferlocation: u64) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetGraphicsRootShaderResourceView");
    }
    fn SetComputeRootUnorderedAccessView(&self, rootparameterindex: u32, bufferlocation: u64) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetComputeRootUnorderedAccessView");
    }
    fn SetGraphicsRootUnorderedAccessView(&self, rootparameterindex: u32, bufferlocation: u64) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetGraphicsRootUnorderedAccessView");
    }
    fn IASetIndexBuffer(&self, pview: *const D3D12_INDEX_BUFFER_VIEW) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::IASetIndexBuffer");
    }
    fn IASetVertexBuffers(&self, startslot: u32, numviews: u32, pviews: *const D3D12_VERTEX_BUFFER_VIEW) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::IASetVertexBuffers");
    }
    fn SOSetTargets(&self, startslot: u32, numviews: u32, pviews: *const D3D12_STREAM_OUTPUT_BUFFER_VIEW) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SOSetTargets");
    }
    fn OMSetRenderTargets(&self, numrendertargetdescriptors: u32, prendertargetdescriptors: *const D3D12_CPU_DESCRIPTOR_HANDLE, rtssinglehandletodescriptorrange: windows_core::BOOL, pdepthstencildescriptor: *const D3D12_CPU_DESCRIPTOR_HANDLE) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::OMSetRenderTargets");
    }
    fn ClearDepthStencilView(&self, depthstencilview: &D3D12_CPU_DESCRIPTOR_HANDLE, clearflags: D3D12_CLEAR_FLAGS, depth: f32, stencil: u8, numrects: u32, prects: *const windows::Win32::Foundation::RECT) {
        CommandList::ClearDepthStencilView(self, depthstencilview, clearflags, depth, stencil, numrects, prects)
    }
    fn ClearRenderTargetView(&self, rendertargetview: &D3D12_CPU_DESCRIPTOR_HANDLE, colorrgba: *const f32, numrects: u32, prects: *const windows::Win32::Foundation::RECT) {
        CommandList::ClearRenderTargetView(self, rendertargetview, colorrgba, numrects, prects)
    }
    fn ClearUnorderedAccessViewUint(&self, viewgpuhandleincurrentheap: &D3D12_GPU_DESCRIPTOR_HANDLE, viewcpuhandle: &D3D12_CPU_DESCRIPTOR_HANDLE, presource: windows_core::Ref<ID3D12Resource>, values: *const u32, numrects: u32, prects: *const windows::Win32::Foundation::RECT) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::ClearUnorderedAccessViewUint");
    }
    fn ClearUnorderedAccessViewFloat(&self, viewgpuhandleincurrentheap: &D3D12_GPU_DESCRIPTOR_HANDLE, viewcpuhandle: &D3D12_CPU_DESCRIPTOR_HANDLE, presource: windows_core::Ref<ID3D12Resource>, values: *const f32, numrects: u32, prects: *const windows::Win32::Foundation::RECT) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::ClearUnorderedAccessViewFloat");
    }
    fn DiscardResource(&self, presource: windows_core::Ref<ID3D12Resource>, pregion: *const D3D12_DISCARD_REGION) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::DiscardResource");
    }
    fn BeginQuery(&self, pqueryheap: windows_core::Ref<ID3D12QueryHeap>, r#type: D3D12_QUERY_TYPE, index: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::BeginQuery");
    }
    fn EndQuery(&self, pqueryheap: windows_core::Ref<ID3D12QueryHeap>, r#type: D3D12_QUERY_TYPE, index: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::EndQuery");
    }
    fn ResolveQueryData(&self, pqueryheap: windows_core::Ref<ID3D12QueryHeap>, r#type: D3D12_QUERY_TYPE, startindex: u32, numqueries: u32, pdestinationbuffer: windows_core::Ref<ID3D12Resource>, aligneddestinationbufferoffset: u64) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::ResolveQueryData");
    }
    fn SetPredication(&self, pbuffer: windows_core::Ref<ID3D12Resource>, alignedbufferoffset: u64, operation: D3D12_PREDICATION_OP) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetPredication");
    }
    fn SetMarker(&self, metadata: u32, pdata: *const core::ffi::c_void, size: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::SetMarker");
    }
    fn BeginEvent(&self, metadata: u32, pdata: *const core::ffi::c_void, size: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::BeginEvent");
    }
    fn EndEvent(&self) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::EndEvent");
    }
    fn ExecuteIndirect(&self, pcommandsignature: windows_core::Ref<ID3D12CommandSignature>, maxcommandcount: u32, pargumentbuffer: windows_core::Ref<ID3D12Resource>, argumentbufferoffset: u64, pcountbuffer: windows_core::Ref<ID3D12Resource>, countbufferoffset: u64) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList::ExecuteIndirect");
    }
}

impl ID3D12GraphicsCommandList1_Impl for CommandList_Impl {
    fn AtomicCopyBufferUINT(&self, pdstbuffer: windows_core::Ref<ID3D12Resource>, dstoffset: u64, psrcbuffer: windows_core::Ref<ID3D12Resource>, srcoffset: u64, dependencies: u32, ppdependentresources: *const Option<ID3D12Resource>, pdependentsubresourceranges: *const D3D12_SUBRESOURCE_RANGE_UINT64) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList1::AtomicCopyBufferUINT");
    }
    fn AtomicCopyBufferUINT64(&self, pdstbuffer: windows_core::Ref<ID3D12Resource>, dstoffset: u64, psrcbuffer: windows_core::Ref<ID3D12Resource>, srcoffset: u64, dependencies: u32, ppdependentresources: *const Option<ID3D12Resource>, pdependentsubresourceranges: *const D3D12_SUBRESOURCE_RANGE_UINT64) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList1::AtomicCopyBufferUINT64");
    }
    fn OMSetDepthBounds(&self, min: f32, max: f32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList1::OMSetDepthBounds");
    }
    fn SetSamplePositions(&self, numsamplesperpixel: u32, numpixels: u32, psamplepositions: *const D3D12_SAMPLE_POSITION) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList1::SetSamplePositions");
    }
    fn ResolveSubresourceRegion(&self, pdstresource: windows_core::Ref<ID3D12Resource>, dstsubresource: u32, dstx: u32, dsty: u32, psrcresource: windows_core::Ref<ID3D12Resource>, srcsubresource: u32, psrcrect: *const windows::Win32::Foundation::RECT, format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT, resolvemode: D3D12_RESOLVE_MODE) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList1::ResolveSubresourceRegion");
    }
    fn SetViewInstanceMask(&self, mask: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList1::SetViewInstanceMask");
    }
}

impl ID3D12GraphicsCommandList2_Impl for CommandList_Impl {
    fn WriteBufferImmediate(&self, count: u32, pparams: *const D3D12_WRITEBUFFERIMMEDIATE_PARAMETER, pmodes: *const D3D12_WRITEBUFFERIMMEDIATE_MODE) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList2::WriteBufferImmediate");
    }
}

impl ID3D12GraphicsCommandList3_Impl for CommandList_Impl {
    fn SetProtectedResourceSession(&self, pprotectedresourcesession: windows_core::Ref<ID3D12ProtectedResourceSession>) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList3::SetProtectedResourceSession");
    }
}

impl ID3D12GraphicsCommandList4_Impl for CommandList_Impl {
    fn BeginRenderPass(&self, numrendertargets: u32, prendertargets: *const D3D12_RENDER_PASS_RENDER_TARGET_DESC, pdepthstencil: *const D3D12_RENDER_PASS_DEPTH_STENCIL_DESC, flags: D3D12_RENDER_PASS_FLAGS) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList4::BeginRenderPass");
    }
    fn EndRenderPass(&self) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList4::EndRenderPass");
    }
    fn InitializeMetaCommand(&self, pmetacommand: windows_core::Ref<ID3D12MetaCommand>, pinitializationparametersdata: *const core::ffi::c_void, initializationparametersdatasizeinbytes: usize) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList4::InitializeMetaCommand");
    }
    fn ExecuteMetaCommand(&self, pmetacommand: windows_core::Ref<ID3D12MetaCommand>, pexecutionparametersdata: *const core::ffi::c_void, executionparametersdatasizeinbytes: usize) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList4::ExecuteMetaCommand");
    }
    fn BuildRaytracingAccelerationStructure(&self, pdesc: *const D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, numpostbuildinfodescs: u32, ppostbuildinfodescs: *const D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList4::BuildRaytracingAccelerationStructure");
    }
    fn EmitRaytracingAccelerationStructurePostbuildInfo(&self, pdesc: *const D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC, numsourceaccelerationstructures: u32, psourceaccelerationstructuredata: *const u64) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList4::EmitRaytracingAccelerationStructurePostbuildInfo");
    }
    fn CopyRaytracingAccelerationStructure(&self, destaccelerationstructuredata: u64, sourceaccelerationstructuredata: u64, mode: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList4::CopyRaytracingAccelerationStructure");
    }
    fn SetPipelineState1(&self, pstateobject: windows_core::Ref<ID3D12StateObject>) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList4::SetPipelineState1");
    }
    fn DispatchRays(&self, pdesc: *const D3D12_DISPATCH_RAYS_DESC) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList4::DispatchRays");
    }
}

impl ID3D12GraphicsCommandList5_Impl for CommandList_Impl {
    fn RSSetShadingRate(&self, baseshadingrate: D3D12_SHADING_RATE, combiners: *const D3D12_SHADING_RATE_COMBINER) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList5::RSSetShadingRate");
    }
    fn RSSetShadingRateImage(&self, shadingrateimage: windows_core::Ref<ID3D12Resource>) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList5::RSSetShadingRateImage");
    }
}

impl ID3D12GraphicsCommandList6_Impl for CommandList_Impl {
    fn DispatchMesh(&self, threadgroupcountx: u32, threadgroupcounty: u32, threadgroupcountz: u32) {
        crate::d3d12::stub::missing("ID3D12GraphicsCommandList6::DispatchMesh");
    }
}

impl ID3D12GraphicsCommandList7_Impl for CommandList_Impl {
    fn Barrier(&self, numbarriergroups: u32, pbarriergroups: *const D3D12_BARRIER_GROUP) {
        CommandList::Barrier(self, numbarriergroups, pbarriergroups)
    }
}

impl ID3D12Object_Impl for DescriptorHeap_Impl {
    fn GetPrivateData(&self, guid: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn SetPrivateData(&self, guid: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, guid: *const windows_core::GUID, pdata: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetName(&self, name: &windows_core::PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }
}

impl ID3D12DeviceChild_Impl for DescriptorHeap_Impl {
    fn GetDevice(&self, riid: *const windows_core::GUID, ppvdevice: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::query(&self.device, riid, ppvdevice)
    }
}

impl ID3D12Pageable_Impl for DescriptorHeap_Impl {}

impl ID3D12DescriptorHeap_Impl for DescriptorHeap_Impl {
    fn GetDesc(&self) -> D3D12_DESCRIPTOR_HEAP_DESC {
        DescriptorHeap::GetDesc(self)
    }
    fn GetCPUDescriptorHandleForHeapStart(&self) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        DescriptorHeap::GetCPUDescriptorHandleForHeapStart(self)
    }
    fn GetGPUDescriptorHandleForHeapStart(&self) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        DescriptorHeap::GetGPUDescriptorHandleForHeapStart(self)
    }
}

impl ID3D12Object_Impl for Resource_Impl {
    fn GetPrivateData(&self, guid: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn SetPrivateData(&self, guid: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, guid: *const windows_core::GUID, pdata: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetName(&self, name: &windows_core::PCWSTR) -> windows_core::Result<()> {
        Resource::SetName(self, name)
    }
}

impl ID3D12DeviceChild_Impl for Resource_Impl {
    fn GetDevice(&self, riid: *const windows_core::GUID, ppvdevice: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::query(&self.device, riid, ppvdevice)
    }
}

impl ID3D12Pageable_Impl for Resource_Impl {}

impl ID3D12Resource_Impl for Resource_Impl {
    fn Map(&self, subresource: u32, preadrange: *const D3D12_RANGE, ppdata: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        Resource::Map(self, subresource, preadrange, ppdata)
    }
    fn Unmap(&self, subresource: u32, pwrittenrange: *const D3D12_RANGE) {
        Resource::Unmap(self, subresource, pwrittenrange)
    }
    fn GetDesc(&self) -> D3D12_RESOURCE_DESC {
        Resource::GetDesc(self)
    }
    fn GetGPUVirtualAddress(&self) -> u64 {
        Resource::GetGPUVirtualAddress(self)
    }
    fn WriteToSubresource(&self, dstsubresource: u32, pdstbox: *const D3D12_BOX, psrcdata: *const core::ffi::c_void, srcrowpitch: u32, srcdepthpitch: u32) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Resource::WriteToSubresource"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn ReadFromSubresource(&self, pdstdata: *mut core::ffi::c_void, dstrowpitch: u32, dstdepthpitch: u32, srcsubresource: u32, psrcbox: *const D3D12_BOX) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Resource::ReadFromSubresource"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
    fn GetHeapProperties(&self, pheapproperties: *mut D3D12_HEAP_PROPERTIES, pheapflags: *mut D3D12_HEAP_FLAGS) -> windows_core::Result<()> {
        Resource::GetHeapProperties(self, pheapproperties, pheapflags)
    }
}

impl ID3D12Resource1_Impl for Resource_Impl {
    fn GetProtectedResourceSession(&self, riid: *const windows_core::GUID, ppprotectedsession: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Resource1::GetProtectedResourceSession"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Resource2_Impl for Resource_Impl {
    fn GetDesc1(&self) -> D3D12_RESOURCE_DESC1 {
        Resource::GetDesc1(self)
    }
}

impl ID3D12Object_Impl for Heap_Impl {
    fn GetPrivateData(&self, guid: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn SetPrivateData(&self, guid: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, guid: *const windows_core::GUID, pdata: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetName(&self, name: &windows_core::PCWSTR) -> windows_core::Result<()> {
        Heap::SetName(self, name)
    }
}

impl ID3D12DeviceChild_Impl for Heap_Impl {
    fn GetDevice(&self, riid: *const windows_core::GUID, ppvdevice: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::query(&self.device, riid, ppvdevice)
    }
}

impl ID3D12Pageable_Impl for Heap_Impl {}

impl ID3D12Heap_Impl for Heap_Impl {
    fn GetDesc(&self) -> D3D12_HEAP_DESC {
        Heap::GetDesc(self)
    }
}

impl ID3D12Heap1_Impl for Heap_Impl {
    fn GetProtectedResourceSession(&self, riid: *const windows_core::GUID, ppprotectedsession: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::stub::missing("ID3D12Heap1::GetProtectedResourceSession"); Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

impl ID3D12Object_Impl for RootSignature_Impl {
    fn GetPrivateData(&self, guid: *const windows_core::GUID, pdatasize: *mut u32, pdata: *mut core::ffi::c_void) -> windows_core::Result<()> {
        Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())
    }
    fn SetPrivateData(&self, guid: *const windows_core::GUID, datasize: u32, pdata: *const core::ffi::c_void) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetPrivateDataInterface(&self, guid: *const windows_core::GUID, pdata: windows_core::Ref<windows_core::IUnknown>) -> windows_core::Result<()> {
        Ok(())
    }
    fn SetName(&self, name: &windows_core::PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }
}

impl ID3D12DeviceChild_Impl for RootSignature_Impl {
    fn GetDevice(&self, riid: *const windows_core::GUID, ppvdevice: *mut *mut core::ffi::c_void) -> windows_core::Result<()> {
        crate::d3d12::query(&self.device, riid, ppvdevice)
    }
}

impl ID3D12RootSignature_Impl for RootSignature_Impl {}

/// Each object's methods: (struct, written or answered, not written yet), for the docs and the log.
pub(crate) const COUNTS: &[(&str, usize, usize)] = &[
    ("Factory", 15, 12),
    ("Adapter", 10, 6),
    ("SwapChain", 20, 18),
    ("Device", 40, 40),
    ("Queue", 10, 6),
    ("Fence", 9, 0),
    ("Allocator", 6, 0),
    ("CommandList", 15, 63),
    ("DescriptorHeap", 8, 0),
    ("Resource", 11, 3),
    ("Heap", 6, 1),
    ("RootSignature", 5, 0),
];
