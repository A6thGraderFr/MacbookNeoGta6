//! Shared plumbing for every Mac-Loader crate and tool.
//!
//! * [`config`]: where the user's files live (never inside the repository).
//! * [`policy`]: the runtime half of rule #1, refusing to write
//!   game-derived data into the source tree.
//! * [`logging`]: one tracing setup for all binaries.

pub mod config;
pub mod i18n;
pub mod logging;
pub mod os;
pub mod pad;
pub mod policy;

/// The Windows API under Mac-Loader's code in the native macOS build; named
/// here so that every crate's binaries (tests included) link it.
#[cfg(all(unix, target_arch = "x86_64"))]
pub use mac_loader_win32 as win32;
pub use config::Config;
pub use policy::{PolicyError, ensure_outside_repo};

/// One of Mac-Loader's own functions (`extern "win64"`, Windows' calling
/// convention) where a Windows binding's callback type says
/// `extern "system"`: the same convention on Windows. In the native macOS
/// build (no Wine) the Windows API is mac-loader-native's, which calls callbacks
/// with Windows' convention too, so `win64` is right there as well, where
/// `system` would be the C convention.
/// Opens the global label `$name` in a `global_asm!` block: `.globl` and
/// the label. Mach-O names carry a leading underscore where Rust declares
/// them, so on macOS the block gets both spellings at the same address: the
/// prefixed one for Rust, the plain one for the block's own jumps.
#[cfg(target_os = "macos")]
#[macro_export]
macro_rules! asm_label {
    ($name:literal) => {
        concat!("\n.globl _", $name, "\n_", $name, ":\n", $name, ":\n")
    };
}

/// See the macOS definition.
#[cfg(not(target_os = "macos"))]
#[macro_export]
macro_rules! asm_label {
    ($name:literal) => {
        concat!("\n.globl ", $name, "\n", $name, ":\n")
    };
}

/// A COFF function record for the label `$name` (`.def ... .endef`), on
/// Windows; nothing elsewhere.
#[cfg(windows)]
#[macro_export]
macro_rules! asm_def {
    ($name:literal) => {
        concat!("\n.def ", $name, "; .scl 2; .type 32; .endef\n")
    };
}

/// See the Windows definition.
#[cfg(not(windows))]
#[macro_export]
macro_rules! asm_def {
    ($name:literal) => {
        ""
    };
}

/// A Windows unwind directive (`.seh_<words>`), on Windows; nothing
/// elsewhere, where these routines are never unwound through by
/// Windows' unwinder.
#[cfg(windows)]
#[macro_export]
macro_rules! asm_seh {
    ($words:literal) => {
        concat!("\n.seh_", $words, "\n")
    };
}

/// See the Windows definition.
#[cfg(not(windows))]
#[macro_export]
macro_rules! asm_seh {
    ($words:literal) => {
        ""
    };
}

/// Switches a `global_asm!` block to the code section.
#[cfg(windows)]
#[macro_export]
macro_rules! asm_text {
    () => {
        "\n.section .text,\"xr\"\n"
    };
}

/// See the Windows definition.
#[cfg(not(windows))]
#[macro_export]
macro_rules! asm_text {
    () => {
        "\n.text\n"
    };
}

#[macro_export]
macro_rules! callback {
    ($f:expr) => {
        // SAFETY: a function pointer as another function pointer type of
        // the same signature; see the macro's documentation for the ABI.
        unsafe { ::core::mem::transmute::<*const (), _>($f as *const ()) }
    };
}
