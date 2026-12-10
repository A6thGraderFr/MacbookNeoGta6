//! Milestone 2's goal, seen: a frame cleared to a colour and shown.
//!
//! Makes the game window as `mac-loader-gpu` does (on a thread of its own,
//! while the main thread runs AppKit), then goes through D3D12 and DXGI
//! exactly as the GPU layer does, all of it answered by the Metal backend:
//! `D3D12CreateDevice`, a direct queue, `CreateDXGIFactory2`, a swap chain
//! for the window, a render target view of each back buffer, and per frame
//! an allocator's list that clears the back buffer, run on the queue, then
//! `Present` and a fence. The colour cycles for two seconds
//! (`MAC_LOADER_CLEAR_SECONDS` for longer), the buffers are resized once
//! half way, and it prints how many frames were shown.
//!
//! ```text
//! cargo run -p mac-loader-metal --target x86_64-apple-darwin --example clear
//! ```
//!
//! Off the Mac there is no Metal, which is what it prints.

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;
    use std::time::Instant;

    use mac_loader_win32::window::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, Msg, PeekMessageW, RegisterClassExW,
    };
    use windows::Win32::Foundation::{HANDLE, HWND};
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows_core::Interface;

    unsafe extern "win64" fn procedure(hwnd: usize, message: u32, wparam: usize, lparam: isize) -> isize {
        DefWindowProcW(hwnd as *mut c_void, message, wparam, lparam)
    }

    /// Windows' `WNDCLASSEXW`.
    #[repr(C)]
    struct Class {
        size: u32,
        style: u32,
        procedure: usize,
        extra: [i32; 2],
        instance: usize,
        icon: usize,
        cursor: usize,
        background: usize,
        menu: *const u16,
        name: *const u16,
        small_icon: usize,
    }

    fn window() -> Result<HWND, String> {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (name, title) = (wide("mac-loader-clear"), wide("Mac-Loader: D3D12 over Metal"));
        let class = Class {
            size: size_of::<Class>() as u32,
            style: 0,
            procedure: procedure as *const () as usize,
            extra: [0; 2],
            instance: 0,
            icon: 0,
            cursor: 0,
            background: 0,
            menu: std::ptr::null(),
            name: name.as_ptr(),
            small_icon: 0,
        };
        // SAFETY: a live class.
        if unsafe { RegisterClassExW((&raw const class).cast()) } == 0 {
            return Err("RegisterClassExW failed".to_owned());
        }
        const WS_OVERLAPPEDWINDOW_VISIBLE: u32 = 0x10CF_0000;
        const CW_USEDEFAULT: i32 = i32::MIN;
        let null = std::ptr::null_mut();
        // SAFETY: live strings; no parent, menu or creation data.
        let hwnd = unsafe {
            CreateWindowExW(0, name.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW_VISIBLE, CW_USEDEFAULT, CW_USEDEFAULT, 1280, 720, null, null, null, null)
        };
        if hwnd.is_null() { Err("CreateWindowExW made no window".to_owned()) } else { Ok(HWND(hwnd)) }
    }

    fn pump() {
        let mut msg = Msg::default();
        // SAFETY: room for each message, dispatched as taken.
        while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, 1) } != 0 {
            // SAFETY: the message just taken.
            unsafe { DispatchMessageW(&msg) };
        }
    }

    /// A colour that goes round the hues once a second.
    fn colour(t: f32) -> [f32; 4] {
        let h = (t.fract() * 6.0) as u32;
        let f = (t * 6.0).fract();
        let [r, g, b] = match h {
            0 => [1.0, f, 0.0],
            1 => [1.0 - f, 1.0, 0.0],
            2 => [0.0, 1.0, f],
            3 => [0.0, 1.0 - f, 1.0],
            4 => [f, 0.0, 1.0],
            _ => [1.0, 0.0, 1.0 - f],
        };
        [r * 0.8, g * 0.8, b * 0.8, 1.0]
    }

    const BUFFERS: u32 = 3;

    /// What failed, and how.
    fn fail(what: &'static str) -> impl Fn(windows_core::Error) -> String {
        move |e| format!("{what}: {e}")
    }

    /// The render target view of each back buffer, at the start of `heap`.
    ///
    /// # Safety
    /// Plain D3D12 calls on objects of the caller's.
    unsafe fn views(device: &ID3D12Device, heap: &ID3D12DescriptorHeap, chain: &IDXGISwapChain3) -> windows_core::Result<Vec<D3D12_CPU_DESCRIPTOR_HANDLE>> {
        // SAFETY: the caller's.
        unsafe {
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
            let start = heap.GetCPUDescriptorHandleForHeapStart();
            (0..BUFFERS)
                .map(|i| {
                    let handle = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start.ptr + i as usize * step };
                    let buffer: ID3D12Resource = chain.GetBuffer(i)?;
                    device.CreateRenderTargetView(&buffer, None, handle);
                    Ok(handle)
                })
                .collect()
        }
    }

    pub fn clear() -> Result<(), String> {
        let hwnd = window()?;
        // SAFETY: the D3D12 and DXGI calls of a program that draws, on objects made here.
        unsafe {
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).map_err(fail("D3D12CreateDevice"))?;
            let device = device.ok_or("no device")?;
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .map_err(fail("CreateCommandQueue"))?;
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).map_err(fail("CreateDXGIFactory2"))?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: BUFFERS,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                ..Default::default()
            };
            let chain: IDXGISwapChain3 = factory
                .CreateSwapChainForHwnd(&queue, hwnd, &desc, None, None)
                .map_err(fail("CreateSwapChainForHwnd"))?
                .cast()
                .map_err(fail("IDXGISwapChain3"))?;
            let made = chain.GetDesc1().map_err(fail("GetDesc1"))?;
            println!("clear: swap chain {}x{}, {} buffers", made.Width, made.Height, made.BufferCount);
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                    NumDescriptors: BUFFERS,
                    ..Default::default()
                })
                .map_err(fail("CreateDescriptorHeap"))?;
            let mut views = views(&device, &heap, &chain).map_err(fail("GetBuffer"))?;
            let allocator: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(fail("CreateCommandAllocator"))?;
            let list: ID3D12GraphicsCommandList = device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
                .map_err(fail("CreateCommandList"))?;
            list.Close().map_err(fail("Close"))?;
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(fail("CreateFence"))?;

            let seconds = std::env::var("MAC_LOADER_CLEAR_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(2.0f64);
            let start = Instant::now();
            let (mut frames, mut resized) = (0u64, false);
            while start.elapsed().as_secs_f64() < seconds {
                pump();
                if !resized && start.elapsed().as_secs_f64() > seconds / 2.0 {
                    // Everything in flight done, then smaller buffers.
                    fence.SetEventOnCompletion(frames, HANDLE::default()).map_err(fail("SetEventOnCompletion"))?;
                    views.clear();
                    chain.ResizeBuffers(0, made.Width / 2, made.Height / 2, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0)).map_err(fail("ResizeBuffers"))?;
                    views = self::views(&device, &heap, &chain).map_err(fail("GetBuffer after ResizeBuffers"))?;
                    let now = chain.GetDesc1().map_err(fail("GetDesc1"))?;
                    println!("clear: resized to {}x{}", now.Width, now.Height);
                    resized = true;
                }
                let index = chain.GetCurrentBackBufferIndex() as usize;
                list.Reset(&allocator, None).map_err(fail("Reset"))?;
                list.ClearRenderTargetView(views[index], &colour(start.elapsed().as_secs_f32()), None);
                list.Close().map_err(fail("Close"))?;
                queue.ExecuteCommandLists(&[Some(list.cast().map_err(fail("ID3D12CommandList"))?)]);
                chain.Present(1, DXGI_PRESENT(0)).ok().map_err(fail("Present"))?;
                frames += 1;
                queue.Signal(&fence, frames).map_err(fail("Signal"))?;
                // One frame ahead at most.
                fence.SetEventOnCompletion(frames.saturating_sub(1), HANDLE::default()).map_err(fail("SetEventOnCompletion"))?;
            }
            fence.SetEventOnCompletion(frames, HANDLE::default()).map_err(fail("SetEventOnCompletion"))?;
            let (shown, dropped) = mac_loader_metal::d3d12::presents();
            let fps = frames as f64 / start.elapsed().as_secs_f64();
            println!("clear: {frames} frames in {:.1} s ({fps:.0} a second): {shown} shown, {dropped} dropped", start.elapsed().as_secs_f64());
            if fence.GetCompletedValue() != frames {
                return Err(format!("the fence is at {}, not {frames}", fence.GetCompletedValue()));
            }
            if shown == 0 {
                return Err("no frame was shown (the layer gave no drawable)".to_owned());
            }
        }
        Ok(())
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    {
        mac_loader_win32::init();
        if mac_loader_metal::d3d12::gpu().is_none() {
            println!("clear: Metal found no GPU here");
            std::process::exit(1);
        }
        assert!(mac_loader_metal::install(), "the Metal backend");
        let worker = std::thread::Builder::new().name("mac-loader-clear".to_owned()).spawn(mac::clear).expect("a thread");
        mac_loader_win32::window::run_main_loop(&|| worker.is_finished());
        match worker.join() {
            Ok(Ok(())) => println!("clear: ok"),
            Ok(Err(why)) => {
                eprintln!("clear: {why}");
                std::process::exit(1);
            }
            Err(_) => {
                eprintln!("clear: the drawing thread panicked");
                std::process::exit(1);
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    println!("clear: the Metal backend is macOS only (installed: {})", mac_loader_metal::install());
}
