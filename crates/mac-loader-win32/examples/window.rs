//! Makes the game window the way `mac-loader-gpu` does (`RegisterClassExW`,
//! `CreateWindowExW` and a message loop on a thread of its own) while the
//! main thread runs AppKit, as `mac-loader run` does; keeps it up for a
//! second (`MAC_LOADER_WINDOW_SECONDS` for longer) and prints the messages
//! its procedure got.
//!
//! On a Mac: a 1280 by 720 window with a Metal layer. Off the Mac no window
//! can be made, which is what it prints.
//!
//! ```text
//! cargo run -p mac-loader-win32 --target x86_64-apple-darwin --example window
//! ```

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use mac_loader_win32::window::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, Msg, PeekMessageW, PostMessageW,
    RegisterClassExW, WM_ACTIVATE, WM_KEYDOWN, WM_SIZE,
};

const WM_USER: u32 = 0x0400;

/// Messages the procedure got: any, `WM_SIZE`, our own.
static SEEN: AtomicU32 = AtomicU32::new(0);
static SIZES: AtomicU32 = AtomicU32::new(0);
static OURS: AtomicU32 = AtomicU32::new(0);

unsafe extern "win64" fn procedure(hwnd: usize, message: u32, wparam: usize, lparam: isize) -> isize {
    SEEN.fetch_add(1, Ordering::Relaxed);
    match message {
        WM_SIZE => {
            SIZES.fetch_add(1, Ordering::Relaxed);
            println!("window: WM_SIZE {}x{}", lparam & 0xFFFF, (lparam >> 16) & 0xFFFF);
        }
        WM_ACTIVATE => println!("window: WM_ACTIVATE {}", wparam & 0xFFFF),
        WM_KEYDOWN => println!("window: WM_KEYDOWN {wparam:#04x}"),
        m if m == WM_USER + 1 => {
            OURS.fetch_add(1, Ordering::Relaxed);
        }
        _ => {}
    }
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

fn make_and_pump() -> Result<(), String> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (name, title) = (wide("mac-loader-example"), wide("Mac-Loader: the game window"));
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
    if hwnd.is_null() {
        return Err("CreateWindowExW made no window".to_owned());
    }
    let mut rect = [0i32; 4];
    // SAFETY: room for the rectangle.
    unsafe { GetClientRect(hwnd, &mut rect) };
    println!("window: {hwnd:?}, client area {}x{} pixels", rect[2], rect[3]);
    #[cfg(target_os = "macos")]
    println!("window: CAMetalLayer at {:#x}", mac_loader_win32::window::metal_layer(hwnd as usize).unwrap_or(0));
    PostMessageW(hwnd, WM_USER + 1, 0, 0);
    let seconds = std::env::var("MAC_LOADER_WINDOW_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0f64);
    let until = Instant::now() + Duration::from_secs_f64(seconds);
    let mut msg = Msg::default();
    while Instant::now() < until {
        // SAFETY: room for each message, dispatched as taken.
        while unsafe { PeekMessageW(&mut msg, null, 0, 0, 1) } != 0 {
            // SAFETY: the message just taken.
            unsafe { DispatchMessageW(&msg) };
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let (seen, sizes, ours) = (SEEN.load(Ordering::Relaxed), SIZES.load(Ordering::Relaxed), OURS.load(Ordering::Relaxed));
    println!("window: {seen} messages ({sizes} WM_SIZE, {ours} posted by us)");
    if sizes == 0 || ours != 1 {
        return Err("the window's messages did not reach its procedure".to_owned());
    }
    Ok(())
}

fn main() {
    mac_loader_win32::init();
    let worker = std::thread::Builder::new().name("mac-loader-window".to_owned()).spawn(make_and_pump).expect("a thread");
    mac_loader_win32::window::run_main_loop(&|| worker.is_finished());
    match worker.join() {
        Ok(Ok(())) => println!("window: ok"),
        Ok(Err(why)) if cfg!(target_os = "macos") => {
            eprintln!("window: {why}");
            std::process::exit(1);
        }
        Ok(Err(why)) => println!("window: {why} (expected off the Mac)"),
        Err(_) => {
            eprintln!("window: the window's thread panicked");
            std::process::exit(1);
        }
    }
}
