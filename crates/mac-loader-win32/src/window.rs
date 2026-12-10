//! Windows' windows, for Mac-Loader's own code: the game window `mac-loader-gpu`
//! makes (`host.rs`: `RegisterClassExW`, `CreateWindowExW` and a
//! `GetMessageW`/`DispatchMessageW` loop on a thread of its own) becomes a
//! real macOS window ([`appkit`]).
//!
//! A window here is an HWND with its class's window procedure, the Windows
//! thread that made it (whose message queue gets its messages) and its
//! client size in pixels. On macOS each is an `NSWindow` whose content view
//! is backed by a `CAMetalLayer`, the surface the Metal swap chain will
//! present to. AppKit runs on the main thread only, so the main thread runs
//! [`run_main_loop`] while the title runs (`apps/mac-loader/src/run.rs`): it
//! makes the windows other threads ask for, and turns the Mac's key, mouse,
//! focus, size and close events into the Windows messages a window
//! procedure expects, queued for the window's thread.
//!
//! Off macOS (Linux, for development) no window is made: `CreateWindowExW`
//! fails, as the stand-in did.

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};

#[cfg(target_os = "macos")]
mod appkit;

pub const WM_NULL: u32 = 0x0000;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_ACTIVATE: u32 = 0x0006;
pub const WM_SETFOCUS: u32 = 0x0007;
pub const WM_KILLFOCUS: u32 = 0x0008;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_QUIT: u32 = 0x0012;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_SYSKEYUP: u32 = 0x0105;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_MBUTTONUP: u32 = 0x0208;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_XBUTTONDOWN: u32 = 0x020B;
pub const WM_XBUTTONUP: u32 = 0x020C;
pub const WM_SYSCOMMAND: u32 = 0x0112;
/// `WM_SYSCOMMAND`'s close: the close button, Alt+F4 (here also Command+W and Command+Q).
pub const SC_CLOSE: usize = 0xF060;

/// Windows' `MSG`, as `windows-sys` and `windows` lay it out (48 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Msg {
    pub hwnd: usize,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub x: i32,
    pub y: i32,
}

const _: () = assert!(size_of::<Msg>() == 48);

/// A window procedure: Mac-Loader writes them `extern "win64"`.
type Proc = unsafe extern "win64" fn(usize, u32, usize, isize) -> isize;

/// The macOS window behind an HWND (nothing off macOS).
#[cfg(target_os = "macos")]
use appkit::Native;
#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy, Debug)]
struct Native;

