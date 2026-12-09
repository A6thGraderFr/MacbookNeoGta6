# Running natively on macOS (no Wine): plan and state

larp runs the title's own x86-64 machine code inside its process. On a Mac today that process
is a Windows program under Wine (the free Game Porting Toolkit build, or CrossOver), and
Rosetta runs the x86-64 code. The native port removes Wine: larp becomes an x86-64 macOS
program (Rosetta still runs it on Apple silicon) that provides the Windows platform the
title's code expects by itself, on POSIX.

**State (9 December 2026): the bottom layers exist and are tested; the game does not run
natively yet.** They are built and tested on Linux x86-64, which shares the code (only the `gs`
set-up and the signal-context layout differ), and **CI runs the same tests on an Apple
silicon Mac, as an x86-64 program under Rosetta**. The first CI runs found three platform
differences, all fixed: macOS' `shm_open` refuses `O_CLOEXEC`; macOS will not map a
shared-memory object copy-on-write (those views are now private copies); and Rust gives each
thread an 8 KiB signal stack on most x86-64 Linux machines, which a debug build's fault handler
overflows (threads that can fault now get 128 KiB of their own). **All 42 tests now pass on
both.**

## What is done: `crates/larp-native`

| Layer | File | What it gives | Tests |
|---|---|---|---|
| Virtual memory | `src/vm.rs` | `VirtualAlloc`/`VirtualFree`/`VirtualProtect`/`VirtualQuery` semantics over `mmap`/`mprotect`: 64 KiB reservations, commit/decommit (decommitted pages read back as zeros), per-page protections, guard pages, write watching (`GetWriteWatch`, `ResetWriteWatch`), placeholders (split, coalesce, replace), `MEM_RESET`, address-range requirements; NTSTATUS and Win32 error codes | 13 |
| Sections | `src/section.rs` | `CreateFileMapping`/`MapViewOfFile3`/`UnmapViewOfFile2`: pagefile-backed sections (`memfd_create` on Linux, unlinked `shm_open` on macOS) or file-backed ones; views anywhere, at an address, or in place of a placeholder (one `mmap(MAP_FIXED)`), copy-on-write views (on macOS a pagefile-backed section's are private copies), unmapping back to a placeholder. This is the shape of `xmem`'s physical memory | 7 |
| Image mapper | `src/image.rs` | maps a PE32+ exe/DLL: preferred base or anywhere, sections copied, base relocations, every import bound through a callback (delay imports too), section protections, exports, the TLS template, function-table registration (`RtlLookupFunctionEntry`, `RtlPcToFileHeader`) | 8 |
| Threads | `src/teb.rs` | TEB and PEB, `gs` set up so the title finds them (Linux: `arch_prctl(ARCH_SET_GS)`; macOS: the two TSD slots Apple reserves for Windows code, which sit at `gs:[0x30]` and `gs:[0x58]`, as Wine does), static TLS per thread (the exe takes index 0 as on Windows), TLS callbacks on thread start/end, `TlsAlloc`/`TlsGetValue`/`TlsSetValue` with expansion slots, `GetLastError`, title threads | 2 |
| Process start | `src/process.rs` | starts a title as Windows starts a process: maps the exe, makes the PEB, gives its static TLS index 0, installs the fault handlers, maps `KUSER_SHARED_DATA`, then runs the TLS callbacks with `DLL_PROCESS_ATTACH` and the entry point on a thread with the stack the exe reserves | 1 |
| Shared user data | `src/shared.rs` | `KUSER_SHARED_DATA` at `0x7ffe0000` (time, tick count, OS version, processor features), read-only to the title, its clocks refreshed every millisecond through a second, writable view of the same page | (in the above) |
| Exceptions | `src/exception.rs`, `src/exception/` | signals to Windows exceptions: access violations (read/write/execute, guard pages), illegal and privileged instructions, divide by zero and float faults, breakpoints; vectored handlers; the title's `__try`/`__except`/`__finally` through its unwind tables (`RtlVirtualUnwind` with epilogs and chained entries, `__C_specific_handler`, `RtlUnwindEx`); `RaiseException`; `RtlCaptureContext`/`RtlRestoreContext`; the unhandled-exception filter and a crash report | 8 |

The test exe is `tests/fixtures/title.c`, built freestanding by `tests/fixtures/build.sh` (clang,
lld-link, llvm-dlltool; no Windows SDK) and checked in as `title.exe`. It has imports,
relocations, static TLS with a callback, exports and SEH, and the tests run its code: it calls
back into Rust with the Windows x64 convention, its `__except` catches a real segfault, a
raised exception runs its `__finally` then its `__except`, and each thread sees its own TLS.

Run the tests (Linux x86-64):

```bash
cargo test -p larp-native
```

CI (`.github/workflows/native.yml`) runs them on Linux, and as an x86-64 macOS program under
Rosetta on an Apple silicon runner: the first run of this code on a Mac.

Check the macOS build from Linux (clang stands in for Apple's compiler):

```bash
CC_x86_64_apple_darwin=clang cargo clippy --target x86_64-apple-darwin -p larp-native --all-targets
```

## How it works, and why

- **The title's code runs as it is.** Xbox Series executables are x86-64 PE32+ images; Rosetta
  runs x86-64 code in an x86-64 macOS process. larp is that process (so larp is built for
  `x86_64-apple-darwin`, not arm64). Functions the title calls are Rust `extern "win64"`
  functions: the Windows x64 calling convention, whatever the platform's own.
- **Memory follows Windows rules in a table** (`vm`), and each operation becomes `mmap` or
  `mprotect` on the ranges it changes. A fixed reservation asks the kernel for exactly its
  range and fails rather than take another.
- **No patching of the title for TLS.** On Windows larp maps the exe as a DLL, which gets a TLS
  index other than 0, so `larp-loader` rewrites the title's `gs:[0x58]` loads. Mapped natively
  as what it is, the exe takes index 0 and its code is right unchanged.
- **Exceptions are dispatched on the faulting thread, outside the signal handler.** The handler
  settles write-watch faults on the spot (they are larp's hottest path), and for anything else
  writes a `CONTEXT` and an `EXCEPTION_RECORD` below the thread's red zone and returns into a
  trampoline. Vectored handlers, filters and `__finally` blocks then run as ordinary code, with
  no async-signal-safety limits, and resuming is `RtlRestoreContext`, which jumps through words
  written below the red zone so interrupted larp code keeps its own.
- **The frame walk covers the title's frames only.** larp's own Rust code has DWARF unwind
  information, not Windows tables, so a walk that reaches it stops. The title raises
  exceptions by calling `RaiseException`, which `larp-native` implements as a stub that saves
  the title's frame before anything of larp's runs.

## What is left, in order

1. **Bind the real title's imports to larp's runtime** and start it with `process::load` and
   `Title::run` (done and tested with the test exe). This needs items 2 and 3.
2. **The title's C runtime imports.** On Windows the title's CRT imports (`ucrtbase`,
   `vcruntime140`: `memcpy`, `malloc`, `_wfopen`, C++ exception handling) bind to the host's
   own DLLs. Natively nothing provides them. Options: implement the used subset in Rust; or map
   Wine's PE builds of `ucrtbase`/`msvcrt` (LGPL) with `image` and give them the `ntdll` and
   `kernel32` functions they import. The second is less code to write but still needs a
   sizeable `ntdll` surface. Counting the title's actual CRT imports decides it.
3. **`larp-hle` and `larp-gpu` off Windows.** Both use the `windows` crate throughout
   (167k lines together), which does not build for macOS. The memory, section, thread and
   exception calls map onto `larp-native` one for one: `xmem` onto `vm` and `section`, the
   vectored handlers onto `exception::add_vectored_handler`. Files, events, waits, timers and
   audio need macOS implementations.
4. **Graphics: a Metal back end** in place of D3D12 through D3DMetal. `larp-shader` already
   builds for macOS; Apple's Metal Shader Converter can turn its DXIL into Metal IR. The D3D12
   back end (`larp-gpu`, 117k lines) has to be rewritten against Metal. This is the largest
   item by far.
5. **`KUSER_SHARED_DATA` on macOS** (done in `shared`): `0x7ffe0000` is inside the 4 GiB
   `__PAGEZERO` a macOS binary gets by default, so larp's binary must be linked with
   `-pagezero_size 0x1000` for the page to go there (the start continues without it).
6. **The console-instruction loop.** Rosetta has no `clzero` (nor SSE4a's `extrq`/`insertq`):
   each one costs a signal and a dispatch, and the title zeroes memory with a `clzero` loop all
   through a frame. `larp-loader`'s emulation already does a whole loop per exception;
   rewriting those loops at load time (the loader has the detour machinery) would remove the
   signals altogether.

## Caveats known now

- **Write watching and system calls:** a write-watched page is mapped read-only until written.
  A system call writing into it (`read` into a watched buffer) fails with `EFAULT` instead of
  faulting. Wine has the same problem; callers that read files into watched memory must touch
  the pages first, or the watch must be lifted around the call.
- **Locks in the signal handler:** the handler takes the memory table's lock to settle a
  write-watch fault. A fault while the same thread holds that lock would deadlock; nothing in
  `vm` touches title memory while holding it.
- **Copy-on-write views of pagefile-backed sections on macOS** are copies made when mapped:
  pages the view has not written do not follow later writes to the section, as on Windows they
  would. `xmem` maps its views shared, so this should not matter.
- **Signal stacks:** threads that run title code (or install the handlers) get a 128 KiB
  signal stack; a thread that faults into the handler without one has Rust's (8 KiB on Linux,
  128 KiB on macOS).
- **Stack overflows** go to the handler that was there before (Rust's, which reports them);
  Windows' `STATUS_STACK_OVERFLOW` is not raised.
- **Rosetta** must deliver the signal contexts and the `gs` TSD slots as an x86-64 Mac does;
  Wine depends on the same, so this is expected, but unverified here. Rosetta on macOS 15 and
  later runs AVX and AVX2, which the title uses.
