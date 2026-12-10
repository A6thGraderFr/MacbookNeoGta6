//! The macOS half of [`super`]: `NSWindow`s with a `CAMetalLayer`, AppKit's
//! event loop on the main thread, and the Mac's events as Windows messages.
//!
//! Everything AppKit is done on the main thread: [`run`] runs the work other
//! threads hand it ([`on_main`]) and, once the first window is made, pumps
//! AppKit's events. Until then AppKit is not started at all (a run with no
//! window never puts an icon in the Dock). Keys and the mouse arrive as
//! events; each window is polled once per turn of the loop for what Windows
//! would send as messages about it (focus, size, the Dock).
//!
//! What a Windows user would press works as they expect: the close button,
//! Command+W and Command+Q ask the window's procedure (`WM_SYSCOMMAND`,
//! `SC_CLOSE`, as the close button and Alt+F4 do on Windows) instead of
//! closing it, and Option+Return (the layer's Alt+Enter) or
//! Control+Command+F puts the window in macOS' own full screen.

use std::collections::VecDeque;
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

use objc2::rc::autoreleasepool;
use objc2::runtime::{AnyObject, Bool, ClassBuilder, Sel};
use objc2::{Encode, Encoding, class, msg_send, sel};

use super::{
    SC_CLOSE, WINDOWS, WM_ACTIVATE, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETFOCUS, WM_SIZE, WM_SYSCOMMAND,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP, lock, post, size_lparam,
};
use crate::keyboard;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}
#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    static NSDefaultRunLoopMode: *mut AnyObject;
}
unsafe extern "C" {
    fn pthread_main_np() -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

// SAFETY: the layouts and names of Core Graphics' own structures.
unsafe impl Encode for CGPoint {
    const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}
// SAFETY: as above.
unsafe impl Encode for CGSize {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}
// SAFETY: as above.
unsafe impl Encode for CGRect {
    const ENCODING: Encoding = Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
}

/// A window's AppKit objects, kept for as long as the window lives (as
/// addresses, so the HWND table can cross threads; only the main thread
/// touches them).
#[derive(Clone, Copy, Debug)]
pub struct Native {
    pub window: usize,
    pub view: usize,
    /// The content view's `CAMetalLayer` (retained), for the swap chain.
    pub layer: usize,
}

fn is_main() -> bool {
    // SAFETY: a plain query.
    unsafe { pthread_main_np() != 0 }
}

/// The main thread is in [`run`]'s loop.
static RUNNING: AtomicBool = AtomicBool::new(false);
/// [`run`]'s loop has ended: nothing more is run on the main thread.
static ENDED: AtomicBool = AtomicBool::new(false);
/// `NSApp`, once the first window has started AppKit (0 until then).
static APP: AtomicUsize = AtomicUsize::new(0);

type Work = Box<dyn FnOnce() + Send>;
static WORK: LazyLock<Mutex<VecDeque<Work>>> = LazyLock::new(Mutex::default);
/// Work was queued (for the loop's wait before AppKit is started).
static QUEUED: Condvar = Condvar::new();

/// How long a thread waits for the main thread to start [`run`] before
/// giving up (Mac-Loader starts it right after the title's thread).
const STARTING: Duration = Duration::from_secs(10);

/// Runs `f` on the main thread and returns what it returns: at once on the
/// main thread, else by [`run`]'s loop. `None` if that loop has ended, or
/// did not start in time.
fn on_main<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    if is_main() {
        return Some(autoreleasepool(|_| f()));
    }
    if ENDED.load(Ordering::Acquire) {
        return None;
    }
    let (send, receive) = std::sync::mpsc::channel();
    let given_up = Arc::new(AtomicBool::new(false));
    let skip = given_up.clone();
    lock(&WORK).push_back(Box::new(move || {
        if !skip.load(Ordering::Acquire) {
            let _ = send.send(f());
        }
    }));
    wake();
    let deadline = Instant::now() + STARTING;
    loop {
        match receive.recv_timeout(Duration::from_millis(100)) {
            Ok(answer) => return Some(answer),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => {
                let late = !RUNNING.load(Ordering::Acquire) && Instant::now() >= deadline;
                if late || ENDED.load(Ordering::Acquire) {
                    given_up.store(true, Ordering::Release);
                    return None;
                }
            }
        }
    }
}

