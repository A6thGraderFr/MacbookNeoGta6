//! The keyboard, for Mac-Loader's input code (`mac-loader-hle`'s `gameinput`): the
//! title's keys come from polling `GetAsyncKeyState` for every virtual key
//! while "our window" is in front, and each held key's scan code from
//! `MapVirtualKeyW` (the stand-in pad and mouse-and-keyboard read letters by
//! where they are on the keyboard, through their scan codes).
//!
//! On macOS a key's state comes from Quartz (`CGEventSourceKeyState`) by its
//! Mac key code. Mac key codes name places on the keyboard, as Windows scan
//! codes do, so W, A, S and D are the same four keys on any layout. Virtual
//! keys and characters follow the US layout. macOS may want the program that
//! starts Mac-Loader (Terminal, say) allowed under Privacy & Security → Input
//! Monitoring; the first read checks, asks, and logs what to do.
//!
//! Once the game window is made (`window`), keys come from its own key
//! events instead, which need no permission, and only while it has the keys:
//! `GetForegroundWindow` answers it then, and nothing while another app is in
//! front. Before any window is made the keyboard is read through Quartz
//! whichever app is in front (`GetForegroundWindow` answers a window of this
//! process). `MAC_LOADER_MAC_KEYBOARD=0` turns the keyboard off. On Linux
//! (development only) no key is ever down.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::window::{self, Foreground};

/// What `GetForegroundWindow` answers while the keyboard is on: a window of
/// this process (no real window has this value; Windows' are small).
pub const KEYBOARD_WINDOW: usize = 0x4D41_4357;

/// The layout `GetKeyboardLayout` answers: US English.
const US_LAYOUT: usize = 0x0409_0409;

/// A scan code with Windows' extended prefix (`0xE0`), as
/// `MAPVK_VK_TO_VSC_EX` gives it.
const EXTENDED: u16 = 0xE000;

