//! Runs a title's Windows x64 code natively on macOS, without Wine.
//!
//! larp runs the title's own x86-64 machine code inside its process: Xbox
//! Series executables are PE32+ images for a Zen 2 CPU, so on an Apple
//! silicon Mac, Rosetta runs them in an x86-64 macOS process just as it runs
//! any other x86-64 code. What Wine provided until now is the Windows
//! platform under that code. This crate is the part of it larp needs, built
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
//! - [`abi`]: calls between the System V world (Rust on macOS) and the
//!   Windows x64 world (the title), both ways.
//!
//! Everything is built and tested on Linux x86-64 as well, where the same
//! code runs (the CI machines and this repository's container are Linux).
//! On Windows the crate is empty: Windows is the platform.
//!
//! See `docs/native-macos.md` for the whole plan and what is done.

#[cfg(all(unix, target_arch = "x86_64"))]
pub mod exception;
#[cfg(all(unix, target_arch = "x86_64"))]
pub mod image;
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