/// Ends the main loop's wait: before AppKit, its condition variable; after,
/// an application-defined event, which `postEvent:atStart:` takes from any
/// thread.
fn wake() {
    QUEUED.notify_all();
    let app = APP.load(Ordering::Acquire) as *mut AnyObject;
    if app.is_null() {
        return;
    }
    autoreleasepool(|_| {
        // SAFETY: an empty event of the app's own kind, posted as AppKit allows from any thread.
        unsafe {
            const APPLICATION_DEFINED: usize = 15;
            let event: *mut AnyObject = msg_send![
                class!(NSEvent),
                otherEventWithType: APPLICATION_DEFINED,
                location: CGPoint::default(),
                modifierFlags: 0usize,
                timestamp: 0.0f64,
                windowNumber: 0isize,
                context: std::ptr::null_mut::<AnyObject>(),
                subtype: 0i16,
                data1: 0isize,
                data2: 0isize
            ];
            if !event.is_null() {
                let _: () = msg_send![app, postEvent: event, atStart: Bool::NO];
            }
        }
    });
}

/// `NSApp`, started on the first call: a regular app (in the Dock, given
/// the keys) from its first window on.
///
/// # Safety
/// The main thread.
unsafe fn app() -> *mut AnyObject {
    let app = APP.load(Ordering::Acquire) as *mut AnyObject;
    if !app.is_null() {
        return app;
    }
    // SAFETY: AppKit on the main thread (the caller's).
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        const REGULAR: isize = 0;
        let _: Bool = msg_send![app, setActivationPolicy: REGULAR];
        let _: () = msg_send![app, finishLaunching];
        APP.store(app as usize, Ordering::Release);
        tracing::info!("mac-loader-win32: AppKit started on the main thread");
        app
    }
}

fn drain() {
    loop {
        let work = lock(&WORK).pop_front();
        let Some(work) = work else { break };
        work();
    }
}

/// The main loop (see [`super::run_main_loop`]).
pub fn run(done: &dyn Fn() -> bool) {
    if !is_main() {
        tracing::error!("mac-loader-win32: AppKit's loop asked for off the main thread; no window can be made");
        while !done() {
            std::thread::sleep(Duration::from_millis(10));
        }
        return;
    }
    RUNNING.store(true, Ordering::Release);
    while !done() {
        autoreleasepool(|_| {
            drain();
            let app = APP.load(Ordering::Acquire) as *mut AnyObject;
            if app.is_null() {
                // No window yet, so no AppKit: wait for work (or `done`).
                let work = lock(&WORK);
                if work.is_empty() {
                    drop(QUEUED.wait_timeout(work, Duration::from_millis(10)));
                }
                return;
            }
            // SAFETY: AppKit on the main thread: wait up to 50 ms for the first event, then take
            // every one that is there.
            unsafe {
                let mut until: *mut AnyObject = msg_send![class!(NSDate), dateWithTimeIntervalSinceNow: 0.05f64];
                loop {
                    let event: *mut AnyObject = msg_send![
                        app,
                        nextEventMatchingMask: u64::MAX,
                        untilDate: until,
                        inMode: NSDefaultRunLoopMode,
                        dequeue: Bool::YES
                    ];
                    if event.is_null() {
                        break;
                    }
                    handle(app, event);
                    until = msg_send![class!(NSDate), distantPast];
                }
                let _: () = msg_send![app, updateWindows];
            }
            poll(app);
        });
    }
    RUNNING.store(false, Ordering::Release);
    ENDED.store(true, Ordering::Release);
    // Work queued as the loop ended: run, so no thread waits for it.
    drain();
}