struct Window {
    /// The class's window procedure (a [`Proc`]).
    procedure: usize,
    /// The Windows thread that made it: its queue gets the window's messages.
    thread: u32,
    /// The client area, in pixels.
    width: u32,
    height: u32,
    /// The window is the one the keys go to, in the app in front.
    active: bool,
    minimized: bool,
    /// `GWL_STYLE`, `GWL_EXSTYLE` and `GWLP_USERDATA`, kept as given.
    style: isize,
    ex_style: isize,
    user_data: isize,
    /// `SetPropW`'s values, by lower-case name (an atom as `#n`).
    props: HashMap<String, usize>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    native: Native,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

static WINDOWS: LazyLock<Mutex<HashMap<usize, Window>>> = LazyLock::new(Mutex::default);
/// HWNDs handed out: small, 16-aligned values like Windows' own.
static NEXT_HWND: AtomicUsize = AtomicUsize::new(0x0001_0010);
/// Registered classes: lower-case name → window procedure.
static CLASSES: LazyLock<Mutex<HashMap<String, usize>>> = LazyLock::new(Mutex::default);
static NEXT_ATOM: AtomicU16 = AtomicU16::new(0xC000);
/// A window has been made (from then on the keyboard reads the windows' key
/// events, not Quartz: `keyboard`).
static MADE: AtomicBool = AtomicBool::new(false);

/// A thread's message queue.
#[derive(Default)]
struct Queue {
    messages: Mutex<VecDeque<Msg>>,
    ready: Condvar,
}

static QUEUES: LazyLock<Mutex<HashMap<u32, Arc<Queue>>>> = LazyLock::new(Mutex::default);

fn queue(thread: u32) -> Arc<Queue> {
    lock(&QUEUES).entry(thread).or_default().clone()
}

unsafe extern "C" {
    // The shim's own thunks into mac-loader-native.
    fn GetCurrentThreadId() -> u32;
    fn SetLastError(code: u32);
}

fn current_thread() -> u32 {
    // SAFETY: a plain call through the shim's thunk.
    unsafe { GetCurrentThreadId() }
}

/// Milliseconds since the first message, for `MSG::time`.
fn now_ms() -> u32 {
    static START: LazyLock<std::time::Instant> = LazyLock::new(std::time::Instant::now);
    START.elapsed().as_millis() as u32
}

/// Queues a message for the thread of window `hwnd` (no window: nothing).
pub(crate) fn post(hwnd: usize, message: u32, wparam: usize, lparam: isize) -> bool {
    let Some(thread) = lock(&WINDOWS).get(&hwnd).map(|w| w.thread) else { return false };
    post_to(thread, Msg { hwnd, message, wparam, lparam, time: now_ms(), ..Default::default() });
    true
}

fn post_to(thread: u32, msg: Msg) {
    let q = queue(thread);
    lock(&q.messages).push_back(msg);
    q.ready.notify_all();
}

/// Whose window is in front, for `GetForegroundWindow` (`keyboard`).
pub(crate) enum Foreground {
    /// No window has been made: the keyboard's stand-in answer holds.
    NoWindows,
    /// This window has the keys.
    Window(usize),
    /// Windows exist, none has the keys (another app is in front).
    Elsewhere,
}

pub(crate) fn foreground() -> Foreground {
    let windows = lock(&WINDOWS);
    if windows.is_empty() {
        return Foreground::NoWindows;
    }
    windows.iter().find(|(_, w)| w.active).map_or(Foreground::Elsewhere, |(&h, _)| Foreground::Window(h))
}

/// Whether a window has ever been made.
pub(crate) fn made() -> bool {
    MADE.load(Ordering::Relaxed)
}

/// The Windows thread that made window `hwnd`.
pub(crate) fn owner(hwnd: usize) -> Option<u32> {
    lock(&WINDOWS).get(&hwnd).map(|w| w.thread)
}

/// The `CAMetalLayer` of window `hwnd` (macOS; a retained `CAMetalLayer *`),
/// for the swap chain.
#[cfg(target_os = "macos")]
pub fn metal_layer(hwnd: usize) -> Option<usize> {
    lock(&WINDOWS).get(&hwnd).map(|w| w.native.layer)
}

/// Runs AppKit on the main thread until `done` says so: the windows' events
/// become their messages, and windows other threads ask for are made. Call it
/// on the main thread while the title runs; off macOS it only waits.
pub fn run_main_loop(done: &dyn Fn() -> bool) {
    #[cfg(target_os = "macos")]
    appkit::run(done);
    #[cfg(not(target_os = "macos"))]
    while !done() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Reads a NUL-terminated UTF-16 string (or an atom, below 0x10000).
///
/// # Safety
/// `text` is null, an atom, or a NUL-terminated UTF-16 string.
unsafe fn wide(text: *const u16) -> String {
    if (text as usize) < 0x1_0000 {
        return format!("#{}", text as usize);
    }
    // SAFETY: the caller's.
    unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
    }
}

/// `RegisterClassExW`: remembers the class's window procedure.
///
/// # Safety
/// `class` points at a `WNDCLASSEXW`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn RegisterClassExW(class: *const u8) -> u16 {
    if class.is_null() {
        return 0;
    }
    // SAFETY: `WNDCLASSEXW`: the procedure at 8, the class name at 64.
    let (procedure, name) = unsafe { (class.add(8).cast::<usize>().read_unaligned(), class.add(64).cast::<*const u16>().read_unaligned()) };
    // SAFETY: the caller's.
    let name = unsafe { wide(name) }.to_lowercase();
    lock(&CLASSES).insert(name, procedure);
    NEXT_ATOM.fetch_add(1, Ordering::Relaxed)
}