/// Every key the keyboard knows: (virtual key, scan code, Mac key code).
/// A virtual key listed twice (Enter) is down when either key is; the first
/// entry gives its scan code.
#[rustfmt::skip]
const KEYS: &[(u8, u16, u16)] = &[
    (0x08, 0x0E, 0x33), // Backspace (Mac: Delete)
    (0x09, 0x0F, 0x30), // Tab
    (0x0D, 0x1C, 0x24), // Enter (Mac: Return)
    (0x0D, EXTENDED | 0x1C, 0x4C), // the keypad's Enter
    (0x14, 0x3A, 0x39), // Caps Lock
    (0x1B, 0x01, 0x35), // Escape
    (0x20, 0x39, 0x31), // Space
    (0x21, EXTENDED | 0x49, 0x74), // Page Up
    (0x22, EXTENDED | 0x51, 0x79), // Page Down
    (0x23, EXTENDED | 0x4F, 0x77), // End
    (0x24, EXTENDED | 0x47, 0x73), // Home
    (0x25, EXTENDED | 0x4B, 0x7B), // Left
    (0x26, EXTENDED | 0x48, 0x7E), // Up
    (0x27, EXTENDED | 0x4D, 0x7C), // Right
    (0x28, EXTENDED | 0x50, 0x7D), // Down
    (0x2D, EXTENDED | 0x52, 0x72), // Insert (Mac: Help, where full keyboards had it)
    (0x2E, EXTENDED | 0x53, 0x75), // Delete (Mac: Forward Delete)
    (b'0', 0x0B, 0x1D), (b'1', 0x02, 0x12), (b'2', 0x03, 0x13), (b'3', 0x04, 0x14), (b'4', 0x05, 0x15),
    (b'5', 0x06, 0x17), (b'6', 0x07, 0x16), (b'7', 0x08, 0x1A), (b'8', 0x09, 0x1C), (b'9', 0x0A, 0x19),
    (b'A', 0x1E, 0x00), (b'B', 0x30, 0x0B), (b'C', 0x2E, 0x08), (b'D', 0x20, 0x02), (b'E', 0x12, 0x0E),
    (b'F', 0x21, 0x03), (b'G', 0x22, 0x05), (b'H', 0x23, 0x04), (b'I', 0x17, 0x22), (b'J', 0x24, 0x26),
    (b'K', 0x25, 0x28), (b'L', 0x26, 0x25), (b'M', 0x32, 0x2E), (b'N', 0x31, 0x2D), (b'O', 0x18, 0x1F),
    (b'P', 0x19, 0x23), (b'Q', 0x10, 0x0C), (b'R', 0x13, 0x0F), (b'S', 0x1F, 0x01), (b'T', 0x14, 0x11),
    (b'U', 0x16, 0x20), (b'V', 0x2F, 0x09), (b'W', 0x11, 0x0D), (b'X', 0x2D, 0x07), (b'Y', 0x15, 0x10),
    (b'Z', 0x2C, 0x06),
    (0x5B, EXTENDED | 0x5B, 0x37), // left Windows key (Mac: Command)
    (0x5C, EXTENDED | 0x5C, 0x36), // right Windows key (Mac: right Command)
    (0x60, 0x52, 0x52), (0x61, 0x4F, 0x53), (0x62, 0x50, 0x54), (0x63, 0x51, 0x55), (0x64, 0x4B, 0x56), // keypad 0-4
    (0x65, 0x4C, 0x57), (0x66, 0x4D, 0x58), (0x67, 0x47, 0x59), (0x68, 0x48, 0x5B), (0x69, 0x49, 0x5C), // keypad 5-9
    (0x6A, 0x37, 0x43), // keypad *
    (0x6B, 0x4E, 0x45), // keypad +
    (0x6D, 0x4A, 0x4E), // keypad -
    (0x6E, 0x53, 0x41), // keypad .
    (0x6F, EXTENDED | 0x35, 0x4B), // keypad /
    (0x70, 0x3B, 0x7A), (0x71, 0x3C, 0x78), (0x72, 0x3D, 0x63), (0x73, 0x3E, 0x76), // F1-F4
    (0x74, 0x3F, 0x60), (0x75, 0x40, 0x61), (0x76, 0x41, 0x62), (0x77, 0x42, 0x64), // F5-F8
    (0x78, 0x43, 0x65), (0x79, 0x44, 0x6D), (0x7A, 0x57, 0x67), (0x7B, 0x58, 0x6F), // F9-F12
    (0x7C, 0x64, 0x69), (0x7D, 0x65, 0x6B), (0x7E, 0x66, 0x71), (0x7F, 0x67, 0x6A), // F13-F16
    (0x80, 0x68, 0x40), (0x81, 0x69, 0x4F), (0x82, 0x6A, 0x50), // F17-F19
    (0x90, 0x45, 0x47), // Num Lock (Mac: the keypad's Clear, in its place)
    (0xA0, 0x2A, 0x38), // left Shift
    (0xA1, 0x36, 0x3C), // right Shift
    (0xA2, 0x1D, 0x3B), // left Ctrl (Mac: Control)
    (0xA3, EXTENDED | 0x1D, 0x3E), // right Ctrl
    (0xA4, 0x38, 0x3A), // left Alt (Mac: Option)
    (0xA5, EXTENDED | 0x38, 0x3D), // right Alt
    (0xBA, 0x27, 0x29), // ;
    (0xBB, 0x0D, 0x18), // =
    (0xBC, 0x33, 0x2B), // ,
    (0xBD, 0x0C, 0x1B), // -
    (0xBE, 0x34, 0x2F), // .
    (0xBF, 0x35, 0x2C), // /
    (0xC0, 0x29, 0x32), // `
    (0xDB, 0x1A, 0x21), // [
    (0xDC, 0x2B, 0x2A), // backslash
    (0xDD, 0x1B, 0x1E), // ]
    (0xDE, 0x28, 0x27), // '
    (0xE2, 0x56, 0x0A), // the ISO key beside left Shift (Mac: §)
];