/// The HWND of an `NSWindow` of ours.
fn hwnd_of(window: *mut AnyObject) -> Option<usize> {
    if window.is_null() {
        return None;
    }
    lock(&WINDOWS).iter().find(|(_, w)| w.native.window == window as usize).map(|(&h, _)| h)
}

/// The windows' delegate, made once: the close button and Command+W ask the
/// window's procedure (`WM_SYSCOMMAND`, `SC_CLOSE`) and leave the window as
/// it is; what the procedure does decides.
///
/// # Safety
/// The main thread.
unsafe fn delegate() -> *mut AnyObject {
    static DELEGATE: AtomicUsize = AtomicUsize::new(0);
    let made = DELEGATE.load(Ordering::Relaxed);
    if made != 0 {
        return made as *mut AnyObject;
    }
    extern "C-unwind" fn should_close(_: *mut AnyObject, _: Sel, window: *mut AnyObject) -> Bool {
        if let Some(hwnd) = hwnd_of(window) {
            post(hwnd, WM_SYSCOMMAND, SC_CLOSE, 0);
        }
        Bool::NO
    }
    let Some(mut builder) = ClassBuilder::new(c"MacLoaderWindowDelegate", class!(NSObject)) else {
        return std::ptr::null_mut();
    };
    // SAFETY: `windowShouldClose:` takes the window and answers a BOOL.
    unsafe { builder.add_method(sel!(windowShouldClose:), should_close as extern "C-unwind" fn(_, _, _) -> _) };
    let class = builder.register();
    // SAFETY: a new object of the class just made, kept for good (a window does not retain its delegate).
    let delegate: *mut AnyObject = unsafe { msg_send![class, new] };
    DELEGATE.store(delegate as usize, Ordering::Relaxed);
    delegate
}

const SHIFT: usize = 1 << 17;
const CONTROL: usize = 1 << 18;
const OPTION: usize = 1 << 19;
const COMMAND: usize = 1 << 20;

/// Mac key codes handled here.
const KEY_Q: u16 = 0x0C;
const KEY_F: u16 = 0x03;
const KEY_RETURN: u16 = 0x24;
const KEY_KEYPAD_ENTER: u16 = 0x4C;

/// A key's message: with Option (Windows' Alt) held, the system kind.
fn key_message(down: bool, alt: bool) -> u32 {
    match (down, alt) {
        (true, false) => WM_KEYDOWN,
        (true, true) => WM_SYSKEYDOWN,
        (false, false) => WM_KEYUP,
        (false, true) => WM_SYSKEYUP,
    }
}

/// A key message's flags: one press, the scan code, extended, Alt, the key
/// already down, released.
fn key_lparam(scan: u16, down: bool, alt: bool, repeat: bool) -> isize {
    let mut lparam: isize = 1 | (isize::from(scan as u8) << 16);
    if scan & 0xFF00 != 0 {
        lparam |= 1 << 24;
    }
    if alt {
        lparam |= 1 << 29;
    }
    if repeat || !down {
        lparam |= 1 << 30;
    }
    if !down {
        lparam |= 1 << 31;
    }
    lparam
}