/// `AdjustWindowRect`: a window's size is its client size here (a Mac
/// window's title bar is outside its content), so the rectangle stays.
#[unsafe(no_mangle)]
pub extern "C" fn AdjustWindowRect(_rect: *mut i32, _style: u32, _menu: i32) -> i32 {
    1
}

/// `LoadCursorW`: a cursor handle (the Mac's arrow is the window's cursor).
#[unsafe(no_mangle)]
pub extern "C" fn LoadCursorW(_instance: *mut c_void, _name: *const u16) -> *mut c_void {
    0x0001_0003 as *mut c_void
}

/// `CreateWindowExW`: a Mac window with the class's procedure, its client
/// area `width` by `height` pixels (1280 by 720 for `CW_USEDEFAULT`).
///
/// # Safety
/// `class` and `name` are null, atoms or NUL-terminated UTF-16 strings.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn CreateWindowExW(
    ex_style: u32,
    class: *const u16,
    name: *const u16,
    style: u32,
    _x: i32,
    _y: i32,
    width: i32,
    height: i32,
    _parent: *mut c_void,
    _menu: *mut c_void,
    _instance: *mut c_void,
    _param: *mut c_void,
) -> *mut c_void {
    const ERROR_CANNOT_FIND_WND_CLASS: u32 = 1407;
    const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;
    const CW_USEDEFAULT: i32 = i32::MIN;
    // SAFETY: the caller's.
    let (class, title) = unsafe { (wide(class).to_lowercase(), wide(name)) };
    let Some(procedure) = lock(&CLASSES).get(&class).copied() else {
        // SAFETY: a plain call.
        unsafe { SetLastError(ERROR_CANNOT_FIND_WND_CLASS) };
        return std::ptr::null_mut();
    };
    let size = |v: i32, default: u32| if v == CW_USEDEFAULT || v <= 0 { default } else { v as u32 };
    let (width, height) = (size(width, 1280), size(height, 720));
    #[cfg(target_os = "macos")]
    let made = appkit::create(width, height, title.clone());
    #[cfg(not(target_os = "macos"))]
    let made: Result<(Native, u32, u32), String> = Err(format!("no windows off macOS ({width}x{height} asked for)"));
    let (native, width, height) = match made {
        Ok(made) => made,
        Err(why) => {
            tracing::warn!("mac-loader-win32: no window \"{title}\": {why}");
            // SAFETY: a plain call.
            unsafe { SetLastError(ERROR_CALL_NOT_IMPLEMENTED) };
            return std::ptr::null_mut();
        }
    };
    let hwnd = NEXT_HWND.fetch_add(0x10, Ordering::Relaxed);
    let thread = current_thread();
    let (style, ex_style) = (style as isize, ex_style as isize);
    let window = Window { procedure, thread, width, height, active: false, minimized: false, style, ex_style, user_data: 0, props: HashMap::new(), native };
    lock(&WINDOWS).insert(hwnd, window);
    MADE.store(true, Ordering::Relaxed);
    tracing::info!(hwnd = format_args!("{hwnd:#x}"), width, height, "mac-loader-win32: window \"{title}\" made (AppKit, a Metal layer)");
    post(hwnd, WM_SIZE, 0, size_lparam(width, height));
    hwnd as *mut c_void
}

fn size_lparam(width: u32, height: u32) -> isize {
    ((width & 0xFFFF) | ((height & 0xFFFF) << 16)) as isize
}

/// Pops the next message of the calling thread's queue (any window, any
/// message: the filters are not kept), waiting for one if `wait`.
fn next(wait: bool, remove: bool) -> Option<Msg> {
    let q = queue(current_thread());
    let mut messages = lock(&q.messages);
    loop {
        if let Some(&msg) = messages.front() {
            if remove {
                messages.pop_front();
            }
            return Some(msg);
        }
        if !wait {
            return None;
        }
        messages = q.ready.wait(messages).unwrap_or_else(|e| e.into_inner());
    }
}