/// The plain Shift, Ctrl and Alt: (virtual key, its left one, its right one).
const EITHER: [(u8, u8, u8); 3] = [(0x10, 0xA0, 0xA1), (0x11, 0xA2, 0xA3), (0x12, 0xA4, 0xA5)];

/// The mouse buttons' virtual keys and Quartz's button numbers.
const BUTTONS: [(u8, u32); 5] = [(0x01, 0), (0x02, 1), (0x04, 2), (0x05, 3), (0x06, 4)];

fn entry(vk: u8) -> Option<&'static (u8, u16, u16)> {
    KEYS.iter().find(|k| k.0 == vk)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// The key at Mac key code `code`: its virtual key and scan code.
pub(crate) fn from_mac(code: u16) -> Option<(u8, u16)> {
    KEYS.iter().find(|k| k.2 == code).map(|k| (k.0, k.1))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// The plain Shift, Ctrl or Alt for a left or right one (the virtual key a
/// key message carries); any other key as it is.
pub(crate) fn generic(vk: u8) -> u8 {
    EITHER.iter().find(|e| e.1 == vk || e.2 == vk).map_or(vk, |e| e.0)
}

/// Keys and mouse buttons held, by virtual key, as the windows' events tell
/// them (`window`).
static HELD: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// A key or button pressed or released in a window of ours.
pub(crate) fn hold(vk: u8, down: bool) {
    HELD[usize::from(vk)].store(down, Ordering::Relaxed);
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// The window lost the keys: nothing is held any more.
pub(crate) fn release_all() {
    for key in &HELD {
        key.store(false, Ordering::Relaxed);
    }
}

/// Whether the keyboard is on (`MAC_LOADER_MAC_KEYBOARD`, on unless `0`).
fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("MAC_LOADER_MAC_KEYBOARD").is_ok_and(|v| v.trim() == "0"))
}

#[cfg(target_os = "macos")]
mod quartz {
    /// `kCGEventSourceStateCombinedSessionState`: the keys and buttons as
    /// the login session sees them.
    const COMBINED_SESSION: i32 = 0;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
        fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
        fn CGPreflightListenEventAccess() -> bool;
        fn CGRequestListenEventAccess() -> bool;
    }

    /// Once, on the first read: whether macOS lets this process see the
    /// keyboard (Input Monitoring); if not, asks (which adds the program to
    /// the list in System Settings) and says what to do.
    fn checked() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            // SAFETY: plain queries.
            if unsafe { CGPreflightListenEventAccess() } {
                tracing::info!("mac keyboard: on (Quartz key state; MAC_LOADER_MAC_KEYBOARD=0 turns it off)");
            } else {
                // SAFETY: shows macOS' prompt, or does nothing if it was answered.
                let granted = unsafe { CGRequestListenEventAccess() };
                tracing::warn!(
                    granted,
                    "mac keyboard: macOS has not allowed this program to read the keyboard; if keys do nothing, \
                     allow the app that starts mac-loader (Terminal, say) in System Settings → Privacy & Security \
                     → Input Monitoring, then start it again"
                );
            }
        });
    }

    pub fn key_down(code: u16) -> bool {
        checked();
        // SAFETY: a plain query.
        unsafe { CGEventSourceKeyState(COMBINED_SESSION, code) }
    }

    pub fn button_down(button: u32) -> bool {
        checked();
        // SAFETY: a plain query.
        unsafe { CGEventSourceButtonState(COMBINED_SESSION, button) }
    }
}

#[cfg(not(target_os = "macos"))]
mod quartz {
    pub fn key_down(_: u16) -> bool {
        false
    }

    pub fn button_down(_: u32) -> bool {
        false
    }
}

/// Whether virtual key `vk` is held: a key, a mouse button, or plain Shift,
/// Ctrl or Alt (either one).
fn down(vk: u8) -> bool {
    if let Some(&(_, left, right)) = EITHER.iter().find(|e| e.0 == vk) {
        return down(left) || down(right);
    }
    if window::made() {
        return HELD[usize::from(vk)].load(Ordering::Relaxed);
    }
    if let Some(&(_, button)) = BUTTONS.iter().find(|b| b.0 == vk) {
        return quartz::button_down(button);
    }
    KEYS.iter().filter(|k| k.0 == vk).any(|k| quartz::key_down(k.2))
}