/// One event: keys and the mouse in one of our windows become its messages
/// (and the keyboard's held keys); everything goes on to AppKit but keys,
/// which only go on with Command (no beep for keys no view takes).
///
/// # Safety
/// The main thread; `event` is an `NSEvent`.
unsafe fn handle(app: *mut AnyObject, event: *mut AnyObject) {
    const LEFT_DOWN: usize = 1;
    const LEFT_UP: usize = 2;
    const RIGHT_DOWN: usize = 3;
    const RIGHT_UP: usize = 4;
    const MOVED: usize = 5;
    const LEFT_DRAGGED: usize = 6;
    const RIGHT_DRAGGED: usize = 7;
    const KEY_DOWN: usize = 10;
    const KEY_UP: usize = 11;
    const FLAGS_CHANGED: usize = 12;
    const APPLICATION_DEFINED: usize = 15;
    const SCROLL: usize = 22;
    const OTHER_DOWN: usize = 25;
    const OTHER_UP: usize = 26;
    const OTHER_DRAGGED: usize = 27;
    // SAFETY: the caller's.
    unsafe {
        let kind: usize = msg_send![event, type];
        if kind == APPLICATION_DEFINED {
            return;
        }
        let window: *mut AnyObject = msg_send![event, window];
        let hwnd = hwnd_of(window);
        match kind {
            KEY_DOWN | KEY_UP => {
                let code: u16 = msg_send![event, keyCode];
                let flags: usize = msg_send![event, modifierFlags];
                let repeat: Bool = msg_send![event, isARepeat];
                let (down, repeat, alt) = (kind == KEY_DOWN, repeat.as_bool(), flags & OPTION != 0);
                let Some(hwnd) = hwnd else {
                    let _: () = msg_send![app, sendEvent: event];
                    return;
                };
                // Command+Q: as Alt+F4 on Windows.
                if down && flags & COMMAND != 0 && code == KEY_Q {
                    post(hwnd, WM_SYSCOMMAND, SC_CLOSE, 0);
                    return;
                }
                // Option+Return (the layer's Alt+Enter) and Control+Command+F: macOS' full screen.
                let enter = alt && (code == KEY_RETURN || code == KEY_KEYPAD_ENTER);
                let control_command_f = flags & (CONTROL | COMMAND) == (CONTROL | COMMAND) && code == KEY_F;
                if enter || control_command_f {
                    if down && !repeat {
                        let _: () = msg_send![window, toggleFullScreen: std::ptr::null_mut::<AnyObject>()];
                    }
                    return;
                }
                if let Some((vk, scan)) = keyboard::from_mac(code) {
                    keyboard::hold(vk, down);
                    post(hwnd, key_message(down, alt), usize::from(vk), key_lparam(scan, down, alt, repeat));
                }
                if flags & COMMAND != 0 {
                    let _: () = msg_send![app, sendEvent: event];
                }
            }
            FLAGS_CHANGED => {
                if let Some(hwnd) = hwnd {
                    let code: u16 = msg_send![event, keyCode];
                    let flags: usize = msg_send![event, modifierFlags];
                    modifier(hwnd, code, flags);
                }
                let _: () = msg_send![app, sendEvent: event];
            }
            LEFT_DOWN | LEFT_UP | RIGHT_DOWN | RIGHT_UP | MOVED | LEFT_DRAGGED | RIGHT_DRAGGED | OTHER_DOWN | OTHER_UP
            | OTHER_DRAGGED | SCROLL => {
                let button: isize = msg_send![event, buttonNumber];
                // Windows' virtual key for the button pressed or released.
                let vk = match (kind, button) {
                    (LEFT_DOWN | LEFT_UP, _) => Some(0x01),
                    (RIGHT_DOWN | RIGHT_UP, _) => Some(0x02),
                    (OTHER_DOWN | OTHER_UP, 2) => Some(0x04),
                    (OTHER_DOWN | OTHER_UP, 3) => Some(0x05),
                    (OTHER_DOWN | OTHER_UP, 4) => Some(0x06),
                    _ => None,
                };
                if matches!(kind, LEFT_UP | RIGHT_UP | OTHER_UP)
                    && let Some(vk) = vk
                {
                    keyboard::hold(vk, false);
                }
                if let Some(hwnd) = hwnd {
                    mouse(hwnd, window, event, kind, button, vk);
                }
                let _: () = msg_send![app, sendEvent: event];
            }
            _ => {
                let _: () = msg_send![app, sendEvent: event];
            }
        }
    }
}