/// `GetMessageW`: waits for the calling thread's next message; 0 for `WM_QUIT`.
///
/// # Safety
/// `msg` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetMessageW(msg: *mut Msg, _hwnd: *mut c_void, _min: u32, _max: u32) -> i32 {
    let Some(next) = next(true, true) else { return -1 };
    // SAFETY: the caller's.
    unsafe { msg.write(next) };
    i32::from(next.message != WM_QUIT)
}

/// `PeekMessageW`: the calling thread's next message, if there is one.
///
/// # Safety
/// `msg` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PeekMessageW(msg: *mut Msg, _hwnd: *mut c_void, _min: u32, _max: u32, remove: u32) -> i32 {
    const PM_REMOVE: u32 = 1;
    let Some(next) = next(false, remove & PM_REMOVE != 0) else { return 0 };
    // SAFETY: the caller's.
    unsafe { msg.write(next) };
    1
}

/// `TranslateMessage`: no characters are made from keys (titles read keys).
#[unsafe(no_mangle)]
pub extern "C" fn TranslateMessage(_msg: *const Msg) -> i32 {
    0
}

fn procedure(hwnd: usize) -> Option<Proc> {
    let procedure = lock(&WINDOWS).get(&hwnd)?.procedure;
    // SAFETY: a window procedure, as the class gave it.
    (procedure != 0).then(|| unsafe { std::mem::transmute::<usize, Proc>(procedure) })
}

/// `DispatchMessageW`: the message to its window's procedure.
///
/// # Safety
/// `msg` is readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn DispatchMessageW(msg: *const Msg) -> isize {
    // SAFETY: the caller's.
    let msg = unsafe { msg.read() };
    // SAFETY: the window's own procedure, called as Windows calls it.
    procedure(msg.hwnd).map_or(0, |p| unsafe { p(msg.hwnd, msg.message, msg.wparam, msg.lparam) })
}

/// `SendMessageW`: the window's procedure, called now on this thread.
#[unsafe(no_mangle)]
pub extern "C" fn SendMessageW(hwnd: *mut c_void, message: u32, wparam: usize, lparam: isize) -> isize {
    let hwnd = hwnd as usize;
    // SAFETY: the window's own procedure.
    procedure(hwnd).map_or(0, |p| unsafe { p(hwnd, message, wparam, lparam) })
}

/// `CallWindowProcW`: calls `previous` (a window procedure) as Windows would.
///
/// # Safety
/// `previous` is a window procedure, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CallWindowProcW(previous: *mut c_void, hwnd: *mut c_void, message: u32, wparam: usize, lparam: isize) -> isize {
    if previous.is_null() {
        return 0;
    }
    // SAFETY: the caller's.
    let p = unsafe { std::mem::transmute::<*mut c_void, Proc>(previous) };
    // SAFETY: as Windows calls it.
    unsafe { p(hwnd as usize, message, wparam, lparam) }
}

/// `PostMessageW`: queues the message for the window's thread (no window:
/// the calling thread's).
#[unsafe(no_mangle)]
pub extern "C" fn PostMessageW(hwnd: *mut c_void, message: u32, wparam: usize, lparam: isize) -> i32 {
    let hwnd = hwnd as usize;
    if hwnd == 0 {
        post_to(current_thread(), Msg { message, wparam, lparam, time: now_ms(), ..Default::default() });
        return 1;
    }
    i32::from(post(hwnd, message, wparam, lparam))
}