/// `GetAsyncKeyState`: the top bit set while the key is held. (The low bit,
/// "pressed since the last call", is not kept: Windows itself documents it
/// as unreliable.)
#[unsafe(no_mangle)]
pub extern "C" fn GetAsyncKeyState(vk: i32) -> i16 {
    match u8::try_from(vk) {
        Ok(vk) if enabled() && down(vk) => i16::MIN,
        _ => 0,
    }
}

/// `MapVirtualKeyW` with the US layout: virtual keys, scan codes (with
/// `0xE0` for the extended keys where Windows gives it) and characters.
#[unsafe(no_mangle)]
pub extern "C" fn MapVirtualKeyW(code: u32, map: u32) -> u32 {
    const VK_TO_VSC: u32 = 0;
    const VSC_TO_VK: u32 = 1;
    const VK_TO_CHAR: u32 = 2;
    const VSC_TO_VK_EX: u32 = 3;
    const VK_TO_VSC_EX: u32 = 4;
    let vk = u8::try_from(code).ok();
    match map {
        VK_TO_VSC | VK_TO_VSC_EX => {
            let Some(vk) = vk else { return 0 };
            // Plain Shift, Ctrl and Alt: the left one's code.
            let vk = EITHER.iter().find(|e| e.0 == vk).map_or(vk, |e| e.1);
            let Some(&(_, scan, _)) = entry(vk) else { return 0 };
            u32::from(if map == VK_TO_VSC { scan & 0xFF } else { scan })
        }
        VSC_TO_VK | VSC_TO_VK_EX => {
            // A plain scan code, or (EX only, as on Windows) one with the 0xE0 prefix.
            let Ok(scan) = u16::try_from(code) else { return 0 };
            if map == VSC_TO_VK && scan > 0xFF {
                return 0;
            }
            let Some(&(vk, _, _)) = KEYS.iter().find(|k| k.1 == scan) else { return 0 };
            // Without EX, left and right are one key, as on Windows.
            let vk = if map == VSC_TO_VK { EITHER.iter().find(|e| e.1 == vk || e.2 == vk).map_or(vk, |e| e.0) } else { vk };
            u32::from(vk)
        }
        VK_TO_CHAR => vk.map_or(0, |vk| u32::from(character(vk))),
        _ => 0,
    }
}

/// `MapVirtualKeyExW`: as [`MapVirtualKeyW`]; every layout is US.
#[unsafe(no_mangle)]
pub extern "C" fn MapVirtualKeyExW(code: u32, map: u32, _layout: *mut c_void) -> u32 {
    MapVirtualKeyW(code, map)
}

/// The unshifted character of a key on the US layout (letters in capitals,
/// as `MAPVK_VK_TO_CHAR` gives them); 0 for none.
fn character(vk: u8) -> u8 {
    match vk {
        b'0'..=b'9' | b'A'..=b'Z' => vk,
        0x08 | 0x09 | 0x0D | 0x1B | 0x20 => vk,
        0x60..=0x69 => b'0' + (vk - 0x60),
        0x6A => b'*',
        0x6B => b'+',
        0x6D | 0xBD => b'-',
        0x6E | 0xBE => b'.',
        0x6F | 0xBF => b'/',
        0xBA => b';',
        0xBB => b'=',
        0xBC => b',',
        0xC0 => b'`',
        0xDB => b'[',
        0xDC | 0xE2 => b'\\',
        0xDD => b']',
        0xDE => b'\'',
        _ => 0,
    }
}

/// `GetKeyboardLayout`: US English, whatever the thread.
#[unsafe(no_mangle)]
pub extern "C" fn GetKeyboardLayout(_thread: u32) -> *mut c_void {
    US_LAYOUT as *mut c_void
}