/// A modifier key pressed or released (`NSEventTypeFlagsChanged`): its
/// message, as Windows sends for Shift, Ctrl, Alt and the Windows keys.
fn modifier(hwnd: usize, code: u16, flags: usize) {
    // Each key's own bit in the flags (left and right apart).
    let bit = match code {
        0x38 => 0x02,   // left Shift
        0x3C => 0x04,   // right Shift
        0x3B => 0x01,   // left Control
        0x3E => 0x2000, // right Control
        0x3A => 0x20,   // left Option
        0x3D => 0x40,   // right Option
        0x37 => 0x08,   // left Command
        0x36 => 0x10,   // right Command
        _ => 0,         // Caps Lock (its light changes): a press and a release
    };
    let Some((vk, scan)) = keyboard::from_mac(code) else { return };
    let alt = flags & OPTION != 0;
    let wparam = usize::from(keyboard::generic(vk));
    if bit == 0 {
        post(hwnd, key_message(true, alt), wparam, key_lparam(scan, true, alt, false));
        post(hwnd, key_message(false, alt), wparam, key_lparam(scan, false, alt, false));
        return;
    }
    let down = flags & bit != 0;
    keyboard::hold(vk, down);
    // Alt itself is a system key, as on Windows.
    let alt = alt || matches!(vk, 0xA4 | 0xA5);
    post(hwnd, key_message(down, alt), wparam, key_lparam(scan, down, alt, false));
}

/// A mouse event in window `hwnd`: its message, at client pixels. Presses,
/// moves and the wheel count inside the client area; releases and drags
/// anywhere (as Windows' capture gives them).
///
/// # Safety
/// The main thread; `window` is `hwnd`'s `NSWindow`, `event` a mouse event in it.
unsafe fn mouse(hwnd: usize, window: *mut AnyObject, event: *mut AnyObject, kind: usize, button: isize, vk: Option<u8>) {
    const LEFT_DOWN: usize = 1;
    const LEFT_UP: usize = 2;
    const RIGHT_DOWN: usize = 3;
    const RIGHT_UP: usize = 4;
    const MOVED: usize = 5;
    const SCROLL: usize = 22;
    const OTHER_DOWN: usize = 25;
    const OTHER_UP: usize = 26;
    // SAFETY: the caller's.
    let (x, y, inside, pressed, flags) = unsafe {
        let at: CGPoint = msg_send![event, locationInWindow];
        let view: *mut AnyObject = msg_send![window, contentView];
        let frame: CGRect = msg_send![view, frame];
        let scale: f64 = msg_send![window, backingScaleFactor];
        let inside = at.x >= 0.0 && at.y >= 0.0 && at.x < frame.size.width && at.y < frame.size.height;
        let pressed: usize = msg_send![class!(NSEvent), pressedMouseButtons];
        let flags: usize = msg_send![event, modifierFlags];
        ((at.x * scale) as i32, ((frame.size.height - at.y) * scale) as i32, inside, pressed, flags)
    };
    let lparam = ((x as u16 as u32) | ((y as u16 as u32) << 16)) as i32 as isize;
    // MK_LBUTTON, MK_RBUTTON, MK_MBUTTON, MK_XBUTTON1, MK_XBUTTON2 from the buttons held; then
    // MK_SHIFT and MK_CONTROL.
    let mut keys = 0usize;
    for (held, mk) in [(1, 0x01), (2, 0x02), (4, 0x10), (8, 0x20), (16, 0x40)] {
        if pressed & held != 0 {
            keys |= mk;
        }
    }
    if flags & SHIFT != 0 {
        keys |= 0x04;
    }
    if flags & CONTROL != 0 {
        keys |= 0x08;
    }
    if kind == SCROLL {
        if inside {
            // SAFETY: the caller's.
            let (dy, precise): (f64, Bool) =
                unsafe { (msg_send![event, scrollingDeltaY], msg_send![event, hasPreciseScrollingDeltas]) };
            // One notch is 120 on Windows; a trackpad's points are finer.
            let delta = if precise.as_bool() { dy * 12.0 } else { dy * 120.0 };
            let delta = delta.clamp(-32768.0, 32767.0) as i16;
            if delta != 0 {
                post(hwnd, WM_MOUSEWHEEL, keys | ((delta as u16 as usize) << 16), lparam);
            }
        }
        return;
    }
    let down = matches!(kind, LEFT_DOWN | RIGHT_DOWN | OTHER_DOWN);
    if (down || kind == MOVED) && !inside {
        return;
    }
    if down && let Some(vk) = vk {
        keyboard::hold(vk, true);
    }
    // The X buttons' messages say which one in their high word.
    let x_button = if button == 3 { 1usize << 16 } else { 2usize << 16 };
    let (message, wparam) = match kind {
        LEFT_DOWN => (WM_LBUTTONDOWN, keys),
        LEFT_UP => (WM_LBUTTONUP, keys),
        RIGHT_DOWN => (WM_RBUTTONDOWN, keys),
        RIGHT_UP => (WM_RBUTTONUP, keys),
        OTHER_DOWN | OTHER_UP if button == 2 => (if down { WM_MBUTTONDOWN } else { WM_MBUTTONUP }, keys),
        OTHER_DOWN | OTHER_UP if button == 3 || button == 4 => {
            (if down { WM_XBUTTONDOWN } else { WM_XBUTTONUP }, keys | x_button)
        }
        OTHER_DOWN | OTHER_UP => return,
        _ => (WM_MOUSEMOVE, keys),
    };
    post(hwnd, message, wparam, lparam);
}