/// `DefWindowProcW`: what Windows' default does that matters here: the
/// close button's `WM_SYSCOMMAND` becomes `WM_CLOSE`, and `WM_CLOSE` (the
/// window going) ends Mac-Loader.
#[unsafe(no_mangle)]
pub extern "C" fn DefWindowProcW(hwnd: *mut c_void, message: u32, wparam: usize, _lparam: isize) -> isize {
    if message == WM_SYSCOMMAND && wparam & 0xFFF0 == SC_CLOSE {
        return SendMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    if message == WM_CLOSE && lock(&WINDOWS).contains_key(&(hwnd as usize)) {
        tracing::info!("mac-loader-win32: the window was closed; Mac-Loader ends");
        #[cfg(target_os = "macos")]
        if let Some(native) = lock(&WINDOWS).remove(&(hwnd as usize)).map(|w| w.native) {
            appkit::close(native);
        }
        std::process::exit(0);
    }
    0
}

const GWLP_WNDPROC: i32 = -4;
const GWL_STYLE: i32 = -16;
const GWL_EXSTYLE: i32 = -20;
const GWLP_USERDATA: i32 = -21;

/// `GetWindowLongPtrW`: the window procedure, the styles and the user's value.
#[unsafe(no_mangle)]
pub extern "C" fn GetWindowLongPtrW(hwnd: *mut c_void, index: i32) -> isize {
    let windows = lock(&WINDOWS);
    let Some(w) = windows.get(&(hwnd as usize)) else { return 0 };
    match index {
        GWLP_WNDPROC => w.procedure as isize,
        GWL_STYLE => w.style,
        GWL_EXSTYLE => w.ex_style,
        GWLP_USERDATA => w.user_data,
        _ => 0,
    }
}

/// `SetWindowLongPtrW`: as [`GetWindowLongPtrW`] reads them; a new window
/// procedure gets the window's messages from then on (`mac-loader-hle` puts
/// its own in front of the title's). Returns the value before.
#[unsafe(no_mangle)]
pub extern "C" fn SetWindowLongPtrW(hwnd: *mut c_void, index: i32, value: isize) -> isize {
    let mut windows = lock(&WINDOWS);
    let Some(w) = windows.get_mut(&(hwnd as usize)) else { return 0 };
    let slot = match index {
        GWLP_WNDPROC => {
            let before = w.procedure;
            w.procedure = value as usize;
            return before as isize;
        }
        GWL_STYLE => &mut w.style,
        GWL_EXSTYLE => &mut w.ex_style,
        GWLP_USERDATA => &mut w.user_data,
        _ => return 0,
    };
    std::mem::replace(slot, value)
}

/// `SetPropW`: a value kept with the window under a name.
///
/// # Safety
/// `name` is an atom or a NUL-terminated UTF-16 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SetPropW(hwnd: *mut c_void, name: *const u16, value: *mut c_void) -> i32 {
    // SAFETY: the caller's.
    let name = unsafe { wide(name) }.to_lowercase();
    let mut windows = lock(&WINDOWS);
    let Some(w) = windows.get_mut(&(hwnd as usize)) else { return 0 };
    w.props.insert(name, value as usize);
    1
}

/// `GetPropW`: the value [`SetPropW`] kept, or null.
///
/// # Safety
/// `name` is an atom or a NUL-terminated UTF-16 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetPropW(hwnd: *mut c_void, name: *const u16) -> *mut c_void {
    // SAFETY: the caller's.
    let name = unsafe { wide(name) }.to_lowercase();
    lock(&WINDOWS).get(&(hwnd as usize)).and_then(|w| w.props.get(&name).copied()).unwrap_or(0) as *mut c_void
}

/// `RemovePropW`: forgets the value and returns it.
///
/// # Safety
/// `name` is an atom or a NUL-terminated UTF-16 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn RemovePropW(hwnd: *mut c_void, name: *const u16) -> *mut c_void {
    // SAFETY: the caller's.
    let name = unsafe { wide(name) }.to_lowercase();
    lock(&WINDOWS).get_mut(&(hwnd as usize)).and_then(|w| w.props.remove(&name)).unwrap_or(0) as *mut c_void
}

/// `GetClientRect`: the client area, in pixels.
///
/// # Safety
/// `rect` is writable (four `i32`s).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetClientRect(hwnd: *mut c_void, rect: *mut [i32; 4]) -> i32 {
    let Some((w, h)) = lock(&WINDOWS).get(&(hwnd as usize)).map(|w| (w.width, w.height)) else { return 0 };
    // SAFETY: the caller's.
    unsafe { rect.write([0, 0, w as i32, h as i32]) };
    1
}

/// `IsWindowVisible`: every window made is shown.
#[unsafe(no_mangle)]
pub extern "C" fn IsWindowVisible(hwnd: *mut c_void) -> i32 {
    i32::from(lock(&WINDOWS).contains_key(&(hwnd as usize)))
}