/// `GetForegroundWindow`: our window that has the keys; none while another
/// app is in front. Before any window is made, while the keyboard is on, a
/// window of this process ([`KEYBOARD_WINDOW`]), so the input code reads the
/// keys.
#[unsafe(no_mangle)]
pub extern "C" fn GetForegroundWindow() -> *mut c_void {
    match window::foreground() {
        Foreground::Window(hwnd) => hwnd as *mut c_void,
        Foreground::NoWindows if enabled() => KEYBOARD_WINDOW as *mut c_void,
        _ => std::ptr::null_mut(),
    }
}

unsafe extern "C" {
    // The shim's own thunks into mac-loader-native, so the ids match what
    // Mac-Loader's code gets from them.
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
}

/// `GetWindowThreadProcessId`: this process and the thread that made the
/// window (the calling thread for [`KEYBOARD_WINDOW`]); 0 for a window that
/// is not ours.
///
/// # Safety
/// `process` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn GetWindowThreadProcessId(hwnd: *mut c_void, process: *mut u32) -> u32 {
    // SAFETY: a plain call through the shim's thunk.
    let thread = if hwnd as usize == KEYBOARD_WINDOW { Some(unsafe { GetCurrentThreadId() }) } else { window::owner(hwnd as usize) };
    // SAFETY: a plain call through the shim's thunk.
    let (pid, tid) = thread.map_or((0, 0), |tid| (unsafe { GetCurrentProcessId() }, tid));
    if !process.is_null() {
        // SAFETY: the caller's.
        unsafe { process.write(pid) };
    }
    tid
}

#[cfg(test)]
mod tests {
    use super::*;

    const VK_TO_VSC: u32 = 0;
    const VSC_TO_VK: u32 = 1;
    const VK_TO_CHAR: u32 = 2;
    const VSC_TO_VK_EX: u32 = 3;
    const VK_TO_VSC_EX: u32 = 4;

    #[test]
    fn letters_have_their_us_places() {
        // W, A, S, D: the stand-in pad's movement keys, read by place.
        for (vk, scan) in [(b'W', 0x11), (b'A', 0x1E), (b'S', 0x1F), (b'D', 0x20), (b'Q', 0x10), (b'Z', 0x2C)] {
            assert_eq!(MapVirtualKeyW(u32::from(vk), VK_TO_VSC_EX), scan);
            assert_eq!(MapVirtualKeyW(scan, VSC_TO_VK), u32::from(vk));
        }
    }

    #[test]
    fn extended_keys_carry_the_prefix() {
        assert_eq!(MapVirtualKeyW(0x26, VK_TO_VSC_EX), 0xE048, "Up");
        assert_eq!(MapVirtualKeyW(0x26, VK_TO_VSC), 0x48, "Up, without the prefix");
        assert_eq!(MapVirtualKeyW(0xA3, VK_TO_VSC_EX), 0xE01D, "right Ctrl");
        assert_eq!(MapVirtualKeyW(0xE01D, VSC_TO_VK_EX), 0xA3);
        assert_eq!(MapVirtualKeyW(0x48, VSC_TO_VK), 0x68, "the plain 0x48 is the keypad's 8");
    }

    #[test]
    fn plain_shift_ctrl_alt_are_either_side() {
        assert_eq!(MapVirtualKeyW(0x10, VK_TO_VSC), 0x2A);
        assert_eq!(MapVirtualKeyW(0x36, VSC_TO_VK), 0x10, "right Shift without EX is Shift");
        assert_eq!(MapVirtualKeyW(0x36, VSC_TO_VK_EX), 0xA1, "and with EX the right one");
        assert_eq!(MapVirtualKeyW(0x38, VSC_TO_VK_EX), 0xA4);
    }

