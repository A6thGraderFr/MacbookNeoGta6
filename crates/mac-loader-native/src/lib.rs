//! Runs a title's Windows x64 code natively on macOS, without Wine.
//!
//! Mac-Loader runs the title's own x86-64 machine code inside its process: Xbox
//! Series executables are PE32+ images for a Zen 2 CPU, so on an Apple
//! silicon Mac, Rosetta runs them in an x86-64 macOS process just as it runs
//! any other x86-64 code. What Wine provided until now is the Windows
//! platform under that code. This crate is the part of it Mac-Loader needs, built
//! on POSIX (`mmap`, signals, pthreads) instead of the Windows kernel:
//!
//! - [`vm`]: Windows virtual memory (reservations at 64 KiB granularity,
//!   commit and decommit, page protections, guard pages, write watching,
//!   placeholders) over `mmap`;
//! - [`section`]: Windows sections (file mappings) over shared memory, and
//!   their views, mapped in place of a placeholder in one `mmap`;
//! - [`image`]: maps a PE32+ image the way the Windows loader does
//!   (sections, base relocations, imports bound through a callback, page
//!   protections);
//! - [`teb`]: each title thread's TEB, where the title's code finds it
//!   (`gs:[0x30]`, `gs:[0x58]`), and its TLS slots;
//! - [`exception`]: structured exception handling: faults become Windows
//!   exceptions, dispatched and unwound through the title's own unwind
//!   tables, plus `setjmp`/`longjmp`;
//! - [`process`]: loads a title image and runs its entry point on a title
//!   thread;
//! - [`crt`]: the title's C runtime (the `ucrtbase` and `api-ms-win-crt-*`
//!   functions, and the C parts of `vcruntime140`), in Rust;
//! - [`kernel32`]: the Windows API itself (`kernel32`, `kernelbase`, the
//!   `ntdll` functions titles import): threads, locks, waits, memory,
//!   heaps, files, time, modules, text, exceptions;
//! - [`shared`]: memory shared with the title, such as the
//!   `KUSER_SHARED_DATA` page.
//!
//! Everything is built and tested on Linux x86-64 as well, where the same
//! code runs (the CI machines and this repository's container are Linux).
//! On Windows the crate is empty: Windows is the platform.
//!
//! See `docs/native-macos.md` for the whole plan and what is done.

#[cfg(all(unix, target_arch = "x86_64"))]
pub mod crt;
#[cfg(all(unix, target_arch = "x86_64"))]
pub mod exception;
#[cfg(all(unix, target_arch = "x86_64"))]
pub mod image;
#[cfg(all(unix, target_arch = "x86_64"))]
pub mod kernel32;
#[cfg(all(unix, target_arch = "x86_64"))]
pub mod process;
#[cfg(unix)]
pub mod section;
#[cfg(unix)]
pub mod shared;
#[cfg(all(unix, target_arch = "x86_64"))]
pub mod teb;
#[cfg(unix)]
pub mod vm;

/// Binds an import of the title's to this crate's function for it: the C
/// runtime's ([`crt::bind`]) or the Windows API's ([`kernel32::bind`]),
/// or else a DLL of the title's own, loaded from its directory
/// ([`kernel32::bind_dll`], see [`kernel32::add_dll_directory`]). `None`
/// for a DLL or function not there.
#[cfg(all(unix, target_arch = "x86_64"))]
pub fn bind(dll: &str, symbol: &mac_loader_pe::ImportSymbol) -> Option<usize> {
    crt::bind(dll, symbol).or_else(|| kernel32::bind(dll, symbol)).or_else(|| kernel32::bind_dll(dll, symbol))
}