/// `IsIconic`: the window is in the Dock.
#[unsafe(no_mangle)]
pub extern "C" fn IsIconic(hwnd: *mut c_void) -> i32 {
    i32::from(lock(&WINDOWS).get(&(hwnd as usize)).is_some_and(|w| w.minimized))
}

/// `SetWindowTextW`: the window's title.
///
/// # Safety
/// `text` is a NUL-terminated UTF-16 string, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SetWindowTextW(hwnd: *mut c_void, text: *const u16) -> i32 {
    if text.is_null() {
        return 0;
    }
    #[cfg(target_os = "macos")]
    {
        let Some(native) = lock(&WINDOWS).get(&(hwnd as usize)).map(|w| w.native) else { return 0 };
        // SAFETY: the caller's.
        appkit::set_title(native, unsafe { wide(text) });
        1
    }
    #[cfg(not(target_os = "macos"))]
    i32::from(lock(&WINDOWS).contains_key(&(hwnd as usize)))
}

/// Tests that make windows (or need none made) take turns.
#[cfg(test)]
pub(crate) static SERIAL: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    /// A window with no Mac window behind it, made on this thread.
    fn fake(procedure: usize) -> usize {
        #[cfg(target_os = "macos")]
        let native = Native { window: 0, view: 0, layer: 0 };
        #[cfg(not(target_os = "macos"))]
        let native = Native;
        let hwnd = NEXT_HWND.fetch_add(0x10, Ordering::Relaxed);
        let window = Window {
            procedure,
            thread: current_thread(),
            width: 640,
            height: 480,
            active: false,
            minimized: false,
            style: 0x10CF_0000,
            ex_style: 0,
            user_data: 0,
            props: HashMap::new(),
            native,
        };
        lock(&WINDOWS).insert(hwnd, window);
        hwnd
    }

    unsafe extern "win64" fn plus_one(_: usize, message: u32, wparam: usize, _: isize) -> isize {
        match message {
            0x0400 => wparam as isize + 1,
            WM_CLOSE => 77,
            _ => 0,
        }
    }

    unsafe extern "win64" fn times_ten(_: usize, message: u32, wparam: usize, _: isize) -> isize {
        if message == 0x0400 { wparam as isize * 10 } else { 0 }
    }

    #[test]
    fn a_window_keeps_its_procedure_longs_and_props() {
        let _serial = lock(&SERIAL);
        let hwnd = fake(plus_one as *const () as usize);
        let h = hwnd as *mut c_void;
        assert_eq!(SendMessageW(h, 0x0400, 4, 0), 5);
        assert_eq!(GetWindowLongPtrW(h, GWLP_WNDPROC), plus_one as *const () as usize as isize);
        // The window's close, through the default procedure: WM_CLOSE to the window's procedure.
        assert_eq!(DefWindowProcW(h, WM_SYSCOMMAND, SC_CLOSE, 0), 77);
        // A procedure put in front (as mac-loader-hle does), and the one before called through it.
        assert_eq!(SetWindowLongPtrW(h, GWLP_WNDPROC, times_ten as *const () as usize as isize), plus_one as *const () as usize as isize);
        assert_eq!(SendMessageW(h, 0x0400, 4, 0), 40);
        // SAFETY: a window procedure.
        assert_eq!(unsafe { CallWindowProcW(plus_one as *mut c_void, h, 0x0400, 4, 0) }, 5);
        assert_eq!(GetWindowLongPtrW(h, GWL_STYLE), 0x10CF_0000);
        assert_eq!(SetWindowLongPtrW(h, GWL_STYLE, 0x1000_0000), 0x10CF_0000);
        assert_eq!(GetWindowLongPtrW(h, GWL_STYLE), 0x1000_0000);
        assert_eq!(SetWindowLongPtrW(h, GWLP_USERDATA, -9), 0);
        assert_eq!(GetWindowLongPtrW(h, GWLP_USERDATA), -9);
        let name: Vec<u16> = "Mac-Loader.WndProc".encode_utf16().chain([0]).collect();
        let lower: Vec<u16> = "mac-loader.wndproc".encode_utf16().chain([0]).collect();
        // SAFETY: live strings.
        unsafe {
            assert_eq!(SetPropW(h, name.as_ptr(), 0x5000 as *mut c_void), 1);
            assert_eq!(GetPropW(h, lower.as_ptr()) as usize, 0x5000, "names are not case-sensitive");
            assert_eq!(RemovePropW(h, name.as_ptr()) as usize, 0x5000);
            assert!(GetPropW(h, name.as_ptr()).is_null());
        }
        // Posted to the window: its thread's queue, then its procedure.
        assert_eq!(PostMessageW(h, 0x0400, 2, 0), 1);
        let mut msg = Msg::default();
        // SAFETY: room for the message.
        assert_eq!(unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) }, 1);
        assert_eq!((msg.hwnd, msg.message), (hwnd, 0x0400));
        // SAFETY: the message just taken.
        assert_eq!(unsafe { DispatchMessageW(&msg) }, 20);
        let mut rect = [9; 4];
        // SAFETY: room for the rectangle.
        assert_eq!(unsafe { GetClientRect(h, &mut rect) }, 1);
        assert_eq!(rect, [0, 0, 640, 480]);
        // In front once it has the keys; its thread owns it.
        assert!(crate::keyboard::GetForegroundWindow().is_null(), "windows, none with the keys");
        lock(&WINDOWS).get_mut(&hwnd).unwrap().active = true;
        assert_eq!(crate::keyboard::GetForegroundWindow(), h);
        let mut pid = 0;
        // SAFETY: room for the id.
        assert_eq!(unsafe { crate::keyboard::GetWindowThreadProcessId(h, &mut pid) }, current_thread());
        assert_ne!(pid, 0);
        lock(&WINDOWS).remove(&hwnd);
    }

    #[test]
    fn messages_queue_per_thread_and_quit_ends_the_loop() {
        // SAFETY: plain calls with live pointers.
        unsafe {
            assert_eq!(PostMessageW(std::ptr::null_mut(), 0x0400, 7, -3), 1);
            assert_eq!(PostMessageW(std::ptr::null_mut(), WM_QUIT, 0, 0), 1);
            let mut msg = Msg::default();
            assert_eq!(PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, 0), 1);
            assert_eq!((msg.message, msg.wparam, msg.lparam), (0x0400, 7, -3));
            assert_eq!(GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0), 1, "the peek left it there");
            assert_eq!(GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0), 0, "WM_QUIT");
            assert_eq!(PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, 1), 0, "empty");
        }
    }

    #[test]
    fn a_class_without_a_window_off_the_mac() {
        let _serial = lock(&SERIAL);
        #[repr(C)]
        struct Class {
            size: u32,
            style: u32,
            procedure: usize,
            extra: [i32; 2],
            handles: [usize; 4],
            menu: usize,
            name: *const u16,
            small_icon: usize,
        }
        assert_eq!(size_of::<Class>(), 80);
        let name: Vec<u16> = "Test-Class".encode_utf16().chain([0]).collect();
        let class = Class { size: 80, style: 0, procedure: 0x1234, extra: [0; 2], handles: [0; 4], menu: 0, name: name.as_ptr(), small_icon: 0 };
        // SAFETY: a live class.
        assert!(unsafe { RegisterClassExW((&raw const class).cast()) } >= 0xC000);
        assert_eq!(lock(&CLASSES).get("test-class"), Some(&0x1234));
        let unknown: Vec<u16> = "nope".encode_utf16().chain([0]).collect();
        // SAFETY: live strings.
        let made = unsafe {
            CreateWindowExW(0, unknown.as_ptr(), name.as_ptr(), 0, 0, 0, 640, 480, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut())
        };
        assert!(made.is_null(), "no such class");
        #[cfg(not(target_os = "macos"))]
        {
            // SAFETY: live strings.
            let made = unsafe {
                CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 640, 480, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut())
            };
            assert!(made.is_null(), "no AppKit off the Mac");
        }
    }
}