    #[test]
    fn characters_follow_the_us_layout() {
        assert_eq!(MapVirtualKeyW(u32::from(b'K'), VK_TO_CHAR), u32::from(b'K'));
        assert_eq!(MapVirtualKeyW(0xBA, VK_TO_CHAR), u32::from(b';'));
        assert_eq!(MapVirtualKeyW(0x64, VK_TO_CHAR), u32::from(b'4'));
        assert_eq!(MapVirtualKeyW(0x70, VK_TO_CHAR), 0, "F1 has none");
        assert_eq!(MapVirtualKeyExW(u32::from(b'W'), VK_TO_VSC_EX, std::ptr::null_mut()), 0x11);
    }

    #[test]
    fn every_key_is_listed_once_but_enter() {
        let mut vks: Vec<u8> = KEYS.iter().map(|k| k.0).collect();
        vks.sort_unstable();
        let before = vks.len();
        vks.dedup();
        assert_eq!(before - vks.len(), 1, "only Enter is listed twice");
        let mut macs: Vec<u16> = KEYS.iter().map(|k| k.2).collect();
        macs.sort_unstable();
        macs.dedup();
        assert_eq!(macs.len(), KEYS.len(), "no Mac key stands for two keys");
        let mut scans: Vec<u16> = KEYS.iter().map(|k| k.1).collect();
        scans.sort_unstable();
        scans.dedup();
        assert_eq!(scans.len(), KEYS.len(), "no scan code stands for two keys");
    }

    #[test]
    fn our_window_is_in_front() {
        let _serial = crate::window::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let window = GetForegroundWindow();
        assert_eq!(window as usize, KEYBOARD_WINDOW);
        let mut pid = 0;
        // SAFETY: room for the id.
        let tid = unsafe { GetWindowThreadProcessId(window, &mut pid) };
        // SAFETY: plain calls.
        assert_eq!(pid, unsafe { GetCurrentProcessId() });
        assert_eq!(tid, unsafe { GetCurrentThreadId() });
        // SAFETY: room for the id.
        assert_eq!(unsafe { GetWindowThreadProcessId(std::ptr::null_mut(), &mut pid) }, 0);
        assert_eq!(pid, 0);
        assert_eq!(GetKeyboardLayout(0) as usize, US_LAYOUT);
    }

    #[test]
    fn mac_key_codes_name_their_keys() {
        assert_eq!(from_mac(0x0D), Some((b'W', 0x11)));
        assert_eq!(from_mac(0x24), Some((0x0D, 0x1C)), "Return");
        assert_eq!(from_mac(0x4C), Some((0x0D, 0xE01C)), "the keypad's Enter");
        assert_eq!(from_mac(0x3D), Some((0xA5, 0xE038)), "right Option is right Alt");
        assert_eq!(from_mac(0x7F), None);
        assert_eq!(generic(0xA1), 0x10);
        assert_eq!(generic(0xA4), 0x12);
        assert_eq!(generic(b'W'), b'W');
    }

    #[test]
    fn keys_held_in_a_window_are_let_go_with_its_focus() {
        hold(0x7B, true);
        assert!(HELD[0x7B].load(Ordering::Relaxed));
        hold(0x7B, false);
        assert!(!HELD[0x7B].load(Ordering::Relaxed));
        hold(0x7C, true);
        release_all();
        assert!(!HELD[0x7C].load(Ordering::Relaxed));
    }

    #[test]
    fn a_number_that_is_no_virtual_key_is_never_down() {
        assert_eq!(GetAsyncKeyState(0x1234), 0);
        assert_eq!(GetAsyncKeyState(-1), 0);
    }

    /// Off the Mac nothing reads a keyboard. (Not run on the Mac: the first
    /// read there may show macOS' Input Monitoring prompt, which no one
    /// answers on a CI runner.)
    #[test]
    #[cfg(not(target_os = "macos"))]
    fn no_key_is_down_off_the_mac() {
        assert_eq!(GetAsyncKeyState(i32::from(b'W')), 0);
        assert_eq!(GetAsyncKeyState(0x10), 0, "either Shift");
        assert_eq!(GetAsyncKeyState(0x01), 0, "the left mouse button");
    }
}
