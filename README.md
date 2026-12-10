<div align="center">

# 🍎 MacbookNeoGta6

**Mac-Loader on an Apple silicon Mac, aimed at the 8 GB MacBook Neo (A18 Pro)**

[![Native port](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/native.yml/badge.svg)](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/native.yml)
[![Mac kit](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/mac-kit.yml/badge.svg)](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/mac-kit.yml)
![macOS 15.4+](https://img.shields.io/badge/macOS-15.4%2B-black?logo=apple)
![Apple silicon](https://img.shields.io/badge/Apple%20silicon-Rosetta%202-555?logo=apple)
![Rust](https://img.shields.io/badge/Rust-mac--loader--native-orange?logo=rust)
![Windows functions rebuilt](https://img.shields.io/badge/Windows%20functions%20rebuilt-1%2C397-2ea44f)
![Tests](https://img.shields.io/badge/tests-96%20Linux%20%C2%B7%2097%20Mac-2ea44f)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)

Mac port by **[A6thGraderFr](https://github.com/A6thGraderFr)**

[Quick start](#-quick-start-mac) · [What changes](#-what-this-fork-changes) ·
[No Wine](#-running-without-wine-in-progress) · [Things we found](#-interesting-things-we-found-along-the-way) ·
[Handoff](HANDOFF.md) · [Credits](#-credits-and-license)

</div>

---

mac-loader is a compatibility layer that runs Xbox Series titles on Windows from files you supply.
This fork does two things with it:

1. 🍷 makes it start under **Wine + Apple's D3DMetal** on macOS, with settings cut down for a
   small Mac, and
2. 🦀 builds a **native macOS runtime with no Wine at all**, by rebuilding the parts of Windows
   that programs use, one function at a time, in Rust.

| | State |
|---|---|
| 🍷 **On Wine** (free Game Porting Toolkit or CrossOver) | Built and packaged as the Mac kit; **not yet run on a Mac** |
| 🦀 **Without Wine** (`crates/mac-loader-native`) | Windows memory, executables **and DLLs**, threads, timers, the thread pool, completion ports, exceptions, the C runtime and kernel32 (**1,397 Windows functions**) done and tested; **Mac-Loader itself now builds as a real macOS program** over it and loads Windows programs with no Wine; no picture yet (no Metal renderer), so the game does not run ([status](#-status-at-a-glance)) |
| 🪟 **On Windows** | Behaves like upstream larp-amd |

> ⚠️ **Status: untested on real hardware.** It compiles and the launcher is written, but
> nobody has run it on a Mac yet. Expect crashes. Playable frame rates are not expected:
> the game was made for a console with 10 GB of memory and a GPU about twice as fast.
>
> Where things stand, what was verified and what to try first: **[HANDOFF.md](HANDOFF.md)**.

**This repository contains no game files, code or assets.** You supply your own. Not
affiliated with or endorsed by any game developer or publisher.

---

## 🚀 Quick start (Mac)

1. **No CrossOver needed.** You need **macOS 15.4+**, Rosetta 2 and a Wine with Apple's
   D3DMetal. The free one: Apple's Game Porting Toolkit, packaged for Homebrew
   (`brew install --cask gcenx/wine/game-porting-toolkit`; the launcher offers to run it).
   That build is Wine 7.7 with D3DMetal 3.0; Mac-Loader now runs on Wine that old (experimental,
   see below). CrossOver 24+ still works (`--crossover`).
2. In this repository: **Actions → Mac kit → latest run → Artifacts → mac-loader-mac-kit**.
   (Turn Actions on for the fork first if it is off.)
3. Unzip it twice, right-click **`Start on Mac.command` → Open**, pick your game folder.
4. Wait. The first start translates every shader, which can take over an hour on this Mac.

Full guide, log reading and troubleshooting: **[docs/macos.md](docs/macos.md)**.

Running with no Wine at all is being built, but the game does not run that way yet: see
**[Running without Wine](#-running-without-wine-in-progress)** below.

## 🧰 What this fork changes

<details>
<summary><b>Every change, and why</b> (click to open)</summary>

| Change | Why |
|---|---|
| Detects Wine on macOS (`wine_get_host_version`) | Turns on Mac defaults; logs a `host ... Darwin` line |
| A Mac GPU that D3DMetal shows as "AMD" is not treated as a Radeon | The AMD Windows driver workarounds don't apply to Metal |
| Goes on without the D3D12 enhanced-barrier bit if the interfaces exist | Mac-Loader refused such GPUs outright; D3DMetal may leave the bit off |
| Texture detail gets a **3 levels down** step; Macs default to 2 | 8 GB is shared by macOS, the GPU and the game |
| GPU budget = 3/5 of what the system offers on unified memory | The "VRAM" is the same RAM the game uses |
| Kept pipelines off on Mac (`MAC_LOADER_KEEP_DRAWN`) | Saves host RAM; costs a hitch at a pipeline's first draw |
| Present skipped while the window is minimized | D3DMetal can hang for good when the window is hidden |
| 30 fps cap by default on Mac (picture and effects untouched) | The console's own rate; steadier on a fanless Mac |
| **Hot pages**: memory rewritten every frame is not re-armed for write tracking | Each re-arm costs a fault per 4 KiB page under Wine + Rosetta |
| Even frame pacing on by default on Mac | No 45/21 ms judder when a frame just misses |
| Short waits sleep inside the process under Wine (frame pacing, GPU value watch, controller polls) | A plain sleep under Wine is a wine server timer: a millisecond or more, with server round trips |
| The game's long `Sleep(0)` busy-waits rest 0.1 ms a pass after 2 ms (`MAC_LOADER_SPIN_EASE`) | The render thread held one of the two fast cores for every wait on the GPU |
| Asset streaming workers below the title's priority, cores − 2 | Streaming does not steal the frame threads' CPU |
| Streaming workers reuse their read and inflate buffers | No allocate, zero and free (map and unmap under Wine) per request while the world streams |
| Decoded-texture store: 24 GB cap, 64 MB write queue on Mac | 256 GB / 256 MB defaults do not fit a MacBook Neo |
| Pipeline cache folder keyed by Wine + macOS, not vkd3d-proton's blob header | D3DMetal's blobs have no such header; compiled shaders are reused between runs |
| Stored shader containers mapped from disk for the run, not copied into RAM | macOS can drop and re-read those pages; the start held that file twice and a copy of every container |
| **Translated shaders' code kept in a mapped file**, not in RAM (`MAC_LOADER_SHADER_CODE_FILE`) | The code of every shader translated in a run was held in RAM for the whole run; now it is pages of one file of the run's, which macOS drops under pressure instead of swapping. Works on every OS |
| **Runs on Wine 7.7 / 8.0** (the free Game Porting Toolkit build, Whisky, CrossOver 22/23), no CrossOver needed | Those Wines lack memory placeholders and five functions mac-loader.exe imported, so it would not even load. Now: the functions are looked up at run time; the game's physical memory is mapped with plain reservations when there are no placeholders (`MAC_LOADER_PLACEHOLDERS`); Wine's 32-bit address limits are enforced by Mac-Loader when Wine ignores them; a 26 KB `bcryptprimitives.dll` stand-in in the kit (`compat/`) gives Rust's runtime the `ProcessPrng` those Wines lack. Checked against upstream Wine 7.7's export lists with a linked mac-loader.exe: every import resolves (with the stand-in), but `RoOriginateErrorW`, a stub Mac-Loader no longer calls under Wine. Not yet run on a Mac |
| Device errors no longer call `RoOriginateErrorW` under Wine | A stub in Wine before 11 (CrossOver 24/25 too): a refused device ended the run with "unimplemented function" instead of the reason |
| Startup check: CPU features under Rosetta (Mac-Loader) | Without AVX2 the game stops at once; now it says so up front |
| Startup check: can the GPU read game memory where it lies (`MAC_LOADER_UMA_PROBE`) | On a Mac the GPU's copies of game memory are the same RAM twice; the answer says whether they can go |
| Memory breakdown in the log once a minute on Mac | Says where the 8 GB went: copies, textures, budget |
| **Game memory copied inside the process** under Wine, not through Windows calls (`MAC_LOADER_WINE_IN_PLACE`) | Wine 9.0 to 9.10 (CrossOver 24 is 9.0) freezes the whole game for each of thousands of copies a frame on macOS; every Wine sends each write through the wineserver |
| `mac/Start on Mac.command` + **Mac kit** workflow | One-click start; a Windows build without a Windows PC |

</details>

### ⚙️ Mac switches

<details>
<summary><b>Environment variables with Mac defaults</b> (click to open)</summary>

| Variable | Default on Mac | Meaning |
|---|---|---|
| `MAC_LOADER_MAC_DEFAULTS` | on | `0` behaves like a PC; `1` forces Mac defaults anywhere |
| `MAC_LOADER_ENHANCED_BARRIERS` | `assume` | `require` refuses a GPU that reports no enhanced barriers |
| `MAC_LOADER_TEXTURE_DETAIL` | `2` | `0` full … `3` lowest (launcher: `--textures N`) |
| `MAC_LOADER_KEEP_DRAWN` | off | `1` keeps drawn pipelines in RAM again |
| `MAC_LOADER_EVEN_PACING` | on | `0` lets a frame start early to catch up after a late one |
| `MAC_LOADER_SPIN_EASE` | on | `0` lets the game's `Sleep(0)` busy-waits spin as on a PC |
| `MAC_LOADER_WATCH_HOT` | `100` (ms) | `0` re-arms write tracking on every page at every asking, as on a PC |
| `MAC_LOADER_UMA_PROBE` | on | `0` skips the startup check of whether the GPU can read game memory in place |
| `MAC_LOADER_WINE_IN_PLACE` | on | `0` copies game memory through Windows calls again (`1` turns it on under any Wine) |
| `MAC_LOADER_SHADER_CODE_FILE` | on | `0` keeps translated shaders' code in RAM again |
| `MAC_LOADER_PLACEHOLDERS` | on where the host has them | `0` maps the game's memory without memory placeholders, as on Wine before 9.0 (to try that path anywhere) |

</details>

Every other `MAC_LOADER_*` switch is in [docs/environment-variables.md](docs/environment-variables.md)
(written for the Windows builds; some rows describe upstream features).

### 🧠 Why it needs so much memory

The game is a Series S title and plans for 7.6 GB of its own, nearly all of the Mac's 8 GB.
mac-loader also keeps a second copy of what the GPU reads: textures in the GPU's format, the game's
buffers, and 4 MB chunks of other game memory (3.3 GB of those in one measured PC run). On a PC
those copies live in the graphics card; on a Mac they share the same RAM. Wine keeps the game's
main memory in a temporary file on macOS, so when RAM runs out macOS writes it to disk instead of
compressing it. The fix that keeps every texture and effect is letting the GPU read game memory
directly; the `host device: unified memory` log line says whether D3DMetal allows it. Details:
[docs/macos.md](docs/macos.md#why-it-needs-so-much-memory).

---

## 🦀 Running without Wine (in progress)

Wine works by pretending to be Windows for a whole Windows program. The plan here is smaller
and more direct: make Mac-Loader a real macOS program, and give the game's code only the Windows
functions it actually calls, rebuilt in Rust on top of macOS. Rosetta still runs the x86-64
code (Mac-Loader's and the game's) on Apple silicon. That runtime is **`crates/mac-loader-native`**.

**The game does not run this way yet.** Ordinary Windows programs already do, from start to
exit: programs that use the C runtime, programs that call Windows itself, and programs that
bring **DLLs of their own**. And **Mac-Loader itself is now a macOS program**: built for
`x86_64-apple-darwin`, it starts with no Wine, maps a Windows executable and binds its imports
to mac-loader-native and its own Xbox code. What it cannot do yet is draw: its Direct3D 12 calls
have nothing under them on macOS ([what is missing](#-what-is-not-done-yet)).

### 📊 Status at a glance

| | |
|---|---|
| 🧮 **Windows functions rebuilt** | **1,397**: 561 from `kernel32`/`kernelbase`/`ntdll`, 836 from the C runtime |
| 📝 **Rust written** | about 25,900 lines in `crates/mac-loader-native`, plus the shim that puts Mac-Loader on it (`crates/mac-loader-win32`, the vendored `windows` crates in `third_party/`) |
| 🧪 **Tests** | **96 on Linux, 97 on the Mac** (the extra one reads back what macOS really did with a thread's priority); all 96 pass on Linux. On the Mac, this round's first run passed 90 of 91 library tests, every new part included; the one failure was the test's own expectation (fixed), and the full run of the latest commit waits for a GitHub Mac runner |
| ▶️ **Windows programs that run with no Wine** | 3 programs and 3 DLLs: `hello.exe`, `winapi.exe`, `everything.exe` with `plugin.dll`, `extra.dll`, `refuse.dll` |
| 🍏 **Checked on an Apple silicon Mac** | Yes, on GitHub's Mac runners under Rosetta, every push to `main` |
| 🖥️ **Mac-Loader as a macOS program** | ✅ Builds for macOS with no Wine; `mac-loader --help`, `mac-loader inspect` and `mac-loader run` (map and bind) work on Linux; the Mac CI job builds it, runs the same and keeps the binary (`mac-loader-macos-native`) |
| 🎮 **The game** | ❌ Not yet: there is no Metal renderer, so D3D12 has nothing under it |

### 🧱 The idea in one picture

```text
   the game's own x86-64 code (the .exe you supply), and any DLLs it brings
            │  calls Windows functions: CreateThread, printf, VirtualAlloc, ReadFile ...
            ▼
   mac-loader-native: those functions, rebuilt in Rust            ◀── what is being built
     ├─ kernel32    threads, locks, waits, timers, the thread pool, completion
     │              ports, files, mappings, heaps, DLLs, resources        561 functions
     ├─ C runtime   printf, malloc, qsort, strings, math, setjmp, threads 836 functions
     └─ the floor   Windows memory, loading .exe and .dll files, TEB at gs,
                    Windows exceptions from macOS signals
            │  becomes
            ▼
   macOS: mmap, pthreads + QoS classes, signals, file descriptors
   (Rosetta runs all of it on Apple silicon)
```

Every function is written with Windows' calling convention (`extern "win64"`), so the game's
code calls it exactly as it would call the real one on Windows.

### 📈 How far it has come

| Step | What it made possible | Tests |
|---|---|---|
| 1. The floor | Windows memory rules over `mmap`, loading `.exe` files, threads with Windows' thread block at `gs`, Windows exceptions (`__try`/`__except`) from macOS signals | 42 |
| 2. The C runtime | The game's `printf`, `malloc`, `qsort`, strings, files, time and maths | +24 |
| 3. A whole program | `hello.exe` runs from start to exit, with no Wine and no Windows | +3 |
| 4. kernel32 | Programs that call Windows itself: threads, locks, events, waits, TLS, memory, heaps, files, clocks, modules | +18 |
| 5. **The rest of the Windows API (new)** | Waitable timers, timer queues, the thread pool, completion ports, overlapped and APC file I/O, file mappings, resources, **real DLL loading**, `_beginthreadex`, abandoned mutexes, and Mac tuning | +9 |
| **Total** | **1,397 Windows functions, about 25,900 lines of Rust** | **96** (97 on a Mac) |

### ✅ What works now

Everything below is written, has tests, and runs on Linux and on an Apple silicon Mac.

<details open>
<summary><b>🧠 Memory</b></summary>

- `VirtualAlloc`, `VirtualFree`, `VirtualProtect`, `VirtualQuery` with Windows' rules: reserve
  then commit, 64 KiB allocation granularity, 4 KiB pages (even though Apple silicon uses
  16 KiB pages), guard pages, write watching, placeholders (`VirtualAlloc2`, `MapViewOfFile3`).
- **File mappings (new):** `CreateFileMapping` over a file or over memory alone, named mappings
  found again with `OpenFileMapping`, `MapViewOfFile` and its variants, copy-on-write views,
  `FlushViewOfFile`. Two views of one mapping really are the same memory.
- Heaps: the process heap, private heaps, `HeapAlloc`/`ReAlloc`/`Size`/`Destroy`, and the old
  `LocalAlloc`/`GlobalAlloc`.

</details>

<details open>
<summary><b>📦 Programs and DLLs</b></summary>

- Loading Windows x64 executables: sections, relocations, imports, static TLS, exception tables.
- **Real DLL loading (new):** `LoadLibrary` finds a DLL beside the program (or in a directory
  added with `AddDllDirectory`/`SetDllDirectory`, or the current one, case ignored as on
  Windows), loads the DLLs it imports first, runs its `DllMain`, and tells it about every thread
  that starts and ends. `FreeLibrary` counts references, tells the DLL it is being unloaded and
  frees the DLLs it pulled in. DLLs a program *imports* load before it starts, with
  `DllMain(DLL_PROCESS_ATTACH)` told they are static imports, exactly as Windows does. A
  `DllMain` that returns FALSE fails the load with `ERROR_DLL_INIT_FAILED`.
- `GetModuleHandle`, `GetModuleFileName`, `GetProcAddress` (names, ordinals and forwarders),
  `DisableThreadLibraryCalls`, `LoadLibraryEx` with `LOAD_LIBRARY_AS_DATAFILE` and
  `AS_IMAGE_RESOURCE`.
- **Resources (new):** `FindResource(Ex)`, `LoadResource`, `LockResource`, `SizeofResource`, by
  name, by number or by `#123`, with Windows' language fallback (the language asked for, its
  neutral form, neutral, then US English).

</details>

<details open>
<summary><b>🧵 Threads, locks and waits</b></summary>

- Threads with Windows' thread block (TEB) at `gs`, Windows-style thread ids, suspend and
  resume, `ExitThread`, TLS and fiber-local storage with callbacks.
- **`_beginthreadex`, `_beginthread`, `_endthreadex` (new)**, the C runtime's way to start threads.
- Critical sections (with spin counts), SRW locks, condition variables, one-time init,
  `WaitOnAddress`, interlocked lists.
- Events, semaphores, mutexes, named objects, `WaitForSingleObject`/`MultipleObjects`, and
  `SignalObjectAndWait`.
- **Abandoned mutexes (new):** when a thread ends still holding a mutex, the next thread to
  take it gets `WAIT_ABANDONED_0`, as on Windows, instead of waiting forever.
- **Targeted wake-ups (new):** a signal wakes only the threads waiting on that object.
- **Alertable waits and APCs (new):** `QueueUserAPC`, `SleepEx`, and the `...Ex` waits return
  `WAIT_IO_COMPLETION` after running the calls queued for the thread.

</details>

<details open>
<summary><b>⏰ Timers and the thread pool (all new)</b></summary>

- Waitable timers: one-shot and periodic, manual and auto reset, with completion routines that
  run as APCs. One background service thread runs every timer in the process.
- Timer queues: `CreateTimerQueueTimer` and friends, with Windows' rules for deleting a timer
  whose callback is running.
- The thread pool, both the modern one (work, timers, waits and I/O objects, cleanup groups,
  "when the callback returns" actions, private pools) and the old one (`QueueUserWorkItem`,
  `RegisterWaitForSingleObject`). Its threads are real Windows threads, so DLLs and TLS see them.

</details>

<details open>
<summary><b>💾 Files and I/O</b></summary>

- `CreateFile`, `ReadFile`, `WriteFile`, sizes, positions, attributes, times, directories,
  `FindFirstFile`, paths, temporary files, the console.
- **I/O completion ports (new):** `CreateIoCompletionPort`, `GetQueuedCompletionStatus(Ex)`,
  `PostQueuedCompletionStatus`. A file tied to a port posts a packet when an overlapped read or
  write finishes, or calls back through a thread-pool I/O object.
- **`ReadFileEx` and `WriteFileEx` (new):** their completion routine runs at the thread's next
  alertable wait.

</details>

<details open>
<summary><b>🛡️ Exceptions, the C runtime, the system</b></summary>

- Windows exceptions from macOS signals: vectored handlers, `__try`/`__except`/`__finally`,
  unwinding through the program's own exception tables.
- The C runtime (`ucrtbase`, `api-ms-win-crt-*`, the C parts of `vcruntime140`): `printf` with
  Windows' formatting, `malloc`, strings, files, time, maths, locale basics, `setjmp`/`longjmp`.
- System information, clocks (`QueryPerformanceCounter`, file times from 1601), code pages,
  environment, errors and `FormatMessage`, `KUSER_SHARED_DATA`.

</details>

### ⏳ What is not done yet

Honest list, roughly in the order it matters for the game:

| Not yet | What it means |
|---|---|
| 🎨 **A Metal renderer** | The game draws through Direct3D 12. Replacing that with Apple's Metal is the largest single piece of work, and has not started. |
| 🖼️ **Windows, input, D3D12 under Mac-Loader** | Mac-Loader's own calls to `user32`, `gdi32`, D3D12/DXGI, HID and XInput reach stand-ins that fail the way the real function fails (`crates/mac-loader-win32`): no window, no controller, no device. The D3D12 ones are placeholders for the Metal backend. |
| 🧩 **Other system DLLs** | `user32`, `gdi32`, `advapi32`, `ole32`/COM, `dxgi`, `d3d12`, `xaudio2`, `ws2_32`, `bcrypt` and the rest are not there. A program that imports any of them is refused before it starts, with the list of what is missing. |
| ➕ **C++ runtime pieces** | C++ exceptions (`_CxxThrowException`, `__CxxFrameHandler4`) and `msvcp140`, the C++ standard library. |
| ⚡ **Truly asynchronous I/O** | Every read and write finishes before the call returns (then reports like Windows: event, port packet or APC). Correct, but a slow disk read blocks the calling thread. |
| 🔒 **Smaller gaps** | No `CreateProcess`; thread affinity is recorded but not applied (macOS has none); `SEC_IMAGE` mappings are refused. |
| 🧑‍💻 **A run on a real MacBook Neo** | Every Mac result so far comes from GitHub's Apple silicon runners. Nobody has run mac-loader-native on the target laptop yet. |

### 🍏 Tuned for the MacBook Neo

The MacBook Neo has 8 GB of memory shared by the CPU and GPU, two performance cores and four
efficiency cores. What mac-loader-native does about that:

| Tuning | Why |
|---|---|
| **Windows thread priorities become macOS QoS classes** | `THREAD_PRIORITY_HIGHEST` and above → *user-interactive*, normal → *user-initiated* (both run on the performance cores), below normal → *utility*, lowest, idle and background mode → *background* (efficiency cores). A game's render and audio threads, which it marks high, get the fast cores; its background streaming does not steal them. |
| **Our own timer and wait threads run at the top QoS class** | macOS lets the timers of low-priority threads drift to batch wake-ups and save power. The threads that fire the game's timers and thread-pool waits run at *user-interactive* so they fire on time. |
| **SRW locks spin before they sleep** | Like Windows' own. A lock held for a few hundred cycles is cheaper to wait out on another core than to sleep and be woken, which costs microseconds, more where Rosetta translates the system calls. Critical sections spin as the program asks (up to 4,000 rounds). |
| **Waits wake only who they should** | A signal wakes only the threads waiting on that object, not every waiting thread in the process, so no CPU time or battery is spent on threads that go straight back to sleep. |
| **The Mac's own `memcpy`** | `memcpy`, `memmove`, `memset` and `memcmp` are the system's optimised ones, not Rust loops. |
| **Built as one unit** | mac-loader-native is compiled as a single code-generation unit with link-time optimisation in release builds, so the compiler can inline across every Windows call. |
| **The game is told it has the Neo's machine** | `KUSER_SHARED_DATA` and the system calls report 8 GB of memory and the Mac's real number of cores. |

### 🗂️ Every part

| Part | State |
|---|---|
| Windows memory: `VirtualAlloc`/`Protect`/`Query`, placeholders, write watching, guard pages | ✅ Done, tested |
| Shared-memory sections and views, and `CreateFileMapping`/`MapViewOfFile` over them | ✅ Done, tested |
| Loading Windows executables: relocations, imports, TLS, exception tables | ✅ Done, tested |
| **Loading DLLs: search, imports, `DllMain`, thread notifications, `FreeLibrary`, data files** | ✅ Done, tested (new) |
| Threads: TEB/PEB at `gs`, per-thread TLS, TLS callbacks, `_beginthreadex` | ✅ Done, tested |
| Windows exceptions from macOS signals: vectored handlers, `__try`/`__except`/`__finally`, unwinding | ✅ Done, tested |
| Starting a program like Windows starts a process, `KUSER_SHARED_DATA` | ✅ Done, tested |
| The C runtime (`ucrtbase`, `api-ms-win-crt-*`, the C parts of `vcruntime140`): 836 functions | ✅ Done, tested (C++ exceptions and `msvcp140` not yet) |
| kernel32 / kernelbase / ntdll: 561 functions | ✅ Done, tested |
| **Waits with APCs, waitable timers, timer queues, the thread pool** | ✅ Done, tested (new) |
| **I/O completion ports, overlapped and APC file I/O** | ✅ Done, tested (new; I/O itself is synchronous) |
| **Resources** | ✅ Done, tested (new) |
| **Thread priorities as macOS QoS classes** | ✅ Done, tested on a Mac (new) |
| Running whole Windows programs natively (`run` example) | ✅ Three programs and three DLLs, on Linux and on an Apple silicon Mac |
| **Mac-Loader itself as a macOS program: every crate built for macOS, its Windows calls on mac-loader-native (`crates/mac-loader-win32`)** | ✅ Done (new): links and runs on Linux, built and run by the Mac CI job; windows, input and D3D12 are stand-ins |
| A Metal renderer in place of D3D12 | ❌ Not started (the largest part) |

### ▶️ Try it: Windows programs, running with no Wine

Three small Windows x64 console programs, and three DLLs, live in
`crates/mac-loader-native/tests/fixtures`. They were built with the Windows toolchain (clang for
`x86_64-pc-windows-msvc`, lld-link and llvm-rc) and are checked in, and mac-loader-native loads and
runs them like Windows would. On a Mac, add `--target x86_64-apple-darwin` after `run`
(Rosetta runs it).

**`everything.exe` (new) brings its own DLLs** and uses the rest of the Windows API: it imports
`plugin.dll`, loads `extra.dll` (which shares `plugin.dll`) and frees it, tries `refuse.dll`
(whose `DllMain` says no), reads resources in two languages, and runs timers, APCs, a completion
port, the thread pool, file mappings and `_beginthreadex`:

```bash
cargo run -p mac-loader-native --example run -- crates/mac-loader-native/tests/fixtures/everything.exe
```

```text
everything.exe: the rest of the Windows API, natively (DLLs, resources, timers, ports, the pool)
plugin.dll (imported): version 3; DllMain told of the process 1 time(s), as an import: yes
plugin.dll heard of a thread starting and ending: 1 and 1
extra.dll (LoadLibrary): extra_twice(21) = 42; GetModuleHandle("EXTRA.DLL") finds it: yes; its file name ends in extra.dll: yes; GetProcAddress(not_there) fails with 127
FreeLibrary(extra.dll): its DllMain heard of it: yes; GetModuleHandle then fails with 126; plugin.dll, which it shared, stays: yes
refuse.dll's DllMain says no: LoadLibrary fails with 1114; a DLL that is not there fails with 126
resources: GREETING "Hello from a resource" (21 bytes); in German "Hallo aus einer Ressource"; in French: none (1815); #101 of type "text": "an integer id, a custom type"
plugin.dll loaded for its resources: handle's low bits 2; PLUGINDATA "data inside plugin.dll"
waitable timer: its routine ran in an alertable SleepEx (WAIT_IO_COMPLETION, argument 7); periodic, signaled 3 times
QueueUserAPC to a thread waiting alertably: ran on that thread: yes; its wait returned WAIT_IO_COMPLETION
completion port: 100 packets from 4 threads, keys summing to 4950; an overlapped write and read came back as packets: key 7 and 7, 10 and 4 bytes ("6789"), their OVERLAPPEDs: yes; empty: FALSE with 258
ReadFileEx: its routine ran in SleepEx (WAIT_IO_COMPLETION) with error 0 and 4 bytes ("2345")
thread pool: 100 work callbacks, numbered as they ran, sum to 5050; a wait callback saw WAIT_OBJECT_0, a timed-out one WAIT_TIMEOUT; RegisterWaitForSingleObject's callback was told it timed out: yes
file mappings: two views of one named mapping share memory: yes; a view of the file reads "0123456789"; a view at offset 0x1000 fails with 1132
_beginthreadex: ended through _endthreadex(77), exit code 77; _beginthread's thread ran: yes
priorities: HIGHEST set, then GetThreadPriority 2; background mode on and off: yes; for another thread: 87; priority 99: 87
ExitProcess(0)
```

Every number is a check: 4950 is 0 + 1 + … + 99, so no packet was lost between four threads;
5050 means all 100 pool callbacks ran exactly once; 1114, 126, 127, 1132, 1815 and 87 are the
exact error codes Windows gives for those mistakes. It prints the same 17 lines every run (20
runs in a row, identical).

<details>
<summary><b><code>winapi.exe</code>: threads, locks, memory, files, modules</b> (click to open)</summary>

It imports 64 functions from `kernel32.dll`:

```bash
cargo run -p mac-loader-native --example run -- crates/mac-loader-native/tests/fixtures/winapi.exe
```

```text
winapi.exe: the Windows API, natively (kernel32 without Windows)
thread id is a multiple of 4: yes
threads: 4 x 10000 increments under a critical section = 40000; exit codes 100 101 102 103
SRW lock + condition variable: consumed 100 items, sum 5050
events and semaphores: a wait before the signal timed out (WAIT_TIMEOUT); 3 threads got through; InitOnce ran 1 time(s)
TLS: this thread 111, the other 222; FLS callback at its exit got 333
VirtualAlloc: reserved 1 MiB, committed 64 KiB, byte 42; read-only page faulted into __except (0xc0000005), region 0x1000 bytes
heaps: zeroed yes, HeapSize 100 then 1000 after HeapReAlloc; a private heap of 1000 blocks destroyed: yes
files: wrote 10 bytes, read "file" at offset 6, size 10; FindFirstFile found it: yes; deleted (error 2)
modules: GetModuleHandle(NULL) is the image: yes; kernel32 starts with MZ: yes; GetProcAddress works: yes; LoadLibrary(d3d12.dll) fails with 126
text: "héllo" is 6 UTF-16 units and 7 UTF-8 bytes (NULs counted); ABC vs abc ignoring case: equal
system: page 4096, granularity 65536, QPC 10000000 Hz; Sleep(30) took 30 ms or more: yes; environment: set by the program
ExitProcess(0)
```

40000 means no increment was lost between four threads, and `0xc0000005` is a real fault turned
into a Windows exception and caught by the program's own `__except`.

</details>

<details>
<summary><b><code>hello.exe</code>: the C runtime only</b> (click to open)</summary>

```bash
cargo run -p mac-loader-native --example run -- crates/mac-loader-native/tests/fixtures/hello.exe hi
```

```text
Hello from a Windows x64 program, running natively: no Wine, no Windows.
argv (2): [hello.exe] [hi]
qsort with the program's own comparator: 1 3 7 19 42 64 88
malloc + strcpy_s + strcat_s: "the heap and the secure string functions" (40 characters)
printf: -9000000000 | 0xdeadbeef | 1.4142135624 | 6.022141e+23 | wide text |  99.5%
rand after srand(1): 41 18467 (the numbers Windows gives)
time: 2026-12-09 19:21:28 UTC
getenv("HOME"): /root
SEH: __except caught the null-pointer write (exception code 0xc0000005)
atexit: goodbye from the Windows side
```

</details>

### ▶️ Try it: Mac-Loader itself, with no Wine

Download **`mac-loader-macos-native`** from the latest
[Native port run](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/native.yml)
(an x86-64 macOS binary; Rosetta runs it), or build it on a Mac:

```bash
cargo build --release -p mac-loader --target x86_64-apple-darwin
```

```bash
mkdir -p no-shaders
```

```bash
MAC_LOADER_SHADER_REPLACE=no-shaders target/x86_64-apple-darwin/release/mac-loader run crates/mac-loader-native/tests/fixtures/hello.exe
```

It maps the program and binds every import (`bound hello.exe: 3 hle, 20 host, 0 title, 0
missing`). `--execute` goes on into Mac-Loader's start-up for a title, and for a test program stops
where Mac-Loader looks for the game's own code. On Linux the same build is
`RUSTFLAGS="--cfg mac_loader_native" cargo build -p mac-loader`.

### 🧪 Tests

The **Native port** workflow (`.github/workflows/native.yml`) runs on every push to `main`. It
runs the whole suite on Linux (debug and release) and on an Apple silicon Mac as an x86-64
program under Rosetta, then runs `hello.exe`, `winapi.exe` and `everything.exe` on both, then
builds Mac-Loader itself as a native program on both, tests the shim (`mac-loader-win32`) and runs Mac-Loader on
`hello.exe`; the Mac job keeps the binary as `mac-loader-macos-native`. The
Mac job has one extra test: it sets a thread's Windows priority and asks macOS which QoS class
the thread really got. On its first run it caught a mistake in the test itself, and showed that
macOS gives each priority exactly the class mac-loader-native asks for. To run them on your own Mac (Rosetta installed:
`softwareupdate --install-rosetta --agree-to-license`):

```bash
rustup target add x86_64-apple-darwin
```

```bash
cargo test -p mac-loader-native --target x86_64-apple-darwin
```

How it works, what is left and the known caveats: **[docs/native-macos.md](docs/native-macos.md)**.

---

## 🔍 Interesting things we found along the way

Rebuilding Windows one function at a time means meeting all its odd corners. A few favourites:

- 🧵 **Windows thread ids are multiples of 4.** They come from the same table as handles, which
  counts in fours. macOS thread ids are 64-bit numbers and Linux's are small process ids, so
  mac-loader-native hands out Windows-style ids itself, from `0x100` up. `winapi.exe` checks it.
- 🚪 **`ExitThread` does not clean up, on purpose.** Windows ends a thread on the spot: no
  destructors, no `__finally` blocks. mac-loader-native copies that by jumping straight back to where
  the thread started, past every frame of the program's code, instead of unwinding.
- 📅 **Windows counts time from 1 January 1601.** That year starts a 400-year cycle of the
  Gregorian calendar, which keeps the leap-year maths simple (and it was a Monday). A Windows
  file time counts 100-nanosecond steps from there; the Unix start, 1970, is
  116,444,736,000,000,000 steps later.
- 🔡 **Windows sorts `a` before `A`.** Its language-aware string comparison puts lowercase
  first, the opposite of character-code order, where `A` is 65 and `a` is 97.
- 🎲 **Same seed, same "random" numbers.** Windows' `rand()` after `srand(1)` gives 41, then
  18467. mac-loader-native uses the same formula, so a game that seeds its randomness gets exactly
  what it would get on Windows.
- 🪤 **A bug in the test, not in the emulator.** The first `winapi.exe` hung. It signalled an
  auto-reset event three times before anyone was waiting, and an event remembers only one
  signal. It would have hung on real Windows too. It now uses a semaphore, which counts.
- 🕳️ **macOS keeps the first 4 GiB of every program empty** (`__PAGEZERO`), and Windows' shared
  clock page sits at `0x7ffe0000`, right inside it. Mac-Loader must be linked with a smaller page zero
  for that address to be free.
- 🍏 **macOS is not Linux**, as the first Mac CI run showed: `shm_open` refuses the
  close-on-exec flag, shared memory cannot be mapped copy-on-write, and the smallest signal stack
  macOS accepts is 32 KiB, while Rust gives Linux threads 8 KiB, too little for a debug build's
  crash handler.
- 🖨️ **Windows prints things its own way.** `printf("%p")` gives 16 uppercase digits with no
  `0x`, and the "not a number" from 0/0 prints as `-nan(ind)`. The C runtime copies both.
- 🖥️ **"Are you a console?" is answered by failing.** The C runtime asks `GetConsoleMode`; when
  output goes to a file or a pipe the call fails, and that failure is the answer.
- 🎭 **Fake DLLs with real headers.** Programs check that `GetModuleHandle("kernel32")` points at
  memory starting with `MZ`, the two letters every Windows executable starts with. mac-loader-native
  gives each system DLL a page with a made-up header, and `GetProcAddress` looks the names up in
  Rust tables.
- 🧬 **Byte-identical rebuilds.** Adding `winapi.exe` changed the fixture build script, but
  `title.exe` and `hello.exe` came out the same, byte for byte: clang and lld-link build the
  same program the same way every time.
- ⚡ **Rosetta's AVX depends on the macOS version.** Rosetta runs AVX and AVX2 from macOS 15 on,
  so `IsProcessorFeaturePresent` asks the CPU at run time instead of trusting a fixed list.
- 🚦 **Sometimes the Mac tests wait for a free Mac.** GitHub's Apple silicon runners were full
  for two pushes in a row ("not acquired by Runner of type hosted"), which shows as a red ✗ with
  no test run at all. On the third push a Mac was free, and everything passed first time.
- 🧩 **4 KiB pages on a 16 KiB Mac.** Apple silicon Macs use 16 KiB memory pages, but Windows
  programs expect 4 KiB ones. The tests that protect one 4 KiB page at a time pass on the Mac,
  so the x86-64 process Rosetta runs works at 4 KiB granularity.

- 📦 **A DLL with nothing to move.** The first `LoadLibrary` of `extra.dll` failed: it wanted
  the same address as `plugin.dll` and had no relocation table, so the loader thought it could not
  move. But lld-link leaves the table out when nothing in a DLL holds an address. Windows only
  refuses to move a DLL whose header says its relocations were *stripped*; mac-loader-native now
  follows the same rule.
- 📬 **`DllMain` knows how it was loaded.** Its third argument, documented as "reserved", is
  non-null when the DLL came in through the program's imports and null for `LoadLibrary`.
  `plugin.dll` checks it, and mac-loader-native passes it the same way.
- 🔁 **`DisableThreadLibraryCalls` runs too early to just work.** DLLs call it from inside
  `DllMain(DLL_PROCESS_ATTACH)`, before a loader would have signed them up for thread
  notifications. So the loader asks again once `DllMain` returns.
- 🔑 **"All access" includes "copy".** `FILE_MAP_ALL_ACCESS` is `0xF001F`, and its lowest bit is
  `FILE_MAP_COPY`. Check for copy-on-write first and every "all access" view would become a
  private copy; the write bit has to be checked first.
- 🏷️ **A handle that is not quite an address.** A DLL loaded only for its resources
  (`LOAD_LIBRARY_AS_IMAGE_RESOURCE`) comes back with the low bits set (`…02`), so code can tell
  it apart from a DLL whose code may run. Every resource function masks them off.
- ⏰ **macOS lets timers drift on purpose.** To batch wake-ups and save battery, macOS gives
  the timers of low-priority (low-QoS) threads more slack. The threads that fire the game's
  timers run at the highest class so they fire on time.
- 🎯 **One wake per waiter.** The first wait system woke every waiting thread on every signal,
  and each went back to sleep if the signal was not for it. Now each object knows exactly who
  is waiting on it, which matters on a laptop with only two fast cores.

More of these, with the details and where they live in the code, are in
**[HANDOFF.md](HANDOFF.md#-field-notes-interesting-things-found-along-the-way)**.

---

## 🪟 On Windows?

Use the upstream **[larp-amd release](https://github.com/iceboerg00/larp-amd/releases/latest)**,
which this fork is based on. On a PC the Mac changes stay off, so this fork behaves like it.

## 🏗️ Building from source

Windows 10/11 x64, Rust (`rust-toolchain.toml` picks the version), Visual Studio 2022 C++
build tools and the Windows SDK (`dxc.exe`):

```powershell
cargo build --release -p mac-loader
```

Or let GitHub build it: the **Mac kit** workflow (`.github/workflows/mac-kit.yml`) does this on
every push. The native runtime builds anywhere with Rust on x86-64 Linux or macOS:
`cargo test -p mac-loader-native`.

> ⚠️ **Never run commands or scripts posted in issue comments**, especially lines with
> `iex`, `irm`, `curl | sh` or `powershell`. Real fixes come as commits in this repository.

---

## 🙏 Credits and license

- **Mac port: [A6thGraderFr](https://github.com/A6thGraderFr)**, who made this fork: the Mac
  support under Wine, the free-Wine (no CrossOver) path, the Mac kit, and the no-Wine native
  runtime in `crates/mac-loader-native` (its memory, loader, threads, exceptions, C runtime and
  kernel32).
- **[larp-amd](https://github.com/iceboerg00/larp-amd)**, **[Mac-Loader](https://github.com/larpcity/larp)**
  and the **[gamingwithhomie/larp](https://github.com/gamingwithhomie/larp)** fork, with their contributors.
- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and contributors, the base of Mac-Loader.
- **[Darner](https://github.com/tyr0nsur/Darner)** (DualSense, button prompts, mouse camera) and
  **MrEikka/jaxe** (RX 6000 fixes).

Licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE).
