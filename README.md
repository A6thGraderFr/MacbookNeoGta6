<div align="center">

# 🍎 Mac-Loader

**Xbox Series titles as a real macOS program: no Wine, no Windows.**<br>
**Aimed at the 8 GB MacBook Neo (A18 Pro: 2 performance + 4 efficiency cores).**

[![Native port](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/native.yml/badge.svg)](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/native.yml)
![macOS 15+](https://img.shields.io/badge/macOS-15%2B-black?logo=apple)
![Apple silicon](https://img.shields.io/badge/Apple%20silicon-Rosetta%202-555?logo=apple)
![Mac only](https://img.shields.io/badge/platform-Mac%20only-lightgrey?logo=apple)
![Rust](https://img.shields.io/badge/Rust-265k%20lines-orange?logo=rust)
![Windows functions rebuilt](https://img.shields.io/badge/Windows%20functions%20rebuilt-1%2C397-2ea44f)
![Tests](https://img.shields.io/badge/tests-460%20passing-2ea44f)
![Metal backend](https://img.shields.io/badge/Metal%20backend-3%20of%206%20steps%20written-blue?logo=apple)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)

Mac port by **[A6thGraderFr](https://github.com/A6thGraderFr)**

[What it is](#-what-mac-loader-is) · [Which step we are on](#-the-metal-backend-which-step-we-are-on) · [Where it stands](#-where-it-stands-december-2026) ·
[How it works](#%EF%B8%8F-how-it-works-the-whole-machine) · [A call's journey](#-the-journey-of-one-windows-call) ·
[Try it](#%EF%B8%8F-try-it) · [The Metal backend](#-the-metal-backend-mac-loaders-plan) · [The game window](#-the-game-window-new) ·
[Things we found](#-interesting-things-we-found-along-the-way) · [Handoff](HANDOFF.md)

</div>

---

## 🍎 What Mac-Loader is

Mac-Loader runs an Xbox Series game's own x86-64 machine code inside a macOS program, on an
Apple silicon Mac, with **no Wine and no Windows anywhere**. It started life as a fork of
**larp** (by way of larp-amd), a compatibility layer that ran those games on Windows PCs. It has
been rebuilt, layer by layer, into something that needs only a Mac.

The trick that makes it possible at all: an Xbox Series executable is an ordinary Windows x64
program (a PE32+ file) built for an AMD Zen 2 CPU. Apple's **Rosetta 2** already translates
x86-64 code to Apple silicon on the fly. So the game's code can run on a Mac *as it is*, as long
as something answers every call it makes to "the operating system". On an Xbox those calls go
to the console's flavour of Windows. Here they go to Mac-Loader:

- the **Xbox-only parts** (the console's memory model, its storage, its input, its audio
  engine, its graphics extensions) are answered by Mac-Loader's high-level emulation, written
  over many months upstream and kept here;
- the **ordinary Windows parts** (threads, locks, files, memory, DLLs, the C runtime) are
  answered by **`mac-loader-native`**, about 26,000 lines of Rust that rebuild **1,397 Windows
  functions** over macOS's own `mmap`, pthreads, signals and file descriptors;
- and since this round, **Mac-Loader's own code** reaches Windows the same way, through a small
  shim, **`mac-loader-win32`**. So the whole program is a macOS program, not just the game's
  part of it.

> ⚠️ **No game picture yet.** The game draws with Direct3D 12. macOS has no Direct3D, so
> Mac-Loader is writing the Metal backend that takes its place, in six steps
> ([the plan](#-the-metal-backend-mac-loaders-plan)). Three are written: **the game window**, a
> real Mac window with a Metal layer; **the device and the screen**, a Direct3D 12 device,
> queue and swap chain made of Metal that can clear a frame and show it; and **memory**:
> buffers, textures, heaps, descriptors, root signatures and copies. Until shaders and draws
> come (steps 4 and 5), Mac-Loader starts, maps the game, binds every import and runs its
> start-up, but cannot draw the game's frames.
> Even then, don't expect playable frame rates: the game was made for a console with 10 GB of
> memory and a GPU about twice as fast as the Neo's.

### 🎯 The Metal backend: which step we are on

**Step 4 of 6 is next.** Steps 1 to 3 are written; step 1 has also been seen working on a Mac.

```text
 ✅ 1 window ─▶ ✅ 2 device + screen ─▶ ✅ 3 memory ─▶ 👉 4 shaders ─▶ ⬜ 5 command lists ─▶ ⬜ 6 the rest
```

| Step | What it gives | Status |
|---|---|---|
| 1 | **The game window**: a real Mac window with a Metal layer, the Mac's keys and mouse as Windows messages | ✅ **Done**, seen working on a Mac (CI) |
| 2 | **The device and the screen**: Direct3D 12 and DXGI made of Metal, up to a frame cleared and shown | ✅ **Written**, builds for the Mac; ⏳ its first run on a Mac's GPU is still to come |
| 3 | **Memory**: buffers, textures, heaps, descriptors, samplers, root signatures, copies | ✅ **Written**, builds for the Mac; ⏳ its first run on a Mac's GPU is still to come |
| **4** | **Shaders**: the game's shaders through Apple's Metal Shader Converter; pipeline states | 👉 **Next: the step we are on** |
| 5 | **Command lists**: draws, dispatches, barriers, queries: the first game picture | ⬜ Not started |
| 6 | **The rest**: mesh shaders, ray tracing, frame pacing | ⬜ Not started |

"Seen working on a Mac" means GitHub's Apple silicon runner ran it. Steps 2 and 3 run there in
the Native port workflow's Mac job, on each push to `main` that touches code
([tests and CI](#-tests-and-ci)); this page will say when they have been seen.

**This repository contains no game files, code or assets.** You supply your own. Not affiliated
with or endorsed by any game developer or publisher.

---

## 📍 Where it stands (December 2026)

| | State |
|---|---|
| 🖥️ **Mac-Loader as a macOS program** | ✅ **Every crate builds for macOS, and it runs on a Mac.** The binary is `mac-loader`, an x86-64 macOS program that Rosetta runs. On GitHub's Apple silicon runner it linked (`Mach-O 64-bit executable x86_64`), then inspected, mapped and bound a Windows program exactly as on Linux. CI keeps it as a download (`mac-loader-macos-native`). |
| 🦀 **The Windows API, rebuilt** (`mac-loader-native`) | ✅ 1,397 functions (561 from kernel32/kernelbase/ntdll, 836 from the C runtime): DLL loading, threads, timers, the thread pool, completion ports, exceptions. Tested on Linux and on an Apple silicon Mac. |
| 🔌 **Mac-Loader's own Windows calls** (`mac-loader-win32`) | ✅ All 176 symbols its link asks for: 74 thunks into `mac-loader-native`, 62 stand-ins, 40 written for macOS (the keyboard, the game window and the GPU's front door among them). |
| 📦 **Loading a Windows program** | ✅ `mac-loader run` maps it, binds every import (to Mac-Loader's Xbox code, to `mac-loader-native`, or to the program's own DLLs) and goes on into a title's start-up. |
| 🧪 **Tests** | ✅ **460 passing, 0 failing** across the whole workspace in the native build. |
| 🎨 **Graphics (Metal)** | 🚧 **Being written here now**: steps 1 to 3 of six written, **step 4 (shaders) next** ([where we are](#-the-metal-backend-which-step-we-are-on)). Step 1, the game window, is done and seen on a Mac. Step 2, the device and the screen: `D3D12CreateDevice` gives a Metal device, DXGI a swap chain over the game window, and a frame can be cleared and shown (`--example clear`). **Step 3, memory, is new:** buffers, textures and heaps over Metal, descriptors, samplers, root signatures and copies. Steps 2 and 3 build for the Mac; the Mac CI job is the first to run them on a GPU. Shaders and draws (steps 4 and 5) still answer "not implemented". |
| 🪟 **The game window** | ✅ **New:** an `NSWindow` with a `CAMetalLayer`, made when the GPU layer or the title asks Windows for one. The Mac's keys, mouse, focus, resizing and close button reach the window as the Windows messages it expects ([the game window](#-the-game-window-new)). |
| ⌨️ **Keyboard** | ✅ Read from macOS itself: from the game window's own key events once it exists (no permission needed), from Quartz before. The default keys drive the title's stand-in pad: WASD move, I/J/K/L look, Enter and Backspace for A and B ([controls](#%EF%B8%8F-controls-on-the-mac)). |
| 🧱 **The title's low memory** | ✅ **Seen on a Mac:** the program keeps one page of page zero instead of macOS' 4 GiB, so the title's 32-bit allocations have room. On the Apple silicon CI runner its 512 MiB cushion was reserved below 4 GiB, and a program's start-up ran (`run --execute`) for the first time on a Mac. |
| 🎮 **Controllers, the mouse look, fonts** | ⏳ Stand-ins: no controller, no raw mouse input, no system font yet. |
| 🪟 **Windows** | ❌ No longer a target. Mac-Loader is Mac only; the Windows build is not made or tested any more. |

### 📊 The numbers

| | |
|---|---|
| 🧮 Windows functions rebuilt in Rust | **1,397** (561 + 836) |
| 🔌 Windows symbols under Mac-Loader's own code | **176** (74 forwarded, 62 stand-ins, 40 written here) |
| 📝 Rust in the project | **about 265,000 lines** in 14 crates. The GPU layer alone is 117,000; the shader translator 48,000; the Xbox emulation 28,000; the native runtime 26,000. |
| 🧪 Tests | **460** in the native build (Linux), plus the Mac job's run of the runtime, the shim and three Windows programs under Rosetta, and the Metal backend's 16 GPU tests |
| ▶️ Windows programs that run with no Wine | 3 programs and 3 DLLs: `hello.exe`, `winapi.exe`, and `everything.exe` with `plugin.dll`, `extra.dll`, `refuse.dll` |
| 📏 What one call through the shim costs | about a dozen instructions on the fast path: a table load, one check, the argument moves, the call |

### 🛤️ How it got here

| When | Step | What it made possible |
|---|---|---|
| Early December | 🍷 **The Wine road** | The Windows build started under Wine + Apple's D3DMetal, tuned for 8 GB, with a one-click Mac kit. Never confirmed on a Mac; now retired. |
| Layer 1 | 🧱 **The floor** | Windows memory over `mmap`, loading `.exe` files, the thread block at `gs`, Windows exceptions from macOS signals (42 tests) |
| Layer 2 | 📚 **The C runtime** | The game's `printf`, `malloc`, `qsort`, strings, files, time and maths (836 functions) |
| Layer 3 | ▶️ **A whole program** | `hello.exe` runs from start to exit with no Wine and no Windows |
| Layer 4 | 🧵 **kernel32** | Programs that call Windows itself: threads, locks, events, waits, memory, heaps, files, modules (561 functions) |
| Layer 5 | 🧩 **The rest of the API** | Timers, the thread pool, completion ports, APCs, file mappings, resources, real DLL loading, abandoned mutexes, QoS tuning |
| **This round** | 🖥️ **Mac-Loader itself on macOS** | Every crate built for macOS; the Win32 shim; portable assembly; one calling convention everywhere; the rename to Mac-Loader; Mac only; a faster shim |
| Then | ⌨️ **The keyboard and low memory** | Keys from macOS itself; one page of page zero, so the title's 32-bit allocations fit below 4 GiB |
| Then | 🪟 **Metal, step 1: the game window** | A real Mac window with a Metal layer; AppKit on the main thread; the Mac's events as Windows messages |
| Then | 🎨 **Metal, step 2: the device and the screen** | Direct3D 12 and DXGI made of Metal: the device, queues, fences, a swap chain over the window, a frame cleared and shown |
| **Now** | 📦 **Metal, step 3: memory** | Buffers, textures and heaps over Metal; descriptors, samplers and root signatures; copies between them |
| Next | 🎨 **Metal, steps 4 to 6** | Shaders, command lists, then mesh shaders and ray tracing: the game's picture |

---

## 🗺️ How it works: the whole machine

```text
 ┌──────────────────────────────────────────────────────────────────────────────┐
 │  the game's own x86-64 code (the .exe you supply) and the DLLs it brings     │
 └───────┬───────────────────────────────┬──────────────────────────┬───────────┘
         │ Xbox calls                    │ Windows calls            │ D3D12 calls
         │ (memory, storage, input,      │ (CreateThread, ReadFile, │ (draws, copies,
         │  audio, GPU extensions)       │  VirtualAlloc, printf…)  │  shaders)
         ▼                               │                          ▼
 ┌───────────────────────────────┐       │          ┌───────────────────────────────┐
 │ mac-loader-hle                │       │          │ mac-loader-gpu                │
 │  the console's system,        │       │          │  the console GPU's work,      │
 │  emulated at high level       │       │          │  rebuilt for a PC GPU         │
 │ mac-loader-loader             │       │          │ mac-loader-shader             │
 │  maps the title, binds its    │       │          │  translates the console's     │
 │  imports, hooks its code      │       │          │  shaders (RDNA 2 → DXIL)      │
 └───────────────┬───────────────┘       │          └───────────────┬───────────────┘
                 │ Windows calls of      │                          │ D3D12 / DXGI
                 │ Mac-Loader's own      │                          ▼
                 ▼                       │          ┌───────────────────────────────┐
 ┌───────────────────────────────┐       │          │  🎨 THE METAL BACKEND          │
 │ mac-loader-win32  (the shim)  │       │          │  written here, step by step:  │
 │  C convention → Windows' one; │       │          │  window, device and memory    │
 │  stand-ins for the rest       │       │          │  written; shaders come next   │
 └───────────────┬───────────────┘       │          └───────────────────────────────┘
                 ▼                       ▼
 ┌──────────────────────────────────────────────────────────────────────────────┐
 │ mac-loader-native: Windows, rebuilt in Rust                                  │
 │   kernel32   threads, locks, waits, timers, thread pool, completion ports,   │
 │              files, mappings, heaps, DLLs, resources          561 functions  │
 │   C runtime  printf, malloc, qsort, strings, maths, setjmp    836 functions  │
 │   the floor  Windows memory over mmap, PE loading, TEB at gs, exceptions     │
 └──────────────────────────────────────┬───────────────────────────────────────┘
                                        ▼
 ┌──────────────────────────────────────────────────────────────────────────────┐
 │ macOS: mmap, pthreads with QoS classes, signals, file descriptors, Mach      │
 │ Rosetta 2 translates all of the x86-64 code above to Apple silicon           │
 └──────────────────────────────────────────────────────────────────────────────┘
```

Two things in that picture are easy to miss:

1. **The game and Mac-Loader share one Windows.** When the game calls `VirtualAlloc`, it reaches
   `mac-loader-native` directly. When Mac-Loader's own Xbox code calls `VirtualAlloc` (to build
   the console's memory map, say), it goes through the shim and lands in the *same* function.
   One memory map, one handle table, one set of threads. Nothing is translated twice.
2. **Rosetta translates everything.** Mac-Loader is an x86-64 program, not an Apple silicon
   one, because it runs the game's x86-64 code in its own process and hooks into it with x86-64
   assembly. Rosetta translates Mac-Loader and the game alike: ahead of time where it can, on
   the fly where it must.

### 🧱 The crates

| Crate | Lines | What it is |
|---|---:|---|
| `apps/mac-loader` | 12,600 | The program: the command line, `run`, the hooks into the title's code, mods, logs |
| `mac-loader-gpu` | 117,400 | The console GPU's work, rebuilt on Direct3D 12 (the part the Metal backend replaces) |
| `mac-loader-shader` | 47,900 | Translates the console's RDNA 2 shaders |
| `mac-loader-hle` | 28,200 | The console's system, emulated: memory, storage, input, audio, the title's lifecycle |
| `mac-loader-native` | 25,900 | **Windows, rebuilt over macOS**: memory, PE loading, threads, exceptions, kernel32, the C runtime |
| `mac-loader-game` | 7,400 | Game-specific additions: button prompts, controller layouts |
| `mac-loader-formats` | 5,900 | The console's file formats |
| `mac-loader-loader` | 5,600 | Maps the title, binds its imports, finds and patches its functions |
| `mac-loader-core` | 1,300 | Shared plumbing: settings, logging, languages, portable assembly helpers |
| `mac-loader-metal` | 8,600 | **The Metal backend** (new): Direct3D 12 and DXGI as Rust objects over Metal, under the GPU layer |
| `mac-loader-win32` | 2,800 | **The shim**: every Windows symbol Mac-Loader's own code imports, the keyboard, the game window, the GPU's front door |
| `mac-loader-pe` | 600 | Reads PE files |
| `mac-loader-tracy` | 500 | Optional profiler hooks |
| `mac-loader-pipeline` | 100 | Pipeline bookkeeping |
| `third_party/` | — | Microsoft's `windows-rs` crates, patched so their types exist on macOS ([why](third_party/README.md)) |

---

## 🔁 The journey of one Windows call

Here is what happens, instruction by instruction, when Mac-Loader's own Rust code calls
`GetCurrentThreadId()` on a Mac. It is the whole idea of the shim in miniature.

**1. The Rust side.** Mac-Loader's crates call Windows through Microsoft's `windows-sys` and
`windows` crates. On Windows those link against `kernel32.dll`. Off Windows, their `link!`
macro turns every function into a plain C symbol, `extern "C" { fn GetCurrentThreadId() -> u32; }`.
So the call compiles to `call _GetCurrentThreadId` with **the C calling convention** (System V),
which puts arguments in `rdi, rsi, rdx, rcx, r8, r9`.

**2. The thunk.** `mac-loader-win32` defines `_GetCurrentThreadId` in assembly, two
instructions long:

```asm
_GetCurrentThreadId:
    mov  eax, 15              ; its index in the shim's table
    jmp  forward
```

**3. The fast path.** `forward` loads the real function's address from a table that
`mac_loader_win32::init()` filled at start-up and checks that the thread has a Windows thread
block (TEB). Then it moves the arguments to where **Windows' calling convention** wants them and
makes the call:

```asm
forward:
    lea  r11, [rip + TARGETS]
    mov  r11, [r11 + rax*8]       ; mac-loader-native's GetCurrentThreadId
    test r11, r11
    jz   slow                     ; not looked up yet
    cmp  qword ptr gs:[0x30], 0   ; does this thread have a TEB?
    je   slow
    push rbp
    mov  rbp, rsp
    sub  rsp, 0x60                ; 32 bytes of shadow space + 8 stack arguments
    mov  [rsp+0x20], r8           ; argument 5 → stack
    mov  [rsp+0x28], r9           ; argument 6 → stack
    ...                           ; arguments 7 to 12 copied up from the caller's stack
    mov  r9, rcx                  ; argument 4
    mov  r8, rdx                  ; argument 3
    mov  rdx, rsi                 ; argument 2
    mov  rcx, rdi                 ; argument 1
    call r11
    leave
    ret
```

| Argument | C convention (macOS) | Windows x64 convention |
|---|---|---|
| 1st | `rdi` | `rcx` |
| 2nd | `rsi` | `rdx` |
| 3rd | `rdx` | `r8` |
| 4th | `rcx` | `r9` |
| 5th, 6th | `r8`, `r9` | the stack, above 32 bytes of "shadow space" |
| 7th and up | the stack | the stack |
| Kept by the callee | `rbx rbp r12–r15` | the same, **plus `rsi rdi xmm6–xmm15`** |

That last row is why nothing needs saving around the call: Windows' convention keeps *more*
registers than the C one does, so the C caller finds everything it expects.

**4. The real function.** `mac-loader-native`'s `GetCurrentThreadId` is written
`extern "win64"`, the same convention the game uses, so the game and the shim reach the very
same code. It returns a Windows-style thread id (a multiple of 4; the field notes explain why)
in `eax`, where both conventions put the result.

**5. The slow path** runs at most once per function and once per thread. It saves the
arguments, gives a thread it has never seen a TEB of its own (Windows gives every thread one),
looks the function up if needed, and joins the fast path.

Most of the other symbols (62) are **stand-ins**: `mov edi, index; jmp missing`. `missing` logs the first
call (`mac-loader-win32: D3DCompile is not there in the native macOS build (returns 0x80004001)`),
sets `ERROR_CALL_NOT_IMPLEMENTED`, and returns exactly what the real function returns when it
fails. So Mac-Loader's code takes the path it already has for "that did not work".

<details>
<summary><b>All 74 functions forwarded to mac-loader-native</b> (click to open)</summary>

`AddVectoredExceptionHandler`, `CancelIoEx`, `CloseHandle`, `CreateEventW`, `CreateFileMappingW`, `CreateFileW`, `DebugBreak`, `DisableThreadLibraryCalls`, `DuplicateHandle`, `FlushInstructionCache`, `FreeLibrary`, `GetCurrentProcess`, `GetCurrentProcessId`, `GetCurrentProcessorNumber`, `GetCurrentThread`, `GetCurrentThreadId`, `GetCurrentThreadStackLimits`, `GetDiskFreeSpaceExW`, `GetLastError`, `GetLogicalDrives`, `GetModuleFileNameA`, `GetModuleFileNameW`, `GetModuleHandleA`, `GetModuleHandleExW`, `GetModuleHandleW`, `GetOverlappedResult`, `GetOverlappedResultEx`, `GetPhysicallyInstalledSystemMemory`, `GetProcAddress`, `GetProcessHeap`, `GetProcessTimes`, `GetSystemInfo`, `GetSystemTimePreciseAsFileTime`, `GetThreadDescription`, `GetWriteWatch`, `GlobalMemoryStatusEx`, `HeapAlloc`, `HeapFree`, `IsDebuggerPresent`, `K32GetProcessMemoryInfo`, `LoadLibraryExA`, `LoadLibraryExW`, `LoadLibraryW`, `LocalFree`, `MapViewOfFileEx`, `MultiByteToWideChar`, `OpenThread`, `QueryPerformanceCounter`, `ReadFile`, `ResetWriteWatch`, `ResumeThread`, `RtlCaptureStackBackTrace`, `RtlLookupFunctionEntry`, `RtlVirtualUnwind`, `SetEvent`, `SetLastError`, `SetProcessWorkingSetSize`, `SetThreadPriority`, `SetUnhandledExceptionFilter`, `Sleep`, `SuspendThread`, `TerminateProcess`, `TerminateThread`, `UnmapViewOfFile`, `VirtualAlloc`, `VirtualAlloc2`, `VirtualFree`, `VirtualLock`, `VirtualProtect`, `VirtualQuery`, `VirtualQueryEx`, `VirtualUnlock`, `WaitForSingleObject`, `WriteFile`

</details>

<details>
<summary><b>All 62 stand-ins, by what they answer</b> (click to open)</summary>

| Answer | Functions |
|---|---|
| `E_NOTIMPL` (Direct3D 12's debug layer and run-time compiler, COM marshaling, window chrome) | `CoCreateFreeThreadedMarshaler`, `D3D12GetDebugInterface`, `D3DCompile`, `DwmSetWindowAttribute`, `GetDpiForMonitor` |
| `INVALID_HANDLE_VALUE` | `CreateToolhelp32Snapshot`, `DialogBoxIndirectParamW`, `PowerCreateRequest`, `SetupDiGetClassDevsW` |
| `ERROR_DEVICE_NOT_CONNECTED` (no controller) | `XInputGetState`, `XInputSetState` |
| `GDI_ERROR` (no system font) | `GetGlyphIndicesW`, `GetGlyphOutlineW` |
| `STATUS_NOT_IMPLEMENTED` | `NtQueryInformationThread` |
| `HIDP_STATUS_INVALID_PREPARSED_DATA` | `HidP_GetCaps` |
| `ERROR_FILE_NOT_FOUND` (no registry) | `RegGetValueW` |
| `TRUE` (nothing to enumerate) | `EnumWindows` |
| `0`, `FALSE` or null (window placement, the cursor, GDI, HID, power, thread snapshots) | `ClientToScreen`, `ClipCursor`, `CreateCompatibleDC`, `CreateFontW`, `CreateWindowExA`, `DeleteDC`, `DeleteObject`, `EndDialog`, `GetDlgItem`, `GetMonitorInfoW`, `GetParent`, `GetProcessWorkingSetSize`, `GetRawInputData`, `GetSystemFirmwareTable`, `GetThreadContext`, `GetWindowPlacement`, `GetWindowTextLengthW`, `GetWindowTextW`, `HidD_FreePreparsedData`, `HidD_GetAttributes`, `HidD_GetFeature`, `HidD_GetHidGuid`, `HidD_GetPreparsedData`, `HidD_GetSerialNumberString`, `InternalGetWindowText`, `K32GetPerformanceInfo`, `K32QueryWorkingSetEx`, `MonitorFromWindow`, `PowerClearRequest`, `PowerSetRequest`, `RegisterRawInputDevices`, `SelectObject`, `SetCursor`, `SetFocus`, `SetThreadDpiAwarenessContext`, `SetWindowPlacement`, `SetWindowPos`, `SetupDiDestroyDeviceInfoList`, `SetupDiEnumDeviceInterfaces`, `SetupDiGetDeviceInterfaceDetailW`, `ShowCursor`, `SystemParametersInfoW`, `Thread32First`, `Thread32Next`, `timeBeginPeriod` |

</details>

<details>
<summary><b>The 40 written for macOS</b> (click to open)</summary>

| Function | How |
|---|---|
| `ReadProcessMemory` (our own process) | `mach_vm_read_overwrite`: the kernel does the copy and *fails* on a page that is not there, instead of crashing. Mac-Loader uses it to read game memory that may have been unmapped under it. |
| `NtWriteVirtualMemory` (our own process) | `mach_vm_write`: refuses a page that is not writable, without changing its protection. That is exactly the Windows contract Mac-Loader's GPU code relies on. |
| `mac_loader_handle_into_fd`, `mac_loader_fd_to_handle` | Turn a Windows file handle from `mac-loader-native` into a macOS file descriptor and back, so `std::fs::File` and Windows handles mix (`mac_loader_core::os`). |
| `GetAsyncKeyState`, `MapVirtualKeyW`, `MapVirtualKeyExW`, `GetKeyboardLayout`, `GetForegroundWindow`, `GetWindowThreadProcessId` (new) | **The keyboard** (`crates/mac-loader-win32/src/keyboard.rs`). A key's state comes from Quartz's `CGEventSourceKeyState`, by its Mac key code. Mac key codes name places on the keyboard, as Windows scan codes do, so W, A, S and D are the same four keys on any layout. Scan codes, virtual keys and characters follow the US layout. Once the game window exists, keys come from its own key events instead, and count only while it has the focus. Before any window, "the window in front" is always this process's, so keys are read whichever app is in front. |
| `RegisterClassExW`, `CreateWindowExW`, `AdjustWindowRect`, `LoadCursorW`, `GetMessageW`, `PeekMessageW`, `TranslateMessage`, `DispatchMessageW`, `SendMessageW`, `PostMessageW`, `CallWindowProcW`, `DefWindowProcW`, `GetWindowLongPtrW`, `SetWindowLongPtrW`, `SetPropW`, `GetPropW`, `RemovePropW`, `GetClientRect`, `IsWindowVisible`, `IsIconic`, `SetWindowTextW` (new) | **The game window** (`crates/mac-loader-win32/src/window.rs` and `window/appkit.rs`). An `NSWindow` whose content view is a `CAMetalLayer`, made on the main thread for the thread that asks; per-thread message queues; the Mac's keys, mouse, focus, size and close button as Windows messages ([more](#-the-game-window-new)). |
| `D3D12CreateDevice`, `CreateDXGIFactory1`, `CreateDXGIFactory2`, `D3D12SerializeRootSignature`, `D3D12SerializeVersionedRootSignature` (new) | **The GPU's front door** (`crates/mac-loader-win32/src/graphics.rs`). Each calls the backend the program installs (D3D12 over Metal); without one it fails as the stand-in did, `E_NOTIMPL`. |
| `mac_loader_d3d12ma_create`, `_texture`, `_bytes`, `_blocks` | The GPU memory allocator's entry points (a C++ library on Windows). Placeholders that say "no allocator", so the GPU layer keeps to plain resources. |

On Linux, which is used only for development and CI, the same copies use `process_vm_readv`
and `process_vm_writev`.

</details>

---

### ✅ What the native runtime does today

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


### 🍏 Tuned for the MacBook Neo

The MacBook Neo has 8 GB of memory shared by the CPU and GPU, two performance cores, four
efficiency cores, and no fan. What Mac-Loader does about that:

| Tuning | Why |
|---|---|
| **Windows thread priorities become macOS QoS classes** | `THREAD_PRIORITY_HIGHEST` and above → *user-interactive*, normal → *user-initiated* (both run on the performance cores), below normal → *utility*, lowest, idle and background mode → *background* (efficiency cores). A game's render and audio threads, which it marks high, get the fast cores; its background streaming does not steal them. |
| **Our own timer and wait threads run at the top QoS class** | macOS lets the timers of low-priority threads drift to batch wake-ups and save power. The threads that fire the game's timers and thread-pool waits run at *user-interactive* so they fire on time. |
| **SRW locks spin before they sleep** | Like Windows' own. A lock held for a few hundred cycles is cheaper to wait out on another core than to sleep and be woken, which costs microseconds, more where Rosetta translates the system calls. Critical sections spin as the program asks (up to 4,000 rounds). |
| **Waits wake only who they should** | A signal wakes only the threads waiting on that object, not every waiting thread in the process, so no CPU time or battery is spent on threads that go straight back to sleep. |
| **The Mac's own `memcpy`** | `memcpy`, `memmove`, `memset` and `memcmp` are the system's optimised ones, not Rust loops. |
| **Built as one unit** | mac-loader-native is compiled as a single code-generation unit with link-time optimisation in release builds, so the compiler can inline across every Windows call. |
| **The game is told it has the Neo's machine** | `KUSER_SHARED_DATA` and the system calls report 8 GB of memory and the Mac's real number of cores. |
| **The shim's fast path (new)** | Every function `mac-loader-native` provides is looked up once at start-up. After that, a call from Mac-Loader's code is a table load, one check of `gs:[0x30]` and the argument moves. No locks, no allocation, and no Rust thread-local lookup (on macOS that is a call into the dynamic linker). |
| **Built for the CPU Rosetta presents (new)** | Rust's default for `x86_64-apple-darwin` is a 2007-era CPU. `.cargo/config.toml` raises it to x86-64-v2 with AVX, AVX2, FMA, F16C, BMI1 and BMI2, all of which Rosetta translates on macOS 15 and later. The game's own code already needs AVX2, so this asks nothing more of the Mac. |
| **The game and Mac-Loader share one runtime (new)** | No second copy of the Windows layer, and nothing translated between two handle tables or two memory maps: Mac-Loader's own `VirtualAlloc` and the game's are the same function. |
| **Thin LTO across every crate** | Each call from the title enters `mac-loader-hle` and often crosses into `mac-loader-gpu`; link-time optimisation (`lto = "thin"` in the release profile) inlines across that line. |

### 🗂️ Every part

| Part | State |
|---|---|
| Windows memory: `VirtualAlloc`/`Protect`/`Query`, placeholders, write watching, guard pages | ✅ Done, tested |
| Shared-memory sections and views, and `CreateFileMapping`/`MapViewOfFile` over them | ✅ Done, tested |
| Loading Windows executables: relocations, imports, TLS, exception tables | ✅ Done, tested |
| Loading DLLs: search, imports, `DllMain`, thread notifications, `FreeLibrary`, data files | ✅ Done, tested |
| Threads: TEB/PEB at `gs`, per-thread TLS, TLS callbacks, `_beginthreadex` | ✅ Done, tested |
| Windows exceptions from macOS signals: vectored handlers, `__try`/`__except`/`__finally`, unwinding | ✅ Done, tested |
| Starting a program the way Windows starts a process, `KUSER_SHARED_DATA` | ✅ Done, tested |
| The C runtime: 836 functions | ✅ Done, tested (C++ exceptions and `msvcp140` not yet) |
| kernel32 / kernelbase / ntdll: 561 functions | ✅ Done, tested |
| Waits with APCs, waitable timers, timer queues, the thread pool | ✅ Done, tested |
| I/O completion ports, overlapped and APC file I/O | ✅ Done, tested (the I/O itself is synchronous) |
| Resources, abandoned mutexes | ✅ Done, tested |
| Thread priorities as macOS QoS classes | ✅ Done, tested on a Mac |
| **Every crate of Mac-Loader built for macOS** | ✅ **Done (new)** |
| **Mac-Loader's own Windows calls on `mac-loader-native` (`mac-loader-win32`)** | ✅ **Done (new)**: thunks, stand-ins, fault-safe copies, handles ↔ descriptors |
| **The game window on macOS** (AppKit, a `CAMetalLayer`, Windows messages): step 1 of the Metal backend | ✅ **Done (new)**, tested on Linux; CI makes one on the Mac |
| **The keyboard on macOS** (Quartz key state, US scan codes, focus) | ✅ **Done**, tested on Linux; a real Mac keyboard still to try |
| **The title's low memory on macOS** (one page of page zero) | ✅ **Done**: link flags, checked by CI on the Mac |
| **Portable assembly** (hooks, thunks and safe copies that worked only on Windows) | ✅ **Done (new)**: Mach-O symbol names, no Windows unwind directives off Windows |
| **One calling convention everywhere** (`extern "win64"` for every function the title or `mac-loader-native` calls back) | ✅ **Done (new)** |
| **The project renamed to Mac-Loader**, Mac only | ✅ **Done (new)** |
| Controllers, mouse look and system fonts on macOS | ⏳ Stand-ins today |
| **The Metal backend, step 2: the device and the screen** (Direct3D 12 and DXGI over Metal, up to a cleared frame on screen) | ✅ **Written**: builds for the Mac, its feature answers and formats tested on Linux; its GPU tests and `--example clear` run in the Mac CI job |
| **The Metal backend, step 3: memory** (buffers, textures, heaps, descriptors, samplers, root signatures, copies) | ✅ **Written (new)**: builds for the Mac, its layouts and root signatures tested on Linux; its 8 new GPU tests run in the Mac CI job |
| The Metal renderer in place of Direct3D 12 | 🚧 Being written here: steps 1 to 3 written, **step 4 (shaders) next** |

### ⏳ What is not done yet

| Not yet | What it means |
|---|---|
| 🎨 **The Metal backend, steps 4 to 6** | The device, the swap chain and the memory are there; shaders, pipelines, draws and dispatches still answer `E_NOTIMPL`, so the game draws nothing yet. This is the largest single piece. Mac-Loader writes it now, under the GPU layer, in six steps; the window, the device and memory were the first three ([where we are](#-the-metal-backend-which-step-we-are-on)). |
| 🪟 **The window's last pieces** | The title's own window calls (only `CreateWindowExW` has a Mac-Loader entry for the title so far), and window placement (`SetWindowPos` and friends) for the Windows way of Alt+Enter. On the Mac, Option+Return uses macOS' own full screen meanwhile. |
| 🎮 **Controllers** | XInput says "not connected"; HID is a stand-in. macOS's Game Controller framework is the natural replacement. (The keyboard is done.) |
| 🖱️ **Mouse look** | The window's mouse messages are there now (buttons, moves, the wheel). Mouse-and-keyboard's camera reads Windows raw input (`WM_INPUT`) and holds the pointer (`ClipCursor`, `ShowCursor`); those are still stand-ins. |
| 🔤 **System fonts** | The button-prompt redraw outlines glyphs from a Windows font through GDI; on a Mac that needs Core Text. Its two tests run on Windows only until then. |
| ➕ **C++ runtime pieces** | C++ exceptions (`_CxxThrowException`, `__CxxFrameHandler4`) and `msvcp140`, for titles or DLLs that use them. |
| ⚡ **Truly asynchronous I/O** | Every read and write finishes before the call returns, then reports the way Windows does. Correct, but a slow disk read blocks the calling thread. |
| 🧑‍💻 **A run on a real MacBook Neo** | Every Mac result so far comes from GitHub's Apple silicon runners. |

---

## ▶️ Try it

### Mac-Loader itself, on a Mac

Download **`mac-loader-macos-native`** from the latest
[Native port run](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/native.yml),
or build it yourself. You need Rust from [rustup.rs](https://rustup.rs); `rust-toolchain.toml`
picks the version and adds the macOS x86-64 target. You also need Rosetta:

```bash
softwareupdate --install-rosetta --agree-to-license
```

```bash
cargo mac
```

`cargo mac` is an alias (in `.cargo/config.toml`) for
`cargo build --release -p mac-loader --target x86_64-apple-darwin`. The program lands in
`target/x86_64-apple-darwin/release/mac-loader`. Then:

```bash
mkdir -p no-shaders
```

```bash
MAC_LOADER_SHADER_REPLACE=no-shaders target/x86_64-apple-darwin/release/mac-loader run crates/mac-loader-native/tests/fixtures/hello.exe
```

What it prints, and what each line means:

```text
build          unknown (e5654dc5…)                       ← the program's build id (a test program is no known game build)
mapped at      0x140000000 (preferred 0x140000000)      ← the PE image is in memory, where it asked to be
title          00000000, storage ~/.cache/mac-loader/data/00000000/storage (0 MB)
console        Xbox Series X                             ← the console model the title will be told it runs on
bound          hello.exe: 3 hle, 20 host, 0 title, 0 missing
not executing (pass --execute to start the title)
```

`bound … 3 hle, 20 host, 0 missing` is the line to look for. Three imports went to Mac-Loader's
own Xbox code, twenty to `mac-loader-native`, and nothing was left unanswered. With `--execute`
it goes on into a title's start-up:
- settings;
- the controller search (the stand-ins say "none");
- the console's memory map (a 512 MiB low-memory cushion for 32-bit pointers);
- thread placement over the Neo's cores;
- the search for the game's own functions to hook.

A test program stops at that last step, because it is not the game.

`MAC_LOADER_SHADER_REPLACE` points at an empty folder because the replacement shaders are
Direct3D bytecode that only the GPU layer uses; the macOS build skips compiling them.

Other commands that work natively today:

```bash
target/x86_64-apple-darwin/release/mac-loader inspect crates/mac-loader-native/tests/fixtures/everything.exe --imports
```

```bash
target/x86_64-apple-darwin/release/mac-loader census /path/to/your/game
```

| Command | What it does |
|---|---|
| `inspect` | Summarises one PE file: headers, sections, imports, TLS, build id |
| `census` | Walks a whole game folder and tells you which imports Mac-Loader covers |
| `translate` | Runs every shader it finds through the translator |
| `zip-logs` | Bundles your logs for a bug report, with your account name taken out (`/Users/<you>` becomes `/Users/<user>`) |

### ⌨️ Controls on the Mac

The keyboard works natively. With no controller, the keys drive the title's stand-in pad:

| Keys | Pad |
|---|---|
| **W A S D** | left stick (move) |
| **I J K L** | right stick (look) |
| **Z** / **C** | left / right trigger |
| **Q** / **E** | left / right bumper |
| **F** / **H** | left / right stick click |
| **Enter** / **Backspace** / **X** / **Y** | A / B / X / Y |
| **Arrow keys** | D-pad |
| **Esc** / **Tab** | Menu / View |
| **F9** | Mac-Loader's performance panel |

Letters go by their *place* on the keyboard, so on an AZERTY Mac "WASD" is ZQSD. On a
Mac: Return is Enter, Delete is Backspace, Option is Alt, and Command is the Windows key.

The window's own keys, Mac style:

| Keys | What they do |
|---|---|
| **Option+Return** (the layer's Alt+Enter) or **Control+Command+F** | macOS full screen, on and off |
| **Command+Q**, **Command+W** or the close button | Close, as Alt+F4 does on Windows: the title gets its second to save, then Mac-Loader ends |

- **`MAC_LOADER_MNK=1`**: Darner's full mouse-and-keyboard layout and `bindings.ini`
  instead (the keys work now; mouse look still needs raw input, see
  [what is not done](#-what-is-not-done-yet)).
- **`MAC_LOADER_MAC_KEYBOARD=0`** turns the keyboard off.
- **Once the game window is up, keys count only while it has the focus**, and they come from
  the window itself, so macOS asks for no permission. Before a window exists, keys are read
  through Quartz whichever app is in front, and **macOS may ask** to let the app you start
  Mac-Loader from (Terminal, say) "monitor input". Mac-Loader asks once and logs it. If keys
  do nothing then, allow it in **System Settings → Privacy & Security → Input Monitoring**,
  and start Mac-Loader again.

### 🪟 The game window (new)

When the GPU layer (or the title) asks Windows for a window, Mac-Loader now makes a real Mac
window. It is step 1 of [the Metal backend](#-the-metal-backend-mac-loaders-plan): the window's
content is a **`CAMetalLayer`**, the surface Metal draws to, and the swap chain of step 2
presents into it.

It is made like this:
1. The GPU layer registers a window class and calls `CreateWindowExW` on a thread of its own,
   as on Windows.
2. That thread hands the job to the **main thread**. AppKit, the Mac's window system, only
   works there, so `mac-loader run` keeps the main thread in AppKit's loop while the game
   runs on its own threads.
3. The main thread builds the `NSWindow` (titled, resizable, fitted to nine tenths of the
   screen, centred), gives it the Metal layer, and brings it to the front. Mac-Loader becomes
   a regular app with a Dock icon from then on, and not before.
4. From then on the Mac's events become the **Windows messages** the window's procedure
   expects, queued for the thread that made the window:
   - keys → `WM_KEYDOWN`/`WM_KEYUP` (with Option: `WM_SYSKEYDOWN`, as Alt does);
   - the mouse → `WM_LBUTTONDOWN`, `WM_MOUSEMOVE`, `WM_MOUSEWHEEL` and the rest, at the
     window's pixels;
   - focus → `WM_ACTIVATE`, `WM_SETFOCUS`, `WM_KILLFOCUS`;
   - resizing and the Dock → `WM_SIZE`;
   - the close button → `WM_SYSCOMMAND`/`SC_CLOSE`, so the game's suspend routine gets its
     second.

Try it on a Mac without a game:

```bash
cargo run -p mac-loader-win32 --target x86_64-apple-darwin --example window
```

It makes the window the way the GPU layer does, keeps it up for a second
(`MAC_LOADER_WINDOW_SECONDS=10` for longer), and prints the messages that reached it.

And with something in it, through Direct3D 12 made of Metal (step 2):

```bash
cargo run -p mac-loader-metal --target x86_64-apple-darwin --example clear
```

It makes the window, then a device, a queue, a swap chain for the window and a render target
view of each back buffer, and clears and shows a frame in a cycling colour until two seconds
are up (`MAC_LOADER_CLEAR_SECONDS=10` for longer). Half way it resizes the buffers. At the end
it prints how many frames were shown, then `clear: ok`.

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


### 🔧 Developing on Linux

Every crate also builds on x86-64 Linux, where the same native code runs (the CI machines and
the development container are Linux). The `mac_loader_native` setting turns the macOS build on
there:

```bash
RUSTFLAGS="--cfg mac_loader_native" cargo test --workspace
```

```bash
RUSTFLAGS="--cfg mac_loader_native" cargo build -p mac-loader
```

### 🧪 Tests and CI

The **Native port** workflow (`.github/workflows/native.yml`) runs on every push to `main` that
touches code:

- **Linux:**
  - the runtime's tests, debug and release;
  - the three Windows programs;
  - the shim's tests;
  - **all 460 tests of the workspace** in the native build;
  - then `mac-loader --help`, `inspect` and `run` on `hello.exe`.
- **An Apple silicon Mac, under Rosetta:**
  - the runtime's tests (one thread, then many);
  - the three Windows programs;
  - the shim's tests;
  - the release build of `mac-loader` for macOS and the same three commands;
  - the binary kept as **`mac-loader-macos-native`**;
  - the title's low memory checked (`otool`, then a start-up with `--execute`);
  - the game window, the Metal backend's tests on the runner's GPU, and a frame cleared and
    shown (these three may fail without failing the job until they have been seen to work
    there).

  One test there asks macOS which QoS class a thread really got for each Windows priority.

GitHub's Apple silicon runners are scarce. A job no runner picks up is cancelled with no steps
run. That shows as a red ✗ which says nothing about the code; running the failed jobs again
usually finds a Mac.

How the runtime works inside, what is left and its known caveats:
**[docs/native-macos.md](docs/native-macos.md)**. Everything that was checked, how, and what to
do next: **[HANDOFF.md](HANDOFF.md)**.

---

## 🎨 The Metal backend: Mac-Loader's plan

Mac-Loader writes the Metal backend itself now (the owner handed it over in December 2026).

Everything the renderer touches is in `crates/mac-loader-gpu` (117,000 lines), and the shader
translator is in `crates/mac-loader-shader`. They speak Direct3D 12 through the `windows`
crate. Its types now exist on macOS too (`third_party/windows`), so all of it compiles there.

**The idea: keep the GPU layer, give it a Direct3D 12 made of Metal.** Rewriting 117,000 lines
for Metal would mean two GPU layers to keep in step. Instead, the backend answers the calls the
GPU layer already makes: `D3D12CreateDevice`, `CreateDXGIFactory2`, and the interfaces they
hand out (the device, command queues and lists, resources, the swap chain). Each is a COM
object written in Rust over Metal. Apple's D3DMetal does the same job for Wine; this one lives
in Mac-Loader's own process and only needs what this one game uses. It fits because the
`windows` crate's interfaces call through vtables with the C convention on macOS, so a Rust
object with the same vtable is what a call like `device.CreateCommittedResource(…)` reaches.

| Step | What | State |
|---|---|---|
| 1 | **The game window**: an `NSWindow` with a `CAMetalLayer`, AppKit on the main thread, the Mac's events as Windows messages | ✅ Done, seen on a Mac ([the game window](#-the-game-window-new)) |
| 2 | **The device and the screen**: the device over `MTLDevice`, command queues and fences, the feature answers for the A18 Pro, the DXGI adapter (its name, its unified memory as the budget), and a swap chain over the window's layer. First goal: one frame cleared to a colour, on screen | ✅ Written (`crates/mac-loader-metal`, `--example clear`); ⏳ to be seen on a Mac |
| 3 | **Memory**: buffers, textures and heaps over `MTLBuffer`, `MTLTexture`, `MTLHeap`; upload and readback through unified memory; descriptor heaps with the shaders' entries in a Metal buffer; samplers; root signatures; copies and depth clears | ✅ Written (`crates/mac-loader-metal`; 16 GPU tests in the Mac job); ⏳ to be seen on a Mac |
| **4** | **Shaders**: the translator's DXIL through Apple's Metal Shader Converter into Metal libraries; pipeline states | 👉 **Next** |
| 5 | **Command lists**: draws, dispatches, root arguments, barriers, UAV clears, queries | ⬜ |
| 6 | **The rest the game uses**: mesh shaders and ray tracing (the A18 Pro has both in hardware), enhanced barriers, frame pacing | ⬜ |

Where the native build meets the GPU today:

| Where | What happens on macOS today |
|---|---|
| `mac-loader-gpu/src/host.rs`, `D3D12CreateDevice` | The front door: the shim hands it to the Metal backend, which `mac-loader` installs at start-up. A Metal device comes back. |
| `CreateDXGIFactory1/2` (`host.rs`, `mac-loader-shader/src/emit/host.rs`) | The backend's factory: one adapter, and a swap chain over the window's layer (`mac_loader_win32::window::metal_layer(hwnd)`). |
| Resources, heaps, descriptors, samplers, root signatures, copies | Written (step 3): Metal buffers, textures and heaps behind the same interfaces. |
| Pipelines, draws, dispatches, queries | Not written yet (steps 4 to 6). Each such method fails as the API does and says so once in the log (`mac-loader-metal: <method> is not written yet`), which is the list of what to write next. |
| `D3D12SerializeRootSignature`, `D3D12SerializeVersionedRootSignature` | The backend writes D3D12's own root signature blob. |
| `D3DCompile` | `E_NOTIMPL`. |
| `mac_loader_d3d12ma_*` (`texheap.rs`) | No GPU memory allocator: the layer falls back to committed resources. |
| `target/shader-replace/` (`apps/mac-loader/build.rs`) | Hand-written replacement shaders, compiled to DXIL by `dxc` on Windows; skipped with a warning on macOS. |
| `mac-loader-gpu/src/safecopy.rs` | The fault-safe copy routines are portable assembly now and run on macOS. |
| `mac-loader-gpu/src/mapped.rs` | Memory-mapped files are `mmap`/`msync` on macOS. |

To give a stand-in a real body, delete its name from `stand_ins!` in
`crates/mac-loader-win32/src/lib.rs` and define the symbol with `#[unsafe(no_mangle)] extern "C"`
(the convention Mac-Loader's code calls with). To route one to `mac-loader-native` instead, add
it to `forwarded!` and write it there as `extern "win64"`. If you add a Windows call to
Mac-Loader's code, the macOS link tells you: `undefined symbol: <name>`.

---

## 🏷️ The rename: larp → Mac-Loader

This round renamed everything. If you have notes, scripts or settings from before, here is the
map:

| Before | Now |
|---|---|
| the `larp` program, `larp.exe` | `mac-loader` (a macOS program) |
| `crates/larp-core`, `larp-native`, … `apps/larp` | `crates/mac-loader-core`, `mac-loader-native`, … `apps/mac-loader` |
| `larp_core::…` in Rust | `mac_loader_core::…` |
| `LARP_GAME_DIR`, `LARP_LOG`, every `LARP_*` switch | `MAC_LOADER_GAME_DIR`, `MAC_LOADER_LOG`, every `MAC_LOADER_*` |
| `~/.cache/larp/…` | `~/.cache/mac-loader/…` |
| `--cfg larp_native` | `--cfg mac_loader_native` |
| `.larp-root` | `.mac-loader-root` |
| the Mac kit, `larp-mac-kit` (the Windows build, for Wine) | retired: Mac-Loader is Mac only |

The test programs in `crates/mac-loader-native/tests/fixtures` keep a few old names inside them
(`Local\larp-everything`, `LARP_WINAPI`). Those strings are compiled into the checked-in `.exe`
files, and the sources have to match them. Upstream projects keep their own names in the
credits.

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

### 🆕 Found this round, putting Mac-Loader itself on macOS

- 🔀 **"system" means two different things.** In Rust, `extern "system"` is Windows' convention
  on Windows and the C convention everywhere else. Mac-Loader's callbacks were all written
  `extern "system"`. That was right on Windows and silently wrong on a Mac, where
  `mac-loader-native` calls them the Windows way. Every function the title or the runtime calls
  back is now `extern "win64"`: identical on Windows, correct on macOS. Callbacks handed to
  Windows bindings go through one small macro, `mac_loader_core::callback!`.
- 🧷 **Mach-O wants an underscore.** A Rust `extern` function `foo` is the symbol `_foo` on
  macOS and `foo` on Windows and Linux, but Mac-Loader's hand-written assembly defined `foo:`.
  The new `asm_label!` macro gives macOS both spellings at one address: the underscore one for
  Rust, the plain one for the assembly's own jumps.
- 📜 **Windows-only assembler directives.** `.def`, `.scl`, `.seh_proc` and `.seh_pushreg`
  describe a function to Windows' unwinder, and the macOS and Linux assemblers reject them
  outright. They now come from `asm_def!` and `asm_seh!`, which output nothing off Windows.
- 🧩 **A crate that vanishes off Windows.** Microsoft's `windows` crate starts with
  `#![cfg(windows)]`, so on a Mac it is empty, and every D3D12 type in 117,000 lines of GPU code
  disappeared. It is vendored now, with that line removed and pruned from 114 MB to about 4 MB.
- 🧵 **Where a TEB lives on a Mac.** For Wine's benefit, macOS reserves two thread-specific
  slots exactly where Windows code reads its thread block and TLS array: `gs:[0x30]` and
  `gs:[0x58]`. The runtime puts the TEB there, and the shim's fast path checks one of them to
  know whether a thread already has one.
- 📏 **A rename that changed the length of things.** `b"larp"` is four bytes; `b"mac-loader"`
  is ten. Three fixed-size things noticed at once: a store's file magic, a fake device id and an
  8-byte buffer in a C runtime test. The test suite caught all three.
- 🔤 **A missing German word.** The "3 levels down" texture setting from the Mac work had no
  translation in six languages, and a test that checks every catalog said so. It now says
  "3 Stufen tiefer", "3 niveaux en moins", "3 poziomy niżej", "3 seviye düşük", "降 3 级" and
  "降 3 級".
- 🔒 **Reading memory without crashing, the Mac way.** Windows code reads possibly-unmapped
  memory by calling `ReadProcessMemory` on itself, which fails politely. On macOS the same thing
  is `mach_vm_read_overwrite` on your own task: the kernel does the copy, and a missing page is
  an error code instead of a crash.
- 🏗️ **A build step that needed a Windows tool.** The build compiled hand-written shaders with
  Microsoft's `dxc` on every build. A fresh Mac checkout has no `dxc`, so the very first Mac CI
  build would have failed before compiling a line of Rust. Off Windows it is now a warning.

### 🆕 Found writing the Metal backend's memory (step 3)

- 🔗 **A Rust COM object calls Windows.** The `windows-core` crate's COM objects bring a
  free-threaded marshaler, which calls `CoCreateFreeThreadedMarshaler`, `GetProcessHeap` and
  `HeapAlloc`. Nothing provides those on a Mac, so the backend would not have linked there. The
  shim answers them now, and Linux's tests link the same way, so this cannot hide again.
- 📍 **Metal trusts a placement offset.** Placing a buffer at an offset past a Metal heap's end
  gives a broken buffer, not an error. D3D12 refuses it, so the backend checks the offset
  itself before it asks Metal.
- 🧊 **A tiny compressed texture is one block.** A 2×2 level of a BC texture still takes a
  whole 4×4 block in D3D12's layout, but Metal wants the copy's size to be the level's own
  2×2. The copy clamps it.
- 🎛️ **Metal allows few samplers.** Every distinct sampler is a GPU object and a device can
  hold only so many, so the backend keeps one per description and shares it, as drivers do.

More of these, with details and where they live in the code, are in
**[HANDOFF.md](HANDOFF.md#-field-notes-interesting-things-found-along-the-way)**.

---

## 🍷 The Wine road (retired)

Before the native road, this fork made the Windows build start under **Wine + Apple's
D3DMetal** on macOS, tuned for 8 GB. It had a one-click "Mac kit", support for the free Game
Porting Toolkit (Wine 7.7), and a long list of memory and frame-pacing changes. That road is
**retired**: Mac-Loader is Mac only, and no Windows build is made. The code it added is still in
the tree (much of the memory work helps the native build too), and its history is in
[HANDOFF.md](HANDOFF.md#-the-wine-road-in-plain-words) and [docs/macos.md](docs/macos.md).

<details>
<summary><b>What the Wine road did</b> (click to open)</summary>

### 🚀 How the Wine road was meant to start

1. **No CrossOver needed.** You need **macOS 15.4+**, Rosetta 2 and a Wine with Apple's
   D3DMetal. The free one: Apple's Game Porting Toolkit, packaged for Homebrew
   (`brew install --cask gcenx/wine/game-porting-toolkit`; the launcher offers to run it).
   That build is Wine 7.7 with D3DMetal 3.0; Mac-Loader now runs on Wine that old (experimental,
   see below). CrossOver 24+ still works (`--crossover`).
2. In this repository: **Actions → Mac kit → latest run → Artifacts → the Mac kit zip**.
   *(That workflow was removed in December 2026, when Mac-Loader became Mac only. The kit's
   files are still in `mac/`; building the Windows program they start now means an older
   commit and a Windows machine.)*
3. Unzip it twice, right-click **`Start on Mac.command` → Open**, pick your game folder.
4. Wait. The first start translates every shader, which can take over an hour on this Mac.

Full guide, log reading and troubleshooting: **[docs/macos.md](docs/macos.md)**.

Running with no Wine at all replaced this road: everything above this section.


### 🧰 What the Wine road changed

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

#### ⚙️ Mac switches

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

#### 🧠 Why the game needs so much memory

The game is a Series S title and plans for 7.6 GB of its own, nearly all of the Mac's 8 GB.
Mac-Loader also keeps a second copy of what the GPU reads: textures in the GPU's format, the game's
buffers, and 4 MB chunks of other game memory (3.3 GB of those in one measured PC run). On a PC
those copies live in the graphics card; on a Mac they share the same RAM. Wine keeps the game's
main memory in a temporary file on macOS, so when RAM runs out macOS writes it to disk instead of
compressing it. The fix that keeps every texture and effect is letting the GPU read game memory
directly; the `host device: unified memory` log line says whether D3DMetal allows it. Details:
[docs/macos.md](docs/macos.md#why-it-needs-so-much-memory).


</details>

---

## 🙏 Credits and license

- **Mac port and Mac-Loader: [A6thGraderFr](https://github.com/A6thGraderFr)**, who made this
  fork: the Mac support under Wine, the free-Wine path, the no-Wine native runtime
  (`mac-loader-native`: memory, loader, threads, exceptions, C runtime, kernel32), the Win32
  shim, and Mac-Loader as a macOS program.
- **[larp-amd](https://github.com/iceboerg00/larp-amd)**, **[larp](https://github.com/larpcity/larp)**
  and the **[gamingwithhomie/larp](https://github.com/gamingwithhomie/larp)** fork, with their
  contributors: the compatibility layer Mac-Loader grew from.
- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and contributors, the base of larp.
- **[Darner](https://github.com/tyr0nsur/Darner)** (DualSense, button prompts, mouse camera) and
  **MrEikka/jaxe** (RX 6000 fixes).
- Microsoft's **[windows-rs](https://github.com/microsoft/windows-rs)** (MIT or Apache-2.0),
  vendored in `third_party/`.

Licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE).

> ⚠️ **Never run commands or scripts posted in issue comments**, especially lines with
> `curl | sh`, `iex`, `irm` or `powershell`. Real fixes come as commits in this repository.