/// Once per turn of the loop: each window's focus, the Dock and its size,
/// as Windows' messages. A window that loses the keys lets go of every key
/// held.
fn poll(app: *mut AnyObject) {
    const SIZE_RESTORED: usize = 0;
    const SIZE_MINIMIZED: usize = 1;
    // SAFETY: AppKit on the main thread.
    let active: Bool = unsafe { msg_send![app, isActive] };
    let mut messages = Vec::new();
    let mut lost = false;
    for (&hwnd, w) in lock(&WINDOWS).iter_mut() {
        let window = w.native.window as *mut AnyObject;
        // SAFETY: our window, on the main thread.
        let (key, minimized, frame, scale) = unsafe {
            let key: Bool = msg_send![window, isKeyWindow];
            let minimized: Bool = msg_send![window, isMiniaturized];
            let frame: CGRect = msg_send![w.native.view as *mut AnyObject, frame];
            let scale: f64 = msg_send![window, backingScaleFactor];
            (key.as_bool() && active.as_bool(), minimized.as_bool(), frame, scale)
        };
        if key != w.active {
            w.active = key;
            lost |= !key;
            messages.push((hwnd, WM_ACTIVATE, usize::from(key), 0));
            messages.push((hwnd, if key { WM_SETFOCUS } else { WM_KILLFOCUS }, 0, 0));
        }
        if minimized != w.minimized {
            w.minimized = minimized;
            let (wparam, lparam) = if minimized { (SIZE_MINIMIZED, 0) } else { (SIZE_RESTORED, size_lparam(w.width, w.height)) };
            messages.push((hwnd, WM_SIZE, wparam, lparam));
        }
        let (width, height) = ((frame.size.width * scale).round() as u32, (frame.size.height * scale).round() as u32);
        if !minimized && (width, height) != (w.width, w.height) && width > 0 && height > 0 {
            (w.width, w.height) = (width, height);
            // The layer's drawable keeps the swap chain's size and is stretched to the window; only
            // its scale follows the screen.
            // SAFETY: our layer, on the main thread.
            unsafe {
                let _: () = msg_send![w.native.layer as *mut AnyObject, setContentsScale: scale];
            }
            messages.push((hwnd, WM_SIZE, SIZE_RESTORED, size_lparam(width, height)));
        }
    }
    if lost {
        keyboard::release_all();
    }
    for (hwnd, message, wparam, lparam) in messages {
        post(hwnd, message, wparam, lparam);
    }
}

/// Makes a window (on the main thread): its client area `width` by `height`
/// pixels, or less to fit in nine tenths of the screen, keeping its shape.
/// Returns it and the client size it got, in pixels.
pub fn create(width: u32, height: u32, title: String) -> Result<(Native, u32, u32), String> {
    on_main(move || {
        // SAFETY: AppKit on the main thread.
        unsafe {
            let app = app();
            let screen: *mut AnyObject = msg_send![class!(NSScreen), mainScreen];
            if screen.is_null() {
                return Err("no screen".to_owned());
            }
            let scale: f64 = msg_send![screen, backingScaleFactor];
            let room: CGRect = msg_send![screen, visibleFrame];
            let want = CGSize { width: f64::from(width.max(1)) / scale, height: f64::from(height.max(1)) / scale };
            let fit = (room.size.width * 0.9 / want.width).min(room.size.height * 0.9 / want.height).min(1.0);
            let size = CGSize { width: (want.width * fit).floor().max(1.0), height: (want.height * fit).floor().max(1.0) };
            // Titled, closable, miniaturizable, resizable.
            const STYLE: usize = 1 | 2 | 4 | 8;
            const BUFFERED: usize = 2;
            let window: *mut AnyObject = msg_send![class!(NSWindow), alloc];
            let window: *mut AnyObject = msg_send![
                window,
                initWithContentRect: CGRect { origin: CGPoint::default(), size },
                styleMask: STYLE,
                backing: BUFFERED,
                defer: Bool::NO
            ];
            if window.is_null() {
                return Err("NSWindow refused".to_owned());
            }
            let _: () = msg_send![window, setReleasedWhenClosed: Bool::NO];
            let _: () = msg_send![window, setAcceptsMouseMovedEvents: Bool::YES];
            let delegate = delegate();
            if !delegate.is_null() {
                let _: () = msg_send![window, setDelegate: delegate];
            }
            set_title_now(window, &title);
            let view: *mut AnyObject = msg_send![window, contentView];
            let layer: *mut AnyObject = msg_send![class!(CAMetalLayer), layer];
            if layer.is_null() {
                return Err("no CAMetalLayer".to_owned());
            }
            let _: *mut AnyObject = msg_send![layer, retain];
            let _: () = msg_send![view, setLayer: layer];
            let _: () = msg_send![view, setWantsLayer: Bool::YES];
            let _: () = msg_send![layer, setContentsScale: scale];
            let pixels = ((size.width * scale).round() as u32, (size.height * scale).round() as u32);
            let drawable = CGSize { width: f64::from(pixels.0), height: f64::from(pixels.1) };
            let _: () = msg_send![layer, setDrawableSize: drawable];
            let _: () = msg_send![window, center];
            let _: () = msg_send![window, makeKeyAndOrderFront: std::ptr::null_mut::<AnyObject>()];
            let _: () = msg_send![app, activateIgnoringOtherApps: Bool::YES];
            Ok((Native { window: window as usize, view: view as usize, layer: layer as usize }, pixels.0, pixels.1))
        }
    })
    .unwrap_or_else(|| Err("the main thread is not running AppKit's loop (mac_loader_win32::window::run_main_loop)".to_owned()))
}

/// # Safety
/// The main thread; `window` is an `NSWindow`.
unsafe fn set_title_now(window: *mut AnyObject, title: &str) {
    let Ok(text) = CString::new(title.replace('\0', "")) else { return };
    // SAFETY: the caller's; a NUL-terminated UTF-8 string.
    unsafe {
        let text: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()];
        if !text.is_null() {
            let _: () = msg_send![window, setTitle: text];
        }
    }
}

pub fn set_title(native: Native, title: String) {
    // SAFETY: our window, on the main thread.
    on_main(move || unsafe { set_title_now(native.window as *mut AnyObject, &title) });
}

pub fn close(native: Native) {
    // SAFETY: our window, on the main thread.
    on_main(move || unsafe {
        let _: () = msg_send![native.window as *mut AnyObject, close];
    });
}
