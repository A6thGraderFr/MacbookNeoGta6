# 🍎 Handoff: Mac-Loader (December 2026)

> Mac port and Mac-Loader by **[A6thGraderFr](https://github.com/A6thGraderFr)**. Everything is
> on `main`. This file is for picking up where the work left off: what exists, what was checked,
> what surprised us on the way, and what to do next. **The game has not run on a Mac yet.**
> Mac-Loader now builds as a macOS program, loads Windows programs and binds every import with
> no Wine, and it has done so **on an Apple silicon Mac** (CI, `c9f9c7d`). **Mac-Loader now writes its own Metal backend**. Its first piece, the game
> window over AppKit with a Metal layer, is in and was seen on a Mac. The second, **the device
> and the screen (M2)**, is written: Direct3D 12 and DXGI made of Metal, up to a frame cleared
> to a colour and shown. So is the third, **memory (M3)**: buffers, textures, heaps, descriptor
> heaps, samplers, root signatures and copies. M2 and M3 build for macOS; the Mac CI job is what
> will first run them on a GPU. **Next is M4, shaders.**
>
> | Metal backend step | State |
> |---|---|
> | M1 · the game window | ✅ done, seen on a Mac |
> | M2 · the device and the screen | ✅ written, ⏳ to be seen on a Mac |
> | M3 · memory | ✅ written, ⏳ to be seen on a Mac |
> | **M4 · shaders** | ⏭️ **next** |
> | M5 · command lists | not started |
> | M6 · mesh shaders, ray tracing, the rest | not started |

**Contents:** [Read this first](#-read-this-first-10-december-2026) ·
[Where everything stands](#-where-everything-stands) ·
[This round: Mac-Loader itself on macOS](#%EF%B8%8F-this-round-mac-loader-itself-as-a-macos-program) ·
[The shim, inside out](#-the-shim-inside-out) ·
[The rename](#%EF%B8%8F-the-rename-larp--mac-loader) ·
[Mac only](#-mac-only-what-changed-and-why) ·
[Checked, and not yet](#-what-was-checked-and-what-was-not) ·
[The Metal backend: the plan](#-the-metal-backend-the-plan) ·
[The game window](#-the-game-window-on-macos) ·
[The native port, layer by layer](#-the-native-port-layer-by-layer) ·
[Layer 5 in plain words](#-layer-5-in-plain-words-the-rest-of-the-windows-api-and-mac-tuning) ·
[kernel32 in plain words](#-kernel32-in-plain-words) ·
[Working on it](#-working-on-mac-loader-practical-notes) ·
[Field notes](#-field-notes-interesting-things-found-along-the-way) ·
[Next steps](#-next-steps-by-value) ·
[The Wine road](#-the-wine-road-in-plain-words) ·
[Reference log](#-reference-the-detailed-log)

---

## 📌 Read this first (10 December 2026)

**There is one road to the Mac now, and the project has a new name.**

Until this round there were two roads. On the **Wine** road, the program stayed a Windows
program and ran under Wine with Apple's D3DMetal. On the **native** road, the Windows functions
the game calls were rebuilt in Rust (`mac-loader-native`, then called `larp-native`) so that no
Wine was needed. The native road had got as far as running small Windows programs from start to
finish on an Apple silicon Mac. But the loader itself, about 250,000 lines that drive the game,
was still a Windows program.

This round closed that gap, and then cleaned up after it:

1. 🖥️ **Every crate now builds as a macOS program.** The `mac-loader` binary is an x86-64 macOS
   executable. Rosetta runs it, and inside it the game's code runs too. Nothing in it needs
   Windows or Wine.
2. 🔌 **A new crate, `mac-loader-win32`, answers the loader's own Windows calls.** All 175
   symbols the link asks for are covered: 73 forward into `mac-loader-native`, 94 are stand-ins
   that fail the way Windows fails, and 8 are written for macOS. The game and the loader share
   one Windows: one memory map, one handle table, one set of threads.
3. 🧷 **The low-level code was made portable.** The hand-written assembly (hooks, thunks, the
   fault-safe copies) now builds as Mach-O and ELF as well as COFF. Every function the title or
   the runtime calls back uses one calling convention, `extern "win64"`.
4. 🏷️ **The project was renamed to Mac-Loader.** That covers the crates, the binary, every
   environment variable, every path and every Rust module. A map is
   [below](#%EF%B8%8F-the-rename-larp--mac-loader).
5. 🍏 **Mac only.** The Windows build and the Mac kit workflow (the Wine road's download) are
   gone. The toolchain file adds the macOS target, `cargo mac` builds the program, and the build
   targets the CPU Rosetta presents (AVX2, FMA, BMI2) instead of a 2007-era default.
6. ⚡ **A faster shim.** After start-up, a call from the loader's code into `mac-loader-native`
   costs about a dozen instructions: a table load, a single check of the thread block, the
   argument moves, the call.

**What you can do with it today.** `cargo mac` builds it. `mac-loader run hello.exe` maps the
program and prints `bound hello.exe: 3 hle, 20 host, 0 title, 0 missing`. With `--execute` it
goes on through the title's start-up:
- settings and the output size;
- the controller search (the stand-ins say "none");
- the console's memory map (a 512 MiB cushion below 4 GiB for 32-bit pointers);
- thread placement;
- the search for the game's own functions to hook.

There it stops, as it should for a program that is not the game:
`no table of the pieces' functions for this build`. **No game picture yet.** Since M2,
`D3D12CreateDevice` answers a Metal device, and DXGI a factory, an adapter and a swap chain
over the game window. Since M3, buffers, textures, heaps, descriptors, root signatures and
copies are there too. The game's frame still needs shaders and draws (M4 and M5 of
[the plan](#-the-metal-backend-the-plan)), and those methods still answer `E_NOTIMPL`. There is
no GPU-less fallback: the owner asked for none.

**How sure we are.** All **460 tests of the workspace pass** in the native build on Linux, which
runs the same native code (`--cfg mac_loader_native`). The Linux build runs `--help`, `inspect`
and `run hello.exe` correctly. `cargo check` for `x86_64-apple-darwin` passes for the program,
the shim and the runtime, and all their tests. **And on a Mac: it works.** The Native port run of `c9f9c7d` passed both jobs. On the Apple
silicon runner:
- the release build linked;
- `file` called the result `Mach-O 64-bit executable x86_64`;
- under Rosetta it printed its help, inspected `hello.exe`, and mapped and bound it
  (`bound hello.exe: 3 hle, 20 host, 0 title, 0 missing`), exactly as on Linux;
- the runtime's tests passed there (92 + 5, the 92nd being the Mac-only QoS test), and so did
  the shim's 4;
- the binary was kept as `mac-loader-macos-native` (6.6 MB zipped).

See [what was checked](#-what-was-checked-and-what-was-not).

The commits: `204b396` (the loader as a native macOS program, before the rename) and `c9f9c7d`
(the rename, Mac only, the faster shim). Both are on `main` and on
`claude/intelligent-goodall-9g1pou`.

> 🆕 **Latest: the Metal backend's M3, memory (`8e6fb7b`).**
>
> M3's goal was "the GPU layer can make the memory a frame needs, fill it and copy it". Everything
> that takes is written in `crates/mac-loader-metal` (now about 8,600 lines). See
> [M3 in plain words](#m3-in-plain-words-memory).
>
> - 📦 **Buffers and textures.** `CreateCommittedResource` (all four versions) and
>   `CreatePlacedResource` (all three) make an `MTLBuffer` or `MTLTexture`. The heap type picks
>   Metal's storage: DEFAULT is private to the GPU, UPLOAD is shared and write-combined,
>   READBACK is shared. `Map` gives an upload or readback buffer's bytes, and
>   `GetGPUVirtualAddress` its `gpuAddress`. 1D, 2D, 3D, arrays, cubes, mips and multisampling
>   all map to Metal's texture types; depth textures take the Metal depth format of their family.
> - 🧱 **Heaps.** `CreateHeap` is a placement `MTLHeap`. A placed resource goes at the exact
>   offset the title asks for, after the checks D3D12 makes (its flags, alignment, the heap's
>   end). The heaps keep Metal's hazard tracking for now, so barriers still need nothing.
> - 📏 **Sizes and layouts.** `GetResourceAllocationInfo` (all four) and `GetCopyableFootprints`
>   (both) answer as D3D12 does: 64 KiB alignment, 256-byte row pitch, 512-byte placement,
>   block-compressed formats by 4×4 block, depth and stencil as separate planes.
> - 🗂️ **Descriptors.** Shader resource, unordered access, constant buffer, depth stencil views
>   and samplers (both versions), and descriptor copies. A shader-visible heap also keeps an
>   `MTLBuffer` of 24-byte entries in the layout of Apple's Metal Shader Converter, so M4's
>   shaders read their resources straight from it. Samplers are cached by their description
>   (Metal allows few of them).
> - 📝 **Root signatures.** `D3D12SerializeRootSignature` and `D3D12SerializeVersionedRootSignature`
>   write D3D12's own binary format, and `CreateRootSignature` reads it back (1.0, 1.1 and 1.2).
> - 📋 **Copies and depth clears.** `CopyBufferRegion`, `CopyTextureRegion` (buffer ↔ texture
>   through footprints, texture ↔ texture, with boxes) and `CopyResource` run as Metal blits,
>   one encoder for a run of copies. `ClearDepthStencilView` runs as a render pass.
> - 🔗 **A link problem found and fixed.** The COM objects of the `windows-core` crate name three
>   Windows functions (`CoCreateFreeThreadedMarshaler`, `GetProcessHeap`, `HeapAlloc`), so the
>   backend must link against the shim. M2 as pushed would not have linked on the Mac.
> - 🧰 **155 methods written, 149 stubs** (M2: 113 and 179). The counts under Mac-Loader's own
>   code are now **74 forwarded, 62 stand-ins, 40 written here** (176).
> - **460 tests** pass across the workspace (26 of them the backend's off-Mac tests: layouts,
>   root signatures, formats). Sixteen more run on the Mac's GPU only, eight of them new:
>   buffers up and back, textures through footprints (mips, arrays, BC1 and BC7), copies between
>   textures, placed resources, allocation sizes, descriptors and samplers and their entries,
>   root signatures, depth clears.

> **Before that: the Metal backend's M2, the device and the screen (`0b11880`).**
>
> The goal of M2 was "a frame cleared to a colour and shown". Everything that takes is written,
> in `crates/mac-loader-metal` (about 4,200 lines of Rust), and `mac-loader` installs it at
> start-up on a Mac. See [M2 in plain words](#m2-in-plain-words-the-device-and-the-screen).
>
> - 🖥️ **The device.** `D3D12CreateDevice` gives an `ID3D12Device` (up to `ID3D12Device14`)
>   over `MTLCreateSystemDefaultDevice`, one per process, as Windows does. `CheckFeatureSupport`
>   answers what the A18 Pro can do: feature level 12_0, shader model 6.6, binding tier 3,
>   waves of 32, enhanced barriers. It also answers what the GPU layer asks at its start, and
>   every format's support, from a table of 92 DXGI formats (all of 1 to 99 that a Mac can hold)
>   with their Metal pixel formats.
> - 🚦 **Queues and fences.** A queue is an `MTLCommandQueue`. A fence is an `MTLSharedEvent`:
>   the CPU and the GPU both signal and wait on it, and `SetEventOnCompletion` sets a Windows
>   event (or blocks, with no event) from Metal's listener.
> - 🔌 **DXGI.** A factory, the one adapter (the GPU's name, Apple's vendor id `0x106B`, its
>   working-set size as the video memory and the budget) and a **swap chain over the game
>   window's `CAMetalLayer`**. `Present` draws the back buffer into the layer's next drawable
>   with a small full-screen pass and shows it. `ResizeBuffers`, frame latency and the colour
>   space are there too.
> - 🎨 **A frame.** Render target views in an RTV heap, a command allocator, and a command list
>   that records `ClearRenderTargetView` and runs it on the queue as a Metal render pass.
> - 🧰 **Every other method is there too, as a stub.** `gen/stubs.py` writes each one
>   (113 written by hand, 179 stubs answering `E_NOTIMPL`). A stub logs its name the first time
>   it is called, so a run of the GPU layer lists what M3 must write.
> - 🧪 **A new example, `clear`**, does what the GPU layer does: device, queue, factory, swap
>   chain for the window, views, then each frame a clear in a cycling colour, `Present` and a
>   fence, for two seconds, with one resize half way. The Mac CI job runs it and the backend's
>   tests (both allowed to fail until seen on the runner's GPU).
> - **445 tests** pass across the workspace (11 new: the feature answers and the format
>   table). Eight more run on the Mac only, six of them on its GPU.

> **Earlier: the right core for each job, the Mac defaults on at last, and M2 started.**
>
> - 🧠 **The right core for each job (optimization 5).** A MacBook Neo has two performance
>   cores and four efficiency cores. The pipeline workers now pick theirs:
>   - while the title waits for them (held at its menu, or at its render phases), they run at
>     the title's own priority, QoS user-initiated, on the performance cores first;
>   - beside the title's world they stay below it (utility, either kind of core);
>   - the rest after a `drawn` hold runs at QoS background: the efficiency cores only.
>
>   On a Mac every core makes pipelines by default (six, not four). Writing pipeline blobs and
>   walking the memory map run in the background, so their disk work queues behind the
>   title's streaming.
> - ⚡ **A raise is at once.** When a draw waits for a pipeline that a background worker is
>   compiling, the worker is raised. macOS lets a thread set only its own class, so until now
>   the raise waited for the worker's next wait, which a compile may not reach for seconds. Now
>   `SetThreadPriority` on another thread starts a QoS override
>   (`pthread_override_qos_class_start_np`): the worker moves to a performance core in the
>   middle of its compile. It ends the override itself once it has set its own class again.
> - 🔓 **`OpenThread` is real.** `mac-loader-native` keeps every thread by id, so the workers
>   get a handle to themselves. It was a stand-in, which is why the raise never worked on a Mac.
> - 🍏 **The Mac defaults were off in the native build: fixed.** `platform::on_macos()` only
>   knew Wine on macOS, so the native program never turned on its Mac defaults: the 30 fps
>   pace, the 8 GB memory budgets, the smaller DirectStorage queue. It is true on any macOS
>   build now.
> - 🎨 **M2 (the device and the screen) has started:**
>   - the GPU's front door moved out of the stand-ins into `mac-loader-win32/src/graphics.rs`.
>     `D3D12CreateDevice` and `CreateDXGIFactory1/2` call the backend the program installs,
>     and fail as before without one;
>   - a new crate, `mac-loader-metal`, holds `gen/stubs.py`. It writes every method of the
>     D3D12 and DXGI interfaces the backend's objects implement, from the vendored `windows`
>     crate (the device's chain alone is fifteen traits and some two hundred methods), so only
>     the methods a milestone needs are written by hand;
>   - next come the objects over `objc2-metal`: factory, adapter, device, queue, fence (an
>     `MTLSharedEvent`), command list, descriptor heap, resource, and a swap chain over the
>     window's `CAMetalLayer`.
> - ✅ **M1 was seen on a Mac.** The CI job made the window (921×518, a `CAMetalLayer`) and got
>   `WM_SIZE` and `WM_ACTIVATE`.
> - The counts are now **74 forwarded, 63 stand-ins, 38 written here**, and **434 tests** pass
>   across the workspace.
> - Still to come from the optimization list: 1 (compiled shaders kept on disk, a
>   `MTLBinaryArchive`) and 2 (the game's memory used without copying). Both need the Metal
>   device first.

> **Before that: Mac-Loader writes the Metal backend, and the game window is in (M1).**
>
> - 🎨 **The GPU part is Mac-Loader's now.** The owner handed it over ("y gonna make the metal
>   backend and game window"). The Metal backend and the game window are written here, in six
>   milestones: see [the plan](#-the-metal-backend-the-plan). The first one is done.
> - 🪟 **The game window (M1).** Two new files in the shim, `src/window.rs` and
>   `src/window/appkit.rs`, turn 21 of its stand-ins into a real window system:
>   - `RegisterClassExW` and `CreateWindowExW`;
>   - the message loop (`GetMessageW`, `PeekMessageW`, `TranslateMessage`, `DispatchMessageW`,
>     `PostMessageW`, `SendMessageW`, `CallWindowProcW`);
>   - the default procedure, window longs and props, the client size, the title.
>
>   A window is an `NSWindow` whose content view is backed by a `CAMetalLayer`. That layer is
>   the surface the Metal swap chain will draw to. AppKit only works on the main thread, so
>   `mac-loader run` now keeps the main thread in AppKit's loop while the title runs. There,
>   the Mac's events become the Windows messages a window procedure expects. See
>   [the game window](#-the-game-window-on-macos).
> - ⌨️ **Keys without a permission prompt.** Once a window exists, the keyboard reads the
>   window's own key events instead of Quartz, so macOS has no Input Monitoring to ask about.
>   Keys count only while the window has the focus: `GetForegroundWindow` answers the window,
>   or nothing while another app is in front.
> - 🚪 **Closing works the Windows way.** The close button, Command+W and Command+Q send the
>   window `WM_SYSCOMMAND`/`SC_CLOSE`, as the close button and Alt+F4 do on Windows, so the
>   title's suspend routines get their second. Option+Return (the layer's Alt+Enter) and
>   Control+Command+F switch macOS' own full screen on and off.
> - The counts are now **73 forwarded, 67 stand-ins, 35 written here**, and **432 tests** pass
>   across the workspace (the window adds 3, and the keyboard's new half 2).
> - 🧪 A new example, `cargo run -p mac-loader-win32 --target x86_64-apple-darwin --example
>   window`, makes the window the way the GPU layer does and prints the messages it got. The
>   Mac CI job runs it.

> **Before that: the Mac keyboard and the title's low memory.**
>
> - ⌨️ **The keyboard works natively.** Six of the shim's stand-ins are now real:
>   `GetAsyncKeyState`, `MapVirtualKeyW`/`ExW`, `GetKeyboardLayout`, `GetForegroundWindow` and
>   `GetWindowThreadProcessId`. A key's state comes from macOS' Quartz
>   (`CGEventSourceKeyState`), so the input code's polled keys reach the title. With no
>   controller they drive the stand-in pad (WASD move, IJKL look, Enter/Backspace for A/B; the
>   README has the whole table), and `MAC_LOADER_MNK=1` gives Darner's layout. See
>   [the keyboard](#%EF%B8%8F-the-keyboard-on-macos).
> - 🧱 **The title's low memory.** The `mac-loader` binary is now linked with one page of page
>   zero (`-pagezero_size 0x1000`) instead of macOS' default 4 GiB, and keeps its own image at
>   4 GiB (`-image_base 0x100000000`). That leaves the bottom 4 GiB free for the title's 32-bit
>   allocations (`xmem`'s 512 MiB cushion) and Windows' shared page at `0x7ffe0000`. CI now
>   checks both on the Mac: `otool` must show a one-page `__PAGEZERO`, and `run --execute`
>   must log the cushion.
> - The counts are now **73 forwarded, 88 stand-ins, 14 written here**, and **427 tests** across
>   the workspace pass (the keyboard adds 8).
> - ✅ **Seen on the Mac (CI, `a0ec62e`):** `otool` shows `__PAGEZERO vmsize 0x1000`, and macOS
>   and Rosetta run the binary laid out that way. `run --execute hello.exe` ran on a Mac for the
>   first time: settings, the controller search, `xmem: reserved low-4GiB cushion ... at=0x6ef0000
>   size_mb=512`, thread placement, then the hook search, where a test program stops. The shim's
>   12 tests (the keyboard's included) and the runtime's 92 + 5 passed there too.

## 🧭 Where everything stands

| Road | What works | Ran on a Mac? | Next |
|---|---|---|---|
| 🦀 **Native** (`crates/mac-loader-native` + `mac-loader-win32`) | The whole program builds for macOS; Windows memory, executables and DLLs, threads, timers, the thread pool, completion ports, exceptions, the C runtime, kernel32; `hello.exe`, `winapi.exe` and `everything.exe` (with three DLLs) run start to finish; `mac-loader run` loads and binds them | ✅ The runtime under Rosetta (CI): 87 of 87 tests at `3e1e9bf`, 90 of 91 at `11a5a6b` (the miss was the test's own expectation, fixed in `c50fb30`), 92 + 5 of 92 + 5 at `c9f9c7d`. ✅ **The whole program at `c9f9c7d`**: linked as a Mach-O x86-64 executable; `--help`, `inspect` and `run hello.exe` under Rosetta as on Linux | The Metal backend, written here now: ✅ M1, the window (seen on a Mac); ✅ M2, the device and the screen, and ✅ M3, memory (both written; the Mac job will run them on its GPU); **next M4, shaders** ([the plan](#-the-metal-backend-the-plan)). Then input and fonts |
| 🍷 **Wine** (the Mac kit) | Retired this round. The code it added stays (much of its memory work helps the native build too); the workflow that built the Windows program and packed the kit is deleted | ❌ Never | Nothing: see [the Wine road](#-the-wine-road-in-plain-words) for its history |
| 🪟 **Windows** | No longer a target. The Windows code paths are still in the source (`cfg(windows)`), but nothing builds or tests them | n/a | Nothing |

---

## 🖥️ This round: Mac-Loader itself, as a macOS program

### The problem, in one paragraph

`mac-loader-native` could run a Windows program. But the loader, the part that emulates the
console and translates its graphics, was written for Windows from top to bottom:
- it calls Windows through Microsoft's `windows-sys` and `windows` crates in hundreds of places;
- its callbacks were written `extern "system"`;
- its hooks are assembly with Windows-only directives;
- it links to `kernel32` and `user32` by name;
- it uses `std::os::windows` for files.

There were three ways forward:
- **Port every call site to POSIX.** That means months, and touching most of 117,000 lines of
  GPU code that the Metal backend will rewrite anyway.
- **Keep running the loader under Wine.** That is the road being retired.
- **Let the loader keep calling Windows, and have `mac-loader-native` answer.**

We chose the third. Because the game's calls already go to `mac-loader-native`, the loader's
calls landing there too means one Windows for both.

### The eight steps it took

| # | Step | What it took | Where |
|---|---|---|---|
| 1 | **Make the Windows bindings exist on macOS** | Microsoft's `windows` crate begins with `#![cfg(windows)]`: on a Mac it is empty, and every D3D12 type disappears. It, `windows-core`, `windows-strings` and `windows-future` are vendored. The gate is removed and the Windows-only items are widened to Unix. The crate is pruned to the features the loader uses: about 4 MB left of 114. | `third_party/`, `[patch.crates-io]` in `Cargo.toml` |
| 2 | **One calling convention** | `extern "system"` is Windows' convention on Windows and the C one everywhere else, but `mac-loader-native` calls everything the Windows way. Every function the title or the runtime calls back became `extern "win64"`. Callbacks handed to Windows bindings (which still type them `"system"`) go through `mac_loader_core::callback!`. The C runtime's own callbacks (`signal`, `atexit`) became `extern "C"`. | Across `apps/` and `crates/`; the macro in `mac-loader-core/src/lib.rs` |
| 3 | **Portable assembly** | `asm_label!` (Mach-O wants `_name`), `asm_def!` and `asm_seh!` (Windows' unwind directives, empty elsewhere), `asm_text!` (the section line). The hooks, the HLE thunks and the GPU's fault-safe copies use them. | `mac-loader-core/src/lib.rs`, `mac-loader-gpu/src/safecopy.rs`, `apps/mac-loader/src/hooks.rs`, … |
| 4 | **Windows-only link attributes** | `#[link(name = "user32")]` and friends (and `kind = "raw-dylib"` for ntdll) became `cfg_attr(windows, …)`. On a Mac those symbols come from the shim. | wherever `#[link]` was |
| 5 | **`std::os::windows` everywhere** | `mac_loader_core::os` is `std::os::windows` on Windows, and the same trait names over POSIX elsewhere: wide strings as UTF-16, positioned reads as `pread`/`pwrite`, share modes accepted, a Windows handle from the shim turned into a file descriptor. | `mac-loader-core/src/os.rs` |
| 6 | **The shim** | `mac-loader-win32`: thunks, stand-ins, the eight written here. `mac-loader-core` depends on it, so every test binary in the workspace links it too. | `crates/mac-loader-win32/src/lib.rs` |
| 7 | **Start-up wiring** | `main` calls `mac_loader_win32::init()` (looks every forwarded function up once) and registers the loader's thread notifier with `mac_loader_native::teb::register_dll_entry`, so the title's threads reach the loader's `DllMain`-style hook as they would on Windows. | `apps/mac-loader/src/main.rs`, `mac-loader-loader/src/threads.rs` |
| 8 | **Build steps that needed Windows** | `apps/mac-loader/build.rs` compiles hand-written replacement shaders with Microsoft's `dxc`. Off Windows a failure is now a `cargo:warning`, not a panic, and the shaders are simply absent. | `apps/mac-loader/build.rs` |

## 🔌 The shim, inside out

**How the link finds it.** Off Windows, the `link!` macro of `windows-sys` and `windows` turns
every Windows function into a plain C symbol: `GetCurrentThreadId` becomes an undefined
`_GetCurrentThreadId` with the C calling convention. Nothing in the program defines it, so
without the shim the macOS link stops with 175 `undefined symbol` errors. The shim defines every
one of them in assembly, with one `global_asm!` block per list:

```rust
forwarded! {
    0 AddVectoredExceptionHandler
    1 CancelIoEx
    ...
    15 GetCurrentThreadId
    ...
    72 WriteFile
}
stand_ins! {
    0 AdjustWindowRect = 0,
    ...
    11 D3D12CreateDevice = E_NOTIMPL,
    ...
    91 XInputGetState = ERROR_DEVICE_NOT_CONNECTED,
    ...
}
```

Each forwarded name becomes `mov eax, <index>; jmp forward`. Each stand-in becomes
`mov edi, <index>; jmp missing`.

**`forward`, the fast path** (a naked function: no prologue the compiler adds):

1. `lea r11, [rip + TARGETS]` and `mov r11, [r11 + rax*8]`. The real function's address, from
   a table of 73 that `init()` filled at start-up.
2. `test r11, r11; jz slow`. Not looked up yet (only if `init()` has not run).
3. On macOS, `cmp qword ptr gs:[0x30], 0; je slow`. Does this thread have a Windows thread
   block? macOS reserves that slot for exactly this. On Linux there is no cheap way to know, so
   every call takes the slow path. That is fine for tests.
4. A 0x60-byte frame: 32 bytes of shadow space plus room for arguments 5 to 12. `r8`, `r9` and
   six stack words are copied up, then `r9←rcx, r8←rdx, rdx←rsi, rcx←rdi`, `call r11`,
   `leave`, `ret`.

Nothing is saved around the call. Windows' convention keeps every register the C one does,
plus `rsi`, `rdi` and `xmm6–15`. No forwarded function takes more than twelve arguments, a
float or a structure by value. The widest, `RtlVirtualUnwind`, takes eight; `CreateFileW`'s
seven have a test of their own.

**The slow path** saves `rdi rsi rdx rcx r8 r9` and `xmm0–3`, then calls
`enter(index)`, which does two things:
- `ensure_teb()`: give this thread a TEB if it has none. It is kept in a thread-local `OWN_TEB`
  and freed when the thread ends; an `ATTACHING` flag stops the recursion when making one calls
  back in.
- `target(index)`: look the function up if needed, with `mac_loader_native::kernel32::resolve`.

Then it restores everything and jumps back into the fast path. In the shim's first version
(`204b396`) every call went this way, through two Rust thread-locals. On macOS a thread-local access is a
call into the dynamic linker (`tlv_get_addr`), so it was the obvious thing to remove.

**`missing`, the stand-ins.** On the first call it logs
`mac-loader-win32: <name> is not there in the native macOS build (returns 0x…)`. Every call
sets `ERROR_CALL_NOT_IMPLEMENTED` (120) and returns the function's own failure value:
- `E_NOTIMPL` for D3D12/DXGI;
- `INVALID_HANDLE_VALUE` for snapshot and device-list handles;
- `ERROR_DEVICE_NOT_CONNECTED` for XInput;
- `GDI_ERROR` for glyphs;
- `0` or `FALSE` for most of `user32`.

The loader already has a path for each of those failures, so a stand-in leads it into code
that exists and is tested on Windows.

**The eight written for macOS:**
- `ReadProcessMemory` and `NtWriteVirtualMemory` on our own process. The loader uses these to
  touch game memory that may vanish under it. They map to `mach_vm_read_overwrite` and
  `mach_vm_write`, which fail with an error code instead of a crash. On Linux they use
  `process_vm_readv`/`writev`.
- `mac_loader_handle_into_fd` and `mac_loader_fd_to_handle`. These bridge `std::fs::File` and
  `mac-loader-native`'s handle table, through new `handle_into_fd`/`fd_to_handle` functions in
  the runtime.
- Four `mac_loader_d3d12ma_*` entry points. The GPU memory allocator is a C++ library on
  Windows; here they say "no allocator", with their out pointers zeroed.

### ⌨️ The keyboard on macOS

`crates/mac-loader-win32/src/keyboard.rs` (new) turns six keyboard stand-ins into real
functions. This is how the title's keys travel:

1. `mac-loader-hle`'s `gameinput` poll thread asks `GetForegroundWindow` and
   `GetWindowThreadProcessId` whether the window in front is this process's. Once the game
   window exists ([the game window](#-the-game-window-on-macos)), the answer is that window
   while it has the keys, and nothing while another app is in front. Before any window is
   made, the keyboard answers yes: a pseudo-window `0x4D414357` that belongs to this process.
   `MAC_LOADER_MAC_KEYBOARD=0` turns the keyboard off.
2. It then calls `GetAsyncKeyState` for every virtual key from 0x08 to 0xFE. The keyboard
   looks each one up in a table of about 110 keys, as (virtual key, Windows scan code, Mac key
   code). It asks Quartz, `CGEventSourceKeyState(kCGEventSourceStateCombinedSessionState,
   code)`, and answers `0x8000` while the key is held. Once a window exists, the answer comes
   from the window's own key and mouse events instead (below). Some keys are special:
   - plain Shift, Ctrl and Alt are either side;
   - Enter is either Return or the keypad's Enter;
   - the mouse buttons go to `CGEventSourceButtonState`.
3. For each held key it calls `MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX)` for the scan code,
   with `0xE0` for the extended keys. The stand-in pad and mouse-and-keyboard read letters by
   their scan code, meaning their place on the keyboard.

Why the places line up: Mac key codes (`kVK_ANSI_W` and the rest) name physical places, as
Windows scan codes do. So "W" in the table is the key at W's place on any layout, and an
AZERTY player's movement keys are ZQSD, as on Windows. Virtual keys and characters follow the
US layout. `GetKeyboardLayout` answers US English, and `MapVirtualKeyExW` ignores its layout.

**The window's events, once there is a window.** Each key the window gets (a key event, or
a modifier's "flags changed") marks its virtual key held or let go, and so do the mouse
buttons. `GetAsyncKeyState` reads those marks. They need no permission at all, and when the
window loses the keys every mark is cleared, so no key stays stuck down after Command+Tab.

**The permission (before a window exists).** macOS may treat reading the keyboard as "input monitoring". On the first
read the keyboard calls `CGPreflightListenEventAccess()`. If that says no, it calls
`CGRequestListenEventAccess()` (which shows macOS' prompt and lists the program in System
Settings) and logs what to do. Which program gets listed depends on how Mac-Loader was started
(usually the terminal app). Apple's documentation does not say whether
`CGEventSourceKeyState` itself needs the permission, so this has to be seen on a real Mac.

**Its tests** (10, in the module):
- W/A/S/D/Q/Z have their US scan codes, both ways;
- the extended keys carry the prefix;
- plain Shift, Ctrl and Alt map to either side;
- characters follow the US layout;
- the table lists every virtual key, scan code and Mac key once (Enter twice, by design);
- "our window" is in front and belongs to this process;
- a number that is no virtual key is never down;
- Mac key codes name their keys (Return, the keypad's Enter, right Option as right Alt);
- keys held in a window are let go with its focus;
- off the Mac, no key is ever down.

The last test does not run on the Mac CI. There the first read could put up the permission
prompt, which nobody would answer.

**Its tests** (`crates/mac-loader-win32/tests/`, 4):
- `CreateFileW` called with all seven arguments through the shim;
- a handle-to-descriptor round trip;
- copies of the process's own memory failing safely on an unmapped page;
- every stand-in's return value.

### 🪟 The game window on macOS

`crates/mac-loader-win32/src/window.rs` (the Windows half) and `src/window/appkit.rs` (the
Mac half) are milestone M1 of [the Metal backend](#-the-metal-backend-the-plan). Both are new.
The GPU layer makes its window as any Windows program does (`mac-loader-gpu/src/host.rs`,
`make_window`): it registers a class, calls `CreateWindowExW`, and runs a
`GetMessageW`/`DispatchMessageW` loop on a thread of its own. The title does the same through
`mac-loader-hle`'s `lifecycle` module, which also puts its own procedure in front of the
title's with `SetWindowLongPtrW` and `SetPropW`. All of those calls now land here.

**What a window is.** An HWND (small, 16-aligned numbers from `0x10010` up, like Windows'
own) stands for a record with:
- the class's window procedure;
- the Windows thread that made the window (its queue gets the window's messages);
- the client size in pixels;
- whether it has the keys, and whether it is in the Dock;
- its styles, its user value and its props;
- on macOS, its `NSWindow`, content view and `CAMetalLayer`.

`window::metal_layer(hwnd)` hands the layer to the swap chain (M2).

**Two threads, one window.** AppKit insists on the main thread. Windows lets any thread own a
window. So the two are joined like this:
1. `mac-loader run` starts the title's main thread, then runs `window::run_main_loop` on the
   real main thread until the title's thread ends (`apps/mac-loader/src/run.rs`).
2. A thread that calls `CreateWindowExW` hands the AppKit work to the main thread and waits for
   it. The main thread builds the `NSWindow`, gives its content view a `CAMetalLayer`, centres
   it, and brings it to the front.
3. The window's messages go to the queue of the thread that made it, so its own
   `GetMessageW` loop gets them, as on Windows.

Until the first window is asked for, AppKit is not started at all. A run that never makes a
window, like CI's `hello.exe`, never shows an icon in the Dock. The first window turns
Mac-Loader into a regular app, with a Dock icon and the keys.

**The Mac's events, as messages:**

| On the Mac | The window procedure gets |
|---|---|
| A key (key down, key up, repeat) | `WM_KEYDOWN`/`WM_KEYUP`, with Windows' scan code, extended bit and repeat bits in `lParam`; with Option held, `WM_SYSKEYDOWN`/`WM_SYSKEYUP` and bit 29 (Alt) |
| Shift, Control, Option, Command alone | The same, for `VK_SHIFT`, `VK_CONTROL`, `VK_MENU` (as a system key, as on Windows) and the Windows keys, left and right told apart by the scan code |
| Mouse buttons, moves, the wheel | `WM_LBUTTONDOWN` … `WM_XBUTTONUP`, `WM_MOUSEMOVE` and `WM_MOUSEWHEEL` at client pixels (top left is 0,0), with `MK_*` flags. Presses count inside the client area; releases and drags anywhere, as Windows' capture gives them |
| The window gains or loses the keys (or the app does) | `WM_ACTIVATE`, then `WM_SETFOCUS` or `WM_KILLFOCUS` |
| Resized, full screen, another screen's scale | `WM_SIZE` with the new client size in pixels |
| Into the Dock and back | `WM_SIZE` with `SIZE_MINIMIZED`, then `SIZE_RESTORED` |
| The close button, Command+W, Command+Q | `WM_SYSCOMMAND` with `SC_CLOSE`. The window stays: what the procedure does decides. The title's procedure (`lifecycle`) suspends the title and ends the process; the default procedure turns it into `WM_CLOSE`, which ends Mac-Loader |

Two keys never reach the procedure. Option+Return (the layer's Alt+Enter) and
Control+Command+F switch the window into macOS' own full screen and back. The layer's
Windows code for Alt+Enter makes a borderless window cover the monitor with
`SetWindowPos`, which a Mac window does better itself, so the key goes to macOS instead. The
swap chain does not mind: the layer's drawable keeps the swap chain's size and is stretched
to the window, which is what the layer's own notes already say happens on Windows.

**How the main loop runs.** Each turn of the loop on the main thread does four things:
1. It runs the work other threads queued.
2. It waits up to 50 ms for AppKit's first event, then takes every event that is there.
3. It lets AppKit update its windows.
4. It polls each window: does it have the keys, is it in the Dock, has its size changed?

Work queued from another thread wakes the wait at once (an application-defined event posted
from that thread). A thread that asks for a window before the main thread has started the
loop waits up to 10 seconds for it.

**Keys and the mouse are not sent on to AppKit** unless Command is held, so keys no view
takes make no beep, and Command's shortcuts still work. Mouse events always go on, so the
title bar still drags and the edges still resize.

**Its tests** (3, in the module): messages queue per thread and `WM_QUIT` ends the loop; a
class is remembered by name, an unknown class makes no window, and off the Mac no window is
made; a window keeps its procedure, styles, user value and props (names are not
case-sensitive), a procedure put in front gets the messages, the default procedure turns the
close command into `WM_CLOSE`, a posted message reaches the window's procedure through its
thread's queue, and the window is in front once it has the keys. The example
(`examples/window.rs`) makes a real window on the Mac.

**Not done yet:**
- **Mouse look.** The mouse-and-keyboard layout reads raw input (`RegisterRawInputDevices`,
  `WM_INPUT`, `GetRawInputData`), and `ClipCursor` and `ShowCursor` capture the pointer. Those
  are still stand-ins. The Mac side would be the mouse events' deltas while the pointer is
  hidden and held still (`CGAssociateMouseAndMouseCursorPosition`).
- **The title's own window calls.** The title imports its window functions from the
  `ext-ms-win-rtcore-ntuser-*` API sets. Only `CreateWindowExW`/`A` have a Mac-Loader entry
  (`mac-loader-hle`'s `lifecycle`). The rest (`RegisterClassExW`, the message loop) need
  `extern "win64"` entries that call this module, once `census` on the game lists them.
- **Window placement.** `SetWindowPos`, `Get`/`SetWindowPlacement`, `MonitorFromWindow` and
  `GetMonitorInfoW` are stand-ins. Only the Windows way of Alt+Enter needs them.

### What the loader's start-up looks like through it

From the Linux native build, `run --execute hello.exe`, trimmed. Every `WARN` from
`mac_loader_win32` is a stand-in being called the first time:

```text
WARN mac_loader_win32: GetSystemFirmwareTable is not there in the native macOS build (returns 0x0)
build          unknown (e5654dc5…)
mapped at      0x140000000 (preferred 0x140000000)
bound          hello.exe: 3 hle, 20 host, 0 title, 0 missing
settings       …/data/00000000/settings.ini: every option at default (the title's own values)
WARN mac_loader_win32: GetKeyboardLayout is not there … (returns 0x0)
WARN mac_loader_win32: HidD_GetHidGuid is not there … (returns 0x0)
WARN mac_loader_win32: SetupDiGetClassDevsW is not there … (returns 0xffffffffffffffff)
INFO xmem: reserved low-4GiB cushion for 32-bit title allocations at=0x10000 size_mb=512
INFO thread placement: the host's cores are all alike to the process; nothing is bound
WARN mac_loader_win32: timeBeginPeriod is not there … (returns 0x0)
WARN hook: none for this build (constant buffer uploads): tables' constant views are copied
Error: no table of the pieces' functions for this build (pieces): streamed buffers cannot be bound
```

Read it as a story:
1. The loader asks the firmware which machine this is, and gets nothing.
2. It maps the program and binds every import.
3. It looks for keyboards and controllers and finds none.
4. It reserves the console's low memory and spreads its threads.
5. It asks for 1 ms timer precision. That stand-in is harmless: macOS timers are already precise.
6. It goes looking for the game's own functions, which a test program does not have.


## 🏷️ The rename: larp → Mac-Loader

The owner asked for "everything", so everything was renamed:

| Before | Now |
|---|---|
| `larp`, `larp.exe` | `mac-loader` |
| `crates/larp-{core,formats,game,gpu,hle,loader,native,pe,pipeline,shader,tracy,win32}` | `crates/mac-loader-…` |
| `apps/larp` | `apps/mac-loader` |
| `larp_core::…` (Rust paths) | `mac_loader_core::…` |
| `LARP_*` environment variables (more than 200 names) | `MAC_LOADER_*` |
| `~/.cache/larp`, `.larp-root` | `~/.cache/mac-loader`, `.mac-loader-root` |
| `--cfg larp_native` | `--cfg mac_loader_native` |
| the log filter `info,larp=debug` | `info,mac_loader=debug` |
| "larp" in prose | "Mac-Loader" |

**How it was done.** A script went through every text file and decided by context:
- Rust identifiers became `mac_loader`;
- strings, paths and crate names became `mac-loader`;
- prose became "Mac-Loader";
- upper-case names became `MAC_LOADER_`.

Some things were protected:
- upstream names (`larp-amd`, `larpcity/larp`, `gamingwithhomie/larp`, `VIda-LARP`);
- `third_party/`, `CHANGELOG.md` (history) and `Cargo.lock` (regenerated instead);
- the C sources of the test programs, where only comment lines changed.

**What kept an old name, and why:**
- **Strings compiled into the test programs.** `Local\larp-everything`, `LARP_WINAPI` and a few
  others live inside the checked-in `.exe` files, and their sources and tests must match those
  bytes. Rebuilding the fixtures just to rename strings would have meant re-checking each one,
  for nothing.
- **`CHANGELOG.md`.** It is upstream's history.

**What broke, and how it was found.** The test suite caught all of it:
- `b"larp"` (4 bytes) became `b"mac-loader"` (10 bytes) in three fixed-size places. The direct
  storage store's 16-byte file magic is now `b"mac-loader ds\0\0\0"`. A fake device id's 4-byte
  tag is now `b"MacL"`. A C runtime test copied into an 8-byte buffer and now builds
  `"mac!" + "!!!"`.
- A shell variable in the workflow named `larp` turned into `mac-loader`, which is not a valid
  shell name. It is now `bin`.
- The README badge's `Rust-larp--native` needed shields.io's doubled hyphens:
  `Rust-mac--loader--native`.

## 🍏 Mac only: what changed and why

The owner's words: "I wanna Mac only no windows shot and speed up". So:

| Change | Detail |
|---|---|
| **The Windows build is gone** | `.github/workflows/mac-kit.yml` (build `mac-loader.exe` on `windows-latest`, pack the Wine kit) is deleted. The `cfg(windows)` code paths stay in the source; nothing builds them. |
| **`rust-toolchain.toml`** | `targets = ["x86_64-apple-darwin"]`, so rustup installs the macOS target on any machine that builds the project. |
| **`cargo mac`** | Alias for `cargo build --release -p mac-loader --target x86_64-apple-darwin`. |
| **`cargo mac-test`** | Alias for the runtime's and the shim's tests on the macOS target. |
| **CPU flags for Rosetta** | `[target.x86_64-apple-darwin] rustflags`: `target-cpu=x86-64-v2` plus `+avx,+avx2,+fma,+f16c,+bmi1,+bmi2`. Rosetta translates all of these on macOS 15 and later. The game's own code needs AVX2 anyway, so a Mac that runs the game runs the loader. |
| **The native workflow is the main CI** | `.github/workflows/native.yml` watches `crates/**`, `apps/**`, `third_party/**`, `Cargo.toml` and `Cargo.lock`. See [Tests and CI](#tests-and-ci) below. |
| **`build.rs` off Windows** | No `dxc`: a warning, not a failure. |

### Tests and CI

`.github/workflows/native.yml`, two jobs:

- **Linux (x86-64):**
  1. the runtime's tests, debug and release;
  2. `hello.exe`, `winapi.exe` and `everything.exe` through the `run` example;
  3. the shim's tests;
  4. the build of `mac-loader` with `--cfg mac_loader_native` (in `target/native`);
  5. **`cargo test --workspace`**, all 460 tests (the Metal backend's feature answers, format
     table, layouts and root signatures among them);
  6. `mac-loader --help`, `inspect` and `run hello.exe` with `MAC_LOADER_SHADER_REPLACE`
     pointing at an empty folder;
  7. `run --execute hello.exe`, which must log the cushion below 4 GiB.
- **macOS (Apple silicon, Rosetta):**
  1. install Rosetta;
  2. the runtime's tests, with one thread and then many;
  3. the three programs;
  4. the shim's tests on `x86_64-apple-darwin`;
  5. `cargo build --release -p mac-loader --target x86_64-apple-darwin`;
  6. the same three commands;
  7. upload of **`mac-loader-macos-native`**;
  8. the low memory: a one-page `__PAGEZERO` (`otool`), and `run --execute` must log the
     cushion;
  9. the game window (`--example window`);
  10. **the Metal backend's tests** (`cargo test -p mac-loader-metal`), on the runner's GPU;
  11. **a frame cleared and shown** (`--example clear`).

  Steps 9 to 11 may fail without failing the job until they have been seen to work on the
  runner. GitHub's Apple silicon runners are virtual machines whose GPU is a paravirtual one,
  so a Metal failure there needs a look at the log before it is taken as a bug.

## ✅ What was checked, and what was not

| Check | How | Result |
|---|---|---|
| The whole workspace's tests, native build | `RUSTFLAGS="--cfg mac_loader_native" cargo test --workspace` on Linux x86-64 | ✅ **460 passed, 0 failed** (after the fixes below; 445 at M2, 419 at the rename) |
| The Metal backend, off the Mac | `cargo test -p mac-loader-metal` on Linux | ✅ 26 of 26: the feature answers (6), the format table (7), layouts and footprints (7), root signatures (5), the shaders' entries (1) |
| The Metal backend, type-checked and linted for the Mac | `CC_x86_64_apple_darwin=clang cargo clippy --target x86_64-apple-darwin -p mac-loader-metal -p mac-loader-win32 -p mac-loader --all-targets`; `cargo check` of `mac-loader` and the runtime with their tests | ✅ Clean (only the known `strlen` warning of `windows-strings`) |
| **The Metal backend on a Mac** | The Mac job's steps: the backend's 16 Mac-only tests (a clear, buffers, textures, copies, placed resources, descriptors, samplers, root signatures and depth clears read back from the GPU) and `--example clear` | ⏳ Not run yet: they run on the next Native port run (on `main`, or started by hand) |
| The runtime | `cargo test -p mac-loader-native` | ✅ 91 library + 5 program tests |
| The shim | `cargo test -p mac-loader-win32` | ✅ 17 of 17 |
| The program, natively | `--help`, `inspect`, `run hello.exe`, `run --execute hello.exe` | ✅ As shown above |
| macOS type check | `CC_x86_64_apple_darwin=clang cargo check --target x86_64-apple-darwin -p mac-loader -p mac-loader-win32 -p mac-loader-native --tests`, with the CPU flags | ✅ Clean |
| **The macOS link and run** | The Native port workflow's Mac job at `c9f9c7d` (GitHub's Apple silicon runner, Rosetta) | ✅ **Linked** (`Mach-O 64-bit executable x86_64`); `--help`, `inspect hello.exe --imports` and `run hello.exe` print what they print on Linux; the runtime's 92 + 5 and the shim's 4 tests pass; artifact `mac-loader-macos-native` kept |
| The loader's assembly for Windows (checked before the rename, while Windows was still a target) | `cargo check --target x86_64-pc-windows-msvc -p larp-loader` | ✅ The SEH directives still come out in the right order there |

Tests that failed along the way, and their fixes:
- **`ziplogs` redaction** looked only for `USERNAME`. It now uses `USER` too, also redacts
  `/Users/<name>` and `/home/<name>`, and skips when there is no name.
- **The language catalogs** were missing `menu.choice.3_levels_down` in six languages.
  (It was missing before the rename too.)
- **Two button-prompt font tests** need a Windows system font through GDI. They are
  `#[cfg(windows)]` until Core Text.
- **The `strcpy` test** had an 8-byte buffer (see the rename).
- **A `move_data` doctest** came from a re-export that needed the native cfg.

**Warnings the Mac build prints, all harmless for now:**
- `suspicious definition of the runtime strlen symbol` in `third_party/windows-strings`. Its
  Unix code declares `strlen(PCSTR)`, and `PCSTR` is a transparent wrapper over the
  `*const u8` the lint expects. An `#[allow]` on that block would quiet it.
- `translation-manifest.txt is not for these sources`. The rename changed the text of the
  shader translator's sources, and the manifest records a digest of them. The shader cache
  then keys on the sources themselves, so translations are made again once and nothing is
  wrong. Regenerating the manifest needs a corpus of game shaders
  (`cargo test -p mac-loader-gpu --release --lib shader_manifest::translation_manifest -- --ignored`
  with `MAC_LOADER_CHECK_CORPUS`).
- `replacement shaders not compiled (86 failed …)`: no `dxc` on the Mac, as intended.
- A few unused-code warnings (`stop_rumble`, `slots`, `mfg_loaded`) in code that only Windows
  reaches.

**Not checked yet:**
- **The `gs:[0x30]` fast path, measured.** The start-up of `run` calls through the shim and
  worked on the Mac, so the check runs without trouble there. Nothing counts yet how many
  calls take the fast path. If it ever misbehaves, replace `teb_or_slow!()` for macOS with the
  Linux version (`jmp 3f`): a one-line fallback at the cost of speed.
- **`run --execute` on a Mac.** CI runs `run` without `--execute`; the start-up shown above has
  only run on Linux.
- **The CPU flags under Rosetta, in hot code.** The Mac build used them and the program ran,
  but `run` without `--execute` reaches little of the code they speed up.
- **The loader's threads on a Mac.** They get TEBs from the slow path. The title's threads get
  thread notifications. Both are tested on Linux only.
- ~~**Low memory, on the Mac.**~~ ✅ Seen at `a0ec62e`: one page of `__PAGEZERO`, and the
  512 MiB cushion reserved below 4 GiB (at `0x6ef0000`) under Rosetta.
- **The keyboard on a real Mac.** Its table and plumbing are tested on Linux. Whether Quartz
  needs Input Monitoring for `CGEventSourceKeyState`, and the keys under Rosetta, can only be
  seen on a Mac with someone typing. (With the game window, keys come from its events and
  need no permission.)
- **The game window, used by a person.** The CI example makes the window and checks that its
  messages reach its procedure. The keys, the mouse, full screen, the Dock and the close
  button want a person at a Mac.
- **The Metal backend, on any Mac.** M2 and M3 build for macOS and their platform-independent
  parts are tested, but no Metal call of them has run yet: the GPU tests and the `clear`
  example run first in the Mac CI job. Worth a look there:
  - whether `nextDrawable` gives drawables to a window on the runner's desktop (no drawable
    means `Present` drops the frame and counts it; the example then fails with "no frame was
    shown");
  - the `MTLSharedEvent` listener's thread, which sets Windows events;
  - the colour read back from the cleared texture (`a_clear_reaches_the_texture`);
  - M3's: typed buffer views whose offset is off Metal's alignment (they start at the aligned
    address before it and carry the elements to skip in the shaders' entry); BC copies to
    small mips; the depth
    and stencil planes of a `D32_FLOAT_S8X24_UINT` clear read back; whether the runner's
    paravirtual GPU allows placement heaps at all.
- **The shaders' entries against Apple's header.** `ir.rs` writes the 24-byte entries of
  `metal_irconverter_runtime.h` from its documented layout; M4 should check them against the
  header itself before the first shader reads one.
- **The GPU layer on the backend.** `host.rs`'s start-up has not been run against it. It should
  get through the device, its feature questions, the swap chain and now its first buffers
  and heaps, then stop at the first method M4 or M5 writes (a pipeline state, most likely).
  The stubs' log (`mac-loader-metal: <method> is not written yet`) names it.

## 🎨 The Metal backend: the plan

**Mac-Loader writes the GPU part itself now.** Until December 2026 the owner meant to write
it; then they handed it over ("y gonna make the metal backend and game window"). This is the
plan, and where it stands.

**The approach: D3D12 over Metal, under the GPU layer.** `mac-loader-gpu` is about 117,000
lines that drive D3D12. Rewriting them for Metal would mean a second GPU layer to keep in
step with the first. Instead, the backend gives the GPU layer what it already calls:
`D3D12CreateDevice`, `CreateDXGIFactory2` and the interfaces they hand out (`ID3D12Device`,
`ID3D12CommandQueue`, `ID3D12GraphicsCommandList`, `IDXGISwapChain`, …), implemented over
Metal as COM objects written in Rust. That is what Apple's D3DMetal does for Wine. Here it is
in the same process, with no Wine, and it can be shaped to exactly what this one title uses.

It fits because of three things the native port already has:
- the `windows` crate's interfaces exist on macOS (vendored, gate removed);
- their vtables use `extern "system"`, which is the C convention off Windows, so a Rust
  object with the same vtable layout is what a call like `device.CreateCommittedResource(…)`
  lands in;
- the GPU layer's own code needs no change.

**The milestones:**

| | What | Status |
|---|---|---|
| **M1** | **The game window.** `NSWindow` with a `CAMetalLayer`, AppKit's loop on the main thread, the Mac's events as Windows messages, the message queues ([the game window](#-the-game-window-on-macos)) | ✅ Done, seen on a Mac |
| **M2** | **The device and the screen.** `D3D12CreateDevice` over `MTLCreateSystemDefaultDevice`; the command queue (`MTLCommandQueue`) and fences (`MTLSharedEvent`); `CheckFeatureSupport` answered for the A18 Pro; the DXGI factory and adapter (the GPU's name, its unified memory as the budget); a swap chain over the window's layer (`mac_loader_win32::window::metal_layer`); render target views, a command list that clears, `Present`. The goal: a frame cleared to a colour and shown ([M2 in plain words](#m2-in-plain-words-the-device-and-the-screen)) | ✅ Written; ⏳ to be seen on a Mac (CI: tests and `--example clear`) |
| **M3** | **Memory.** Committed and placed resources over `MTLBuffer`, `MTLTexture` and `MTLHeap`; upload and readback through unified memory; allocation sizes and copyable footprints; descriptor heaps with the shaders' entries in a Metal buffer; samplers; root signatures (serialized and read back); copies and depth clears as Metal blits and passes ([M3 in plain words](#m3-in-plain-words-memory)) | ✅ Written; ⏳ to be seen on a Mac (CI: 16 GPU tests) |
| **M4** | **Shaders.** `mac-loader-shader` already emits DXIL. Apple's Metal Shader Converter turns DXIL into Metal IR (a `metallib`), and its runtime header gives the root-signature layout it expects. Pipeline state objects over `MTLRenderPipelineState` and `MTLComputePipelineState` | ⏭️ **Next** |
| **M5** | **Command lists.** Draws, dispatches, the root arguments and descriptor tables, UAV clears, resource barriers (Metal's fences and memory barriers, with untracked heaps), queries | |
| **M6** | **What the title needs past that.** Mesh shaders (Metal 3's object and mesh stages), ray tracing (Metal's acceleration structures; the A18 Pro has both in hardware), enhanced barriers, frame pacing for a 60 Hz panel | |

**Where the native build meets it today:**

| Place | What happens today |
|---|---|
| `mac-loader-gpu/src/host.rs` | `D3D12CreateDevice` → the shim's front door (`graphics.rs`) → the Metal backend, which `mac-loader` installs at start-up on a Mac: a Metal device behind the same `ID3D12Device` interface. Elsewhere (the Linux native build) no backend is installed and it answers `E_NOTIMPL` as before. |
| `CreateDXGIFactory1/2` | The backend's factory: one adapter, and swap chains over the window's `CAMetalLayer`. |
| Resources, heaps, descriptors, samplers, root signatures, copies (M3) | Written: Metal buffers, textures and heaps behind the same interfaces. |
| Everything M4 to M6 adds (pipelines, draws, dispatches, queries, mesh shaders, ray tracing) | Generated stubs: `E_NOTIMPL`, a null or a zero, and a log line the first time each is called. |
| `D3D12SerializeRootSignature`, `…Versioned…` | The shim's front door hands them to the backend (`root::serialize`), which writes D3D12's binary format. |
| `D3DCompile` | `E_NOTIMPL`. |
| `mac-loader-shader` | Builds for macOS and emits DXIL. Apple's Metal Shader Converter turns DXIL into Metal IR, so the translator can stay. |
| `mac_loader_d3d12ma_*` | "No allocator": committed resources only. |
| `target/shader-replace/` | Empty on macOS (no `dxc`); point `MAC_LOADER_SHADER_REPLACE` at an empty folder. |
| `safecopy.rs`, `mapped.rs` | Already portable: fault-safe copies in portable assembly, mapped files over `mmap`/`msync`. |

### M2 in plain words: the device and the screen

Everything is in `crates/mac-loader-metal`. On a Mac, `mac-loader`'s `main` calls
`mac_loader_metal::install()` right after logging starts. That hands the shim's front door
(`mac_loader_win32::graphics`) two functions: `create_device` and `create_factory`. From then on
the GPU layer's `D3D12CreateDevice` and `CreateDXGIFactory2` reach Rust objects over Metal.

| File | What it is |
|---|---|
| `src/caps.rs` (any platform) | **What the GPU can do**, as `CheckFeatureSupport` answers it: `OPTIONS` to `OPTIONS21`, the architecture (unified memory, cache-coherent), feature levels (up to 12_0), shader models (up to 6.6), root signature 1.1, format support and multisampling, and DXGI's tearing. Answers are chosen for the A18 Pro: binding tier 3, heap tier 2, waves of 32, 64-bit integers, **enhanced barriers on** (the GPU layer will not start without them). Mesh shaders, ray tracing and depth bounds are said to be missing until M6 writes them. A question it does not know gets `E_INVALIDARG`, as from a driver that does not know it |
| `src/format.rs` (any platform) | **The formats**: 92 DXGI formats with their `MTLPixelFormat` and what each can do (read, render, blend, store, multisample, depth, stencil, block-compressed, show). `D24_UNORM_S8_UINT` is held as `Depth32Float_Stencil8`, because Apple GPUs have no 24-bit depth. The swap chain shows any format a layer takes (BGRA8, its sRGB form, RGB10A2, RGBA16F); for the others it converts in `Present` |
| `src/d3d12.rs`, `d3d12/metal.rs` | The entry points, the one device per process (as Windows gives the same device to a second call on the same adapter), the Metal device itself (`MTLCreateSystemDefaultDevice`, which needs CoreGraphics linked), and the stubs' log |
| `d3d12/factory.rs`, `adapter.rs` | `IDXGIFactory6` and `IDXGIAdapter4`. One adapter: the GPU's name, vendor `0x106B` (Apple), a LUID from Metal's registry id, and the GPU's recommended working set as both the dedicated video memory and the local budget (`QueryVideoMemoryInfo`). `EnumOutputs` says there is no output yet, which the GPU layer's HDR check takes as "no HDR" |
| `d3d12/device.rs` | `ID3D12Device` up to `ID3D12Device14`: the node count, the LUID, `CheckFeatureSupport`, and the M2 objects: queues, allocators, command lists, fences, descriptor heaps and render target views |
| `d3d12/queue.rs`, `fence.rs` | A queue is an `MTLCommandQueue`; `ExecuteCommandLists` encodes every list into one command buffer and commits it. A fence is an `MTLSharedEvent`: `Signal` from the CPU sets its value, from the queue it is encoded. `Wait` on the queue is kept and encoded at the start of the queue's next command buffer. `SetEventOnCompletion` sets the Windows event at once if the value is reached, or later from Metal's listener; with no event it blocks |
| `d3d12/descriptors.rs` | Descriptor heaps as arrays of slots. A CPU handle is a slot's address, and the increment is a slot's size, so the GPU layer's handle arithmetic works as written. A render target view holds the texture (a view of it when the format differs), its mip level and slice |
| `d3d12/resource.rs` | `ID3D12Resource2`, so far only the swap chain's back buffers: a private Metal texture that can be rendered to and read |
| `d3d12/list.rs` | `ID3D12CommandAllocator` and `ID3D12GraphicsCommandList7`. A list records commands in Rust and the queue encodes them. So far it records one, `ClearRenderTargetView`, which becomes a render pass that loads with the colour and stores. Barriers (`ResourceBarrier`, `Barrier`) do nothing: Metal tracks hazards itself for these resources |
| `d3d12/swapchain.rs` | `IDXGISwapChain4` over the window's `CAMetalLayer`. The back buffers are textures of the format asked for. `Present` takes the layer's next drawable, draws the back buffer into it with a full-screen triangle (a small Metal shader compiled once per format), and presents it on the swap chain's queue. The sync interval turns the layer's display sync on and off. Also `ResizeBuffers`, the frame latency (two or three drawables), and the sRGB colour space. Full screen is the window's own (macOS' full screen) |
| `d3d12/stubs.rs` (generated) | Every other method of every interface the objects implement: 179 of them at M2 (149 after M3), each answering as the API does when it fails and logging its name once |
| `d3d12/tests.rs` (Mac only) | One device per process, the adapter, fences from the CPU and the GPU (with a queue's `Wait`), lists, a clear read back from the GPU, the `Present` shader for each layer format |
| `examples/clear.rs` | The goal, seen: a window, then device, queue, factory, swap chain, views, and per frame a clear in a cycling colour, `Present` and a fence for two seconds (`MAC_LOADER_CLEAR_SECONDS`), resized once half way. It prints the frames shown and dropped |

M3 grew several of these files (`descriptors.rs`, `resource.rs`, `list.rs`, `device.rs`, the
stubs): see the next section.

### M3 in plain words: memory

M3 gives the GPU layer the memory a frame needs: buffers and textures to put things in, heaps
to place them in, descriptors that point at them, root signatures that say what a shader reads,
and copies between them. Still in `crates/mac-loader-metal`.

| File | What it is |
|---|---|
| `src/layout.rs` (any platform) | **D3D12's memory arithmetic, without a GPU.** Subresource numbering (mip, slice, plane), `GetCopyableFootprints`' answer (rows 256 bytes apart, each subresource on 512 bytes, BC formats by 4×4 block, depth and stencil as separate planes), a buffer's size and alignment (64 KiB, 4 MiB when multisampled), and which Metal storage a heap's properties ask for. Seven tests check it against D3D12's documented answers |
| `src/root.rs` (any platform) | **Root signatures.** The description (tables, constants, root descriptors, static samplers) owned in Rust; written as D3D12's own binary format (a DXBC container with an `RTS0` part) and read back from any blob in that format, versions 1.0 to 1.2. Also the `ID3DBlob` the serializers hand out. Five tests round-trip it |
| `src/ir.rs` (any platform) | **The shaders' view of a descriptor**: the 24-byte entry (GPU address, resource id, metadata) that Metal Shader Converter's shaders read from a descriptor table |
| `src/format.rs` | Gained each format's block size, its planes, and its depth family (`D24`/`D32`/`R32_TYPELESS`… → the Metal depth format) |
| `d3d12/resource.rs` | **Buffers and textures.** Committed (`CreateCommittedResource`, 1 to 3) and placed (`CreatePlacedResource`, 1 and 2) resources over `MTLBuffer` and `MTLTexture`, in the storage their heap asks for. `Map` and `Unmap` for upload and readback buffers (unified memory: the buffer's own bytes), `GetGPUVirtualAddress`, `GetHeapProperties`. Every texture dimension, arrays, cubes, mips and multisampling; a texture's view formats are allowed only when it needs them (typeless, castable, depth and stencil, swap chains) |
| `d3d12/heap.rs` | **Heaps** (`ID3D12Heap1`) over placement `MTLHeap`s, with hazard tracking on until M5's barriers |
| `d3d12/descriptors.rs` | **All the views.** Shader resource, unordered access, constant buffer, depth stencil and render target views; samplers (both versions, cached by description, since Metal allows few); descriptor copies. A shader-visible heap writes the shaders' entries into a Metal buffer beside its slots. Typed buffer views are texture views of the buffer |
| `d3d12/copy.rs` | **Copies as Metal blits**: buffer to buffer, buffer ↔ texture through footprints, texture to texture with boxes, whole resources; a plane at a time for depth and stencil. Bounds are checked before anything is encoded |
| `d3d12/list.rs` | The list records the copies and `ClearDepthStencilView` (a render pass with the depth and stencil to load) beside the clears of M2; the queue keeps one blit encoder open across a run of copies |
| `d3d12/signature.rs` | **Root signature objects** (`CreateRootSignature`): the blob read back, kept for M4's pipelines |
| `d3d12/device.rs` | Everything above reached from the device, plus `CreateHeap`, `GetResourceAllocationInfo` (all four) and `GetCopyableFootprints` (both) |
| `mac-loader-win32/src/graphics.rs` | `D3D12SerializeRootSignature` and `…Versioned…` moved from the stand-ins to the front door, which hands them to the backend |
| `d3d12/tests.rs` (Mac only) | Eight new GPU tests: buffers up and back, textures through footprints (RGBA8 arrays with mips, RGBA16F of odd size, BC1 and BC7), a region between textures, placed resources (and those that must not fit), allocation sizes, descriptors and their entries, samplers, root signatures, depth clears |

**What M3 leaves for later:**
- `Map` of a texture, and `WriteToSubresource`/`ReadFromSubresource` (the GPU layer copies
  through upload buffers instead);
- the depth plane of a 24-bit depth buffer in a copy (held in 32-bit floats here; logged);
- UAV counters and `ClearUnorderedAccessView*` (M5);
- reserved (tiled) resources, `OpenExistingHeapFromAddress`;
- min and max samplers before macOS 26 (Metal has no reduction mode before it);
- residency: `useResource`/`useHeap` for what the shaders reach through descriptors, and a
  registry from GPU address to buffer for root descriptors (both M5);
- untracked heaps and real barriers (M5).

**To write a method** (M3 onwards): add it to the object's own `impl` block (as
`pub(crate) fn`, with the trait's signature; `this: &Object_Impl` as the first argument if it
needs the COM object), then run `python3 crates/mac-loader-metal/gen/stubs.py`. The generator
calls the object's own method wherever one has the trait method's name. To add an object, list
it with its interfaces in the script's `OBJECTS`. To find what to write next, run the GPU layer
and read the `is not written yet` lines in the log.

**To give a stand-in a body:**
1. Delete it from `stand_ins!` in `crates/mac-loader-win32/src/lib.rs`.
2. Define it with `#[unsafe(no_mangle)] pub unsafe extern "C" fn Name(…)`. Use the C convention,
   because that is how the loader's code calls it.

**To route a stand-in to the runtime instead:**
1. Add it to `forwarded!`.
2. Write it in `mac-loader-native` as `extern "win64"` and export it.

**If the loader starts calling a new Windows function,** the macOS link names it as
`undefined symbol`.

---

## 🦀 The native port, layer by layer

Each layer stands on the ones above it in this table. Line counts include each layer's tests.

| # | Layer | Where | Lines | Tests | What it gives the program |
|---|---|---|---|---|---|
| 1 | Virtual memory | `src/vm.rs` | 844 | 13 | `VirtualAlloc` rules over `mmap`: reservations, commit, protections, guard pages, write watching, placeholders |
| 1 | Sections | `src/section.rs` | 399 | 9 | Shared memory and views, the shape of the console's memory API |
| 1 | Executables | `src/image.rs` | 485 | 8 | Loads a Windows `.exe` or `.dll`: relocations, imports, TLS, exception tables |
| 1 | Threads | `src/teb.rs` | 585 | 2 | Windows' thread block (TEB) at `gs`, per-thread TLS, TLS callbacks, DLL thread notifications, Windows thread ids |
| 1 | Process start | `src/process.rs`, `src/shared.rs` | 289 | 1 | Starts a title as Windows starts a process; the shared clock page at `0x7ffe0000` |
| 1 | Exceptions | `src/exception.rs`, `src/exception/` | 2,128 | 9 | macOS signals become Windows exceptions; `__try`/`__except`/`__finally`, unwinding, `setjmp`/`longjmp` |
| 2 | C runtime | `src/crt.rs`, `src/crt/` | 9,530 | 24 | 836 functions: `printf`, `malloc`, strings, files, time, maths, `_beginthreadex` |
| 3 | Whole programs | `examples/run.rs`, `tests/run_example.rs` | | 5 | Load, bind, run, exit with the program's code; the program's own DLLs from beside it |
| 4 | kernel32 | `src/kernel32.rs`, `src/kernel32/` | 10,580 | 26 (25 off a Mac) | 561 functions: the Windows API itself (below) |
| 5 | **…its newer parts** | `kernel32/{timer,pool,port,mapping,resource}.rs`, the loader in `module.rs` | (in the 10,580) | (in the 26) | Timers, the thread pool, completion ports, mappings, resources, DLLs, QoS, abandoned mutexes |
| 6 | **The loader itself on it** 🆕 | `crates/mac-loader-win32`, `mac-loader-core/src/{lib,os}.rs`, `third_party/` | 739 (the shim) | 4 (the shim) + the workspace's 419 | Mac-Loader's own 175 Windows imports answered: 73 forwarded, 88 stand-ins, 14 written for macOS (8 at first; then the keyboard's 6) |

The whole crate is about 25,900 lines. `mac_loader_native::bind(dll, symbol)` finds any import in the
C runtime first, then in kernel32, so a program can import a function from whichever DLL
name it likes (`kernel32`, `kernelbase`, `ntdll` or an `api-ms-win-core-*` set).

## 🧵 Layer 5 in plain words: the rest of the Windows API, and Mac tuning

What a game does besides "start a thread and open a file", in plain words:

| What | In plain words | Where |
|---|---|---|
| **Waits that wake the right thread** | Every waiting thread now sleeps on its own condition variable, listed under each object it waits for. Setting an event wakes the threads waiting on that event and nobody else. | `object.rs` |
| **Abandoned mutexes** 🆕 | Each thread lists the mutexes it owns. If it ends holding one, the mutex is freed and marked abandoned, its waiters wake, and the next wait to take it returns `WAIT_ABANDONED_0` plus its index (with "wait for all", the index of the first abandoned one), then the mark is cleared, as on Windows. The thread pool's waits count it as signaled. | `object.rs`, `thread.rs` |
| **APCs and alertable waits** | A thread can be handed a function to run "next time you are idle in an alertable wait" (`QueueUserAPC`, `SleepEx(…, TRUE)`, the `…Ex` waits). The wait then returns `WAIT_IO_COMPLETION`. Timers and `ReadFileEx` use this to call back. | `object.rs`, `thread.rs` |
| **Waitable timers** | Objects that become signaled at a time, once or every N ms, optionally queuing a routine as an APC. One service thread holds every timer in a sorted map and sleeps until the next. | `timer.rs` |
| **Timer queues** | The older timer API: callbacks run on the thread pool, with Windows' rules for deleting a timer whose callback is running (wait for it, signal an event, or `ERROR_IO_PENDING`). | `timer.rs` |
| **The thread pool** | Work items, pool timers, pool waits, pool I/O, cleanup groups, "when the callback returns, release this lock / set this event" actions, private pools, plus `QueueUserWorkItem` and `RegisterWaitForSingleObject`. Workers are real Windows threads (TEB, DLL thread notifications); one per processor at first, more when all are busy and work waits. | `pool.rs` |
| **I/O completion ports** | Queues of "this finished" packets that a pool of the game's own threads pulls from. Files tied to a port post a packet when an overlapped read or write finishes. Closing the port's last handle wakes its waiters with `ERROR_ABANDONED_WAIT_0`. | `port.rs`, `file.rs` |
| **File mappings** | `CreateFileMapping`/`MapViewOfFile` over the existing `section` layer: memory shared between views, named mappings, file-backed views, placeholders. | `mapping.rs` |
| **Resources** | Data compiled into an `.exe` or `.dll` (icons, strings, the game's own blobs), found by type, name and language straight from the mapped image. | `resource.rs` |
| **Real DLLs** | `LoadLibrary` maps a DLL file, loads what it imports first (recursively, reference-counted), runs its TLS callbacks and `DllMain`, and registers it for thread notifications; `FreeLibrary` undoes all of it. DLLs the *program* imports load before it starts, and `ExitProcess` tells them it is ending. A recursive loader lock makes `LoadLibrary` from inside `DllMain` work. | `module.rs`, `teb.rs`, `process.rs` |
| **`_beginthreadex`** | The C runtime's thread start (and `_beginthread`, whose handle closes itself). | `crt/runtime.rs`, `thread.rs` |
| **Mac tuning** | Priorities → QoS classes (P-cores/E-cores); our timer and wait threads at the top class so macOS does not let them drift; SRW locks spin up to 1,024 rounds before sleeping; mac-loader-native built as one code-generation unit in release. | `thread.rs`, `sync.rs`, `Cargo.toml` |

**The priority map** (`thread::host_priority`, tested on Linux, and on a Mac by reading back
`qos_class_self()`):

| Windows priority | macOS QoS class | Cores on Apple silicon |
|---|---|---|
| `TIME_CRITICAL` (15), `HIGHEST` (2) | user-interactive | performance, first in line |
| `ABOVE_NORMAL` (1), `NORMAL` (0) | user-initiated | performance |
| `BELOW_NORMAL` (-1) | utility | either |
| `LOWEST` (-2), `IDLE` (-15), background mode | background | efficiency |

A thread applies its own class (macOS only lets a thread set its own QoS): when it starts,
when it calls `SetThreadPriority` on itself, and at its next wait or sleep when another thread
changed its priority. On Linux the same map becomes nice values (-5, 0, 5, 15), and a refusal
(an unprivileged process may not raise its priority) is ignored.

**everything.exe** (`tests/fixtures/everything.c`, with `plugin.c`, `extra.c` and the `.rc`
files) is the end-to-end check: it prints 17 lines, compared exactly by
`tests/run_example.rs` and run by both CI jobs. It printed the same output 20 runs in a row.

## 🧩 kernel32 in plain words

When a Windows program wants something from the system (a thread, a file, a lock, the time) it
calls a function in `kernel32.dll`. mac-loader-native now answers those calls itself. What is in it,
file by file:

| File | What it covers |
|---|---|
| `kernel32.rs` | The function table, binding, the handle table, error codes (`GetLastError` values), string helpers that follow Windows' copy-out rules |
| `kernel32/park.rs` | An address-keyed parking lot (128 stripes): threads sleep on an address and are woken by it. Every lock below is built on it |
| `kernel32/sync.rs` | Critical sections, SRW locks, condition variables, `InitOnce`, `WaitOnAddress`, lock-free lists (SList), and ntdll's `Rtl*` names for them |
| `kernel32/object.rs` | Events, semaphores, mutexes (abandoned ones too), `WaitForSingleObject`, `WaitForMultipleObjects` (any or all), `SignalObjectAndWait`, named objects, `CloseHandle`, `DuplicateHandle` |
| `kernel32/thread.rs` | `CreateThread` (suspended or not), `ExitThread`, exit codes, thread names, `Sleep`, TLS slots, fiber-local storage with its callbacks |
| `kernel32/memory.rs` | `VirtualAlloc` and friends over `vm`, write watching, heaps (`HeapAlloc`, private heaps), `LocalAlloc`/`GlobalAlloc` |
| `kernel32/file.rs` | `CreateFile`, `ReadFile`/`WriteFile` (with overlapped offsets and events), file sizes, times and attributes, folders, `FindFirstFile`, paths, temp files, disk space, the console |
| `kernel32/system.rs` | Clocks (`QueryPerformanceCounter`, file times, calendar), time zone, CPU and memory info, the Windows version, processes, environment, errors, vectored handlers, unwinding, `EncodePointer` |
| `kernel32/module.rs` | `GetModuleHandle`, `GetModuleFileName`, `GetProcAddress` (also into the program's own exports), and the DLL loader: `LoadLibrary(Ex)`, `FreeLibrary`, the search path, `DllMain` |
| `kernel32/timer.rs` 🆕 | The timer service thread, waitable timers, timer queues |
| `kernel32/pool.rs` 🆕 | The thread pool (modern and old), its handle registry, callback instances, cleanup groups |
| `kernel32/port.rs` 🆕 | I/O completion ports |
| `kernel32/mapping.rs` 🆕 | File mappings and views |
| `kernel32/resource.rs` 🆕 | Resources, with Windows' language fallback |
| `kernel32/text.rs` | UTF-16 ↔ UTF-8 and other code pages, `lstr*`, string comparison and case mapping, the locale (en-US), `FormatMessage` |
| `kernel32/tests.rs` | 24 tests that call each area through its exported address, with Windows' calling convention (one runs on macOS only) |

### How it is built (the decisions worth knowing)

- **Locks live in the program's own memory, like on Windows.** A `CRITICAL_SECTION` or an SRW
  lock is a few bytes the program owns, often zeroed or copied by hand. mac-loader-native keeps all
  its state in those bytes (an SRW lock is one word: bit 0 for a writer, readers counted in
  twos) and parks waiting threads by address, so nothing is allocated behind the program's back
  and a zero-filled lock just works.
- **Waitable objects share one wait lock, but not one wake-up.** Events, semaphores, mutexes,
  threads, timers and ports are checked and taken under one global lock, which keeps
  `WaitForMultipleObjects(..., TRUE, ...)` (take all or nothing) simple and correct. Each
  waiting thread sleeps on its own condition variable, registered under the key (the state's
  address) of every object it waits for, and a change wakes only those threads. Lock order:
  the wait lock before a thread's APC queue; a timer's own lock before the wait lock.
- **Handles count in fours from `0x1000`**, as Windows' do. `-1` is the current process, `-2`
  the current thread, and the three standard streams have small fixed handles until the program
  replaces them with `SetStdHandle`.
- **Thread ids are Windows-style** (multiples of 4 from `0x100`), handed out by `teb`.
- **`ExitThread` jumps, it does not unwind.** Every thread starts through `call_guarded`, which
  saves its registers and stack pointer; `ExitThread` restores them and returns from there, so
  the program's frames are dropped exactly as Windows drops them. The entry point of the whole
  program runs the same way, so `ExitThread` on the main thread works too.
- **System DLLs are pretend modules; the program's own DLLs are real.**
  `GetModuleHandle("kernel32")` returns a page with a made-up but valid `MZ`/PE header, and
  `GetProcAddress` on it looks the name up in the Rust tables. A DLL file of the program's own
  is mapped and run for real. A DLL that is neither (a system DLL mac-loader-native lacks, such as
  `d3d12.dll`) fails `LoadLibrary` with error 126, which is what programs probing for optional
  DLLs expect.
- **One process state for both runtimes.** The environment, the command line and process exit
  live in the C runtime (`crt/runtime.rs`) and kernel32 uses the same ones, so
  `SetEnvironmentVariableW` and `getenv` agree, and `ExitProcess` flushes the C runtime's files.
- **Text is UTF-8 underneath.** The program's "ANSI" code page is 65001 (UTF-8); Windows-1252,
  Latin-1 and ASCII are also there for programs that ask by number.

### What is not in it yet

| Missing | Why it matters, and how hard |
|---|---|
| Truly asynchronous I/O | Every read and write finishes before the call returns, then reports the Windows way (event, port packet, pool callback or APC). Correct, but a slow read blocks its thread; a host I/O thread (or `dispatch_io` on macOS) would fix it |
| `SuspendThread` on a running thread, `TerminateThread`, `GetThreadContext` | POSIX cannot stop another thread from outside without signals; `SuspendThread` only counts today (with a warning) |
| `RtlAddFunctionTable` for generated code | Accepted and ignored, so an exception inside code the program generates cannot unwind |
| Processes, pipes, `DeviceIoControl`, file locks, directory change notifications | Rare in a game; add when the title's import list asks |
| C++ exceptions, `msvcp140` | The C++ side of the runtime: `_CxxThrowException`, `__CxxFrameHandler4`, the C++ standard library |
| Other system DLLs | `user32`, `gdi32`, `advapi32`, COM, `dxgi`, `d3d12`, `xaudio2`, `ws2_32`, `bcrypt`: refused at load with the list of names |

The real title's import list decides the order. A program that imports something missing is
refused at load with the list of names, so nothing fails quietly at run time.

## 🔧 Working on Mac-Loader (practical notes)

- **Build the program on a Mac:** `cargo mac` (the release build for `x86_64-apple-darwin`;
  the binary is `target/x86_64-apple-darwin/release/mac-loader`). `cargo mac-test` runs the
  runtime's and the shim's tests on the macOS target. Both are aliases in `.cargo/config.toml`.
- **Build and test the whole program on Linux:** the native build is a cfg away:

  ```bash
  RUSTFLAGS="--cfg mac_loader_native" cargo test --workspace
  ```

  Use a separate `CARGO_TARGET_DIR` (CI uses `target/native`): changing `RUSTFLAGS`
  rebuilds everything, and a separate folder keeps both builds warm.
- **Run it without the replacement shaders:** off Windows there is no `dxc`, so point
  `MAC_LOADER_SHADER_REPLACE` at an empty folder.
- **A Windows call the loader newly makes** shows up on macOS as `undefined symbol: <Name>`.
  Add it to `forwarded!` (if `mac-loader-native` has it) or `stand_ins!` (with its failure
  value) in `crates/mac-loader-win32/src/lib.rs`; the shim's test of the stand-ins' return
  values reads the same table.
- **A callback the title or the runtime calls** is `extern "win64"`, never `extern "system"`
  (which is the C convention off Windows). Hand it to a Windows binding with
  `mac_loader_core::callback!`.
- **Hand-written assembly** uses `asm_label!`, `asm_def!`, `asm_seh!` and `asm_text!` from
  `mac-loader-core`, so one source builds for Mach-O, ELF and COFF.
- **Test the runtime alone (Linux x86-64):**

  ```bash
  cargo test -p mac-loader-native
  ```

- **Check the macOS build from Linux** (clang stands in for Apple's compiler):

  ```bash
  CC_x86_64_apple_darwin=clang cargo clippy --target x86_64-apple-darwin -p mac-loader-native --all-targets
  ```

- **Run a program:** `cargo run -p mac-loader-native --example run -- <program.exe> [args]`.
- **Do not run `cargo fmt` on this crate.** The workspace's `rustfmt.toml` says 100 columns, but
  mac-loader-native is formatted at 120. Running `cargo fmt` once rewrapped 31 files that had no real
  change. Format a new file on its own with
  `rustfmt --edition 2024 --config max_width=120,use_small_heuristics=Max,use_field_init_shorthand=true <file>`.
- **The test programs** (`tests/fixtures/*.c`, `*.rc`) are rebuilt with `tests/fixtures/build.sh`
  (clang, lld-link, llvm-dlltool and llvm-rc; no Windows SDK) and checked in as `.exe` and
  `.dll` files, so CI and you never need the toolchain. In `winapi.c` and `everything.c` every
  kernel32 function is declared on a line starting with `K `; the script reads those lines to
  make each program's `kernel32.lib`. To use a new function there, declare it the same way.
  After a rebuild, check `title.exe`, `hello.exe` and `winapi.exe` are byte-identical
  (`sha256sum` before and after): they have been every time so far.
- **Unit tests call functions the way a program does:** `kernel32/tests.rs` has a
  `k32!("Name": fn(args) -> ret)` macro that looks the name up in the table and calls it through
  an `extern "win64"` pointer, and a `with_teb` helper for tests that need a Windows thread block.
- **Adding a function:** write it as `unsafe extern "win64" fn Name(...)` in the right module and
  add it to that module's `exports!` list (ntdll aliases go in its `aliases` list).

## 🔍 Field notes: interesting things found along the way

Rebuilding Windows one function at a time means meeting every odd corner of two operating
systems. These are the ones worth remembering, grouped by where they came from.

### 🎨 Writing Direct3D 12 over Metal (M2)

- **The COM objects need no glue.** windows-core's `#[implement]` builds the vtables on macOS
  as on Windows, and the vtables use `extern "system"`, the C convention there. A call such as
  `device.CreateFence(…)` in the GPU layer therefore lands straight in a Rust method, with no
  thunk or conversion.
- **Getting the object back.** The queue is handed lists as `ID3D12CommandList`. The macro
  gives `AsImpl` (interface to Rust object) only for the interface named in `#[implement]`, so
  the code first casts to the most-derived one (`ID3D12GraphicsCommandList7`, `ID3D12Resource2`,
  `ID3D12Fence1`) and then takes the object. Every object in the process is ours, which is what
  makes that sound.
- **Two hundred methods, a dozen written.** The device's chain alone is fifteen traits. The
  generator writes a stub for each method and calls the object's own method where there is
  one, so a milestone touches only the methods it needs. It met one surprise: the bindings
  write an interface with no methods of its own on one line
  (`pub trait ID3D12Pageable_Impl: ID3D12DeviceChild_Impl {}`), and the script missed those
  until it learned to read them.
- **A layer shows only a few formats.** A `CAMetalLayer` takes BGRA8 (and its sRGB form),
  RGB10A2 and RGBA16F, not the RGBA8 the GPU layer asks for. So the back buffers are ordinary
  textures of the format asked for, and `Present` draws one into the drawable with a
  full-screen triangle. That also lets the GPU layer keep its back buffers as long as it likes,
  while a drawable must go back to the layer quickly.
- **No 24-bit depth on Apple GPUs.** `D24_UNORM_S8_UINT` becomes `Depth32Float_Stencil8`: more
  precise, never less.
- **`MTLCreateSystemDefaultDevice` needs CoreGraphics.** In a program that does not link it,
  the call can return no device at all. The backend links it explicitly.
- **Barriers come free, for now.** Metal tracks hazards itself for resources made the ordinary
  way, so `ResourceBarrier` and the enhanced `Barrier` do nothing in M2. M3's heaps keep
  hazard tracking on too, so that still holds; M5 turns it off for heaps, and there the
  barriers become Metal fences and memory barriers.
- **A queue's `Wait` lasts for all later work.** In Metal a command buffer waits on a shared
  event. D3D12's `Wait` holds back everything submitted after it, so the queue keeps the wait
  and encodes it at the start of its next command buffer. A wait that is already met is
  dropped.
- **A fence sets the loader's own events.** The GPU layer passes events from `CreateEventW`,
  which the shim forwards to `mac-loader-native`. The backend calls `SetEvent` through the same
  shim, so Metal's listener thread sets the very event the GPU layer waits on. With a null
  handle, `SetEventOnCompletion` blocks until the value is reached, as D3D12 documents; the
  example uses that form.

### 📦 Memory over Metal (M3)

- **A COM object names three Windows functions.** windows-core's `#[implement]` brings in a
  free-threaded marshaler, which calls `CoCreateFreeThreadedMarshaler`, `GetProcessHeap` and
  `HeapAlloc`. Off Windows nothing provides them, so a program with the backend and without the
  shim does not link. The backend now links the shim (`use mac_loader_win32 as _`), the shim
  has a stand-in for the marshaler (`E_NOTIMPL`), and the vendored marshaler takes "no
  marshaler" as `E_NOINTERFACE` instead of asserting. M2 as pushed had this problem latent: the
  Linux build never links the objects, and the Mac one had not been linked with them yet.
- **Metal does not check a placement offset.** `newBufferWithLength:options:offset:` on a heap
  takes any offset; one past the heap's end or off the alignment gives a broken resource, not
  an error. So `CreatePlacedResource` does D3D12's checks itself, with the size and alignment
  Metal reports for that resource (`heapBufferSizeAndAlign…`, `heapTextureSizeAndAlign…`).
- **A footprint is wider than a small BC level.** A 2×2 mip of a BC texture is one 4×4 block in
  D3D12's footprint, but Metal wants the copy's size to be the level's own size there. The
  copy clamps to the level.
- **Typed buffer views have an alignment.** A typed buffer view is a texture made over the
  buffer, and Metal wants its offset on `minimumTextureBufferAlignmentForPixelFormat` (often
  16 or 256 bytes). D3D12 allows any element. So a view off the alignment starts at the
  aligned address before its offset, and the shaders' entry carries how many elements to skip,
  which is how Metal Shader Converter's typed buffers expect it.
- **Metal allows few sampler states.** Every unique sampler is a GPU object, and Metal caps how
  many a device may hold. The backend keeps one per description, in a process-wide cache, as
  drivers do. Metal has no LOD bias in a sampler state, so the bias goes into the shaders'
  entry, where Metal Shader Converter's shaders apply it; min and max filtering
  (`setReductionMode`) exists only from macOS 26 and is asked for only where it answers.
- **A depth texture keeps its family.** D3D12 lets a depth buffer be made typeless
  (`R32_TYPELESS`) and viewed as `D32_FLOAT` to draw and `R32_FLOAT` to read. Metal needs the
  depth format at creation, so such a texture is made `Depth32Float` and both views see it.
- **Root signature blobs are D3D12's own.** The serializer writes the format Microsoft's does,
  so the GPU layer could hand over a blob from a compiled shader and it would read the same.
- **The title's root signatures take another road.** The GPU layer's own root signatures call
  `D3D12SerializeRootSignature`, which now reaches the backend. The title's (through the
  console's `d3d12x` module, `mac-loader-gpu/src/root.rs`) look the serializer up with
  `LoadLibraryExW("d3d12.dll")`, which finds nothing on a Mac. They also hand the title an
  `ID3DBlob` that the title calls with the Windows convention, while the backend's blob uses the
  C one. Both need a small bridge (next steps).
- **Do not run `cargo fmt` on the backend.** The repository's `rustfmt.toml` says 100 columns,
  and almost nothing follows it (the GPU layer alone would change in 3,211 places). The
  backend's code is written at about 120 columns with `use_small_heuristics = "Max"`; run
  `rustfmt --edition 2024 --config max_width=120,use_field_init_shorthand=true,use_small_heuristics=Max`
  on a single file if needed.

### 🖥️ Putting the loader itself on macOS (this round)

- **"system" is two conventions.** In Rust, `extern "system"` means stdcall/win64 on Windows
  and the C convention everywhere else. The loader wrote every callback that way: correct on
  Windows and silently wrong on a Mac, where `mac-loader-native` calls them the Windows way.
  The first symptom would have been arguments arriving in the wrong registers, not a crash at
  the call: the worst kind. Every such function is now `extern "win64"`, identical on Windows
  and correct elsewhere. The C runtime's callbacks (`signal`, `atexit`) are the exception: on
  Windows they are `__cdecl`, which on x64 is the same convention as win64, but the runtime
  calls them from Rust as `extern "C"`, so that is what they are now.
- **The bindings type callbacks as `"system"`.** `windows-sys` declares, say, a vectored
  handler as `unsafe extern "system" fn(...)`. A `win64` function does not fit that type off
  Windows, although it is exactly what the callee will call. `mac_loader_core::callback!`
  transmutes the pointer, which is sound because the runtime that calls it uses win64.
- **Mach-O's underscore.** A C symbol `foo` is `_foo` in a Mach-O object. The loader's
  assembly defined `foo:` and Rust's `extern` blocks asked for `_foo`. `asm_label!` emits
  `.globl _foo`, `_foo:` and `foo:` at one address on macOS, so both the Rust side and the
  assembly's own jumps find it.
- **Windows unwind directives.** `.def`/`.scl`/`.type`/`.endef` and `.seh_proc`/`.seh_pushreg`/
  `.seh_endprologue`/`.seh_endproc` are COFF-only, and the Mach-O and ELF assemblers reject
  them. `asm_def!` and `asm_seh!` emit them only on Windows. The fault-safe copies keep the
  order Windows' unwinder needs there: `.def`, then `.seh_proc`, then the label.
- **The `windows` crate is empty off Windows.** Its first line is `#![cfg(windows)]`. With it
  gone, 114 MB of bindings would compile for features nobody uses, so the vendored copy keeps
  only the folders the loader's features name (about 4 MB), with upstream's whole `[features]`
  list so a newly enabled feature fails loudly until its folder is copied back.
  `windows-future` does not build for macOS at all; it is gated off, since the loader uses
  none of it.
- **`#[link(name = "kernel32")]` breaks the macOS link.** The linker looks for
  `libkernel32.dylib`. Every such attribute is `cfg_attr(windows, …)` now; `raw-dylib` for
  ntdll the same.
- **Test binaries need the shim too.** Each crate's tests are a program of their own, and the
  first native test run could not link the library crates' test binaries. Making `mac-loader-core`
  depend on `mac-loader-win32` (and re-export it as `mac_loader_core::win32`, so the linker
  keeps it) fixed all of them at once.
- **macOS keeps two slots at Windows' addresses.** For Wine, macOS reserves the
  thread-specific slots at `gs:[0x30]` and `gs:[0x58]`, exactly where Windows code reads its
  TEB pointer and TLS array. The runtime stores the TEB there, and the shim's fast path tests
  `gs:[0x30]` to know a thread is ready. Linux has no such slots (`gs` is unset on threads
  without a TEB), so there the shim always takes the slow path.
- **Thread-locals cost a call on macOS.** A Rust `thread_local!` there goes through
  `tlv_get_addr` in the dynamic linker. The first shim version touched two on every call;
  the fast path touches none.
- **A rename changes byte lengths.** Three fixed-size things broke when `larp` became
  `mac-loader`: a 16-byte file magic, a 4-byte device tag and an 8-byte test buffer.
- **A missing translation, found by a test.** `menu.choice.3_levels_down` (from the Wine
  road's texture step) was never translated into German, French, Polish, Turkish or either
  Chinese. Nothing ran the catalog test in CI before; the native job's
  `cargo test --workspace` is the first to.
- **`mach_vm_read_overwrite` is macOS's `ReadProcessMemory`.** Used on your own task, the
  kernel copies the memory and returns `KERN_INVALID_ADDRESS` for a missing page instead of
  delivering `SIGSEGV`. `mach_vm_write` likewise refuses a read-only page without changing
  its protection, which is the exact contract the GPU layer's write-back relies on.
- **`USERNAME` is a Windows variable.** The log bundler redacted the user's name from
  `USERNAME`, which macOS and Linux do not set. It now falls back to `USER` and also redacts
  `/Users/<name>` and `/home/<name>`.
- **GDI fonts have no Mac stand-in.** The button-prompt redraw outlines glyphs with
  `GetGlyphOutlineW`. Its two tests need a real Windows font, so they are Windows-only until
  a Core Text version exists.

### 🍏 macOS is not Linux

- **`shm_open` refuses `O_CLOEXEC` on macOS** (it fails with `EINVAL`), though Linux accepts it.
  Found by the first Mac CI run; `section.rs` now sets close-on-exec with `fcntl` afterwards.
- **macOS will not map shared memory copy-on-write.** A copy-on-write view of a pagefile-backed
  section is now a private copy made when it is mapped. The one difference from Windows: pages
  the view has not written do not follow later writes to the section.
- **Signal stacks are a size trap.** Rust gives each thread an 8 KiB signal stack on most
  x86-64 Linux machines, and a debug build's fault handler overflows it, so threads that can
  fault get 128 KiB of their own. A test that deliberately used a small stack then failed on
  macOS for the opposite reason: macOS refuses any signal stack under 32 KiB (`MINSIGSTKSZ`).
- **The first 4 GiB of a macOS program is a wall** (`__PAGEZERO`), and Windows' shared clock
  page, `KUSER_SHARED_DATA`, sits at `0x7ffe0000`, inside it. Mac-Loader has to be linked with
  `-pagezero_size 0x1000` for the page to land there; without that, start-up goes on without it.
- **Apple left room for Windows at `gs`.** macOS keeps its own thread data at `gs`, but reserves
  two slots that sit exactly at `gs:[0x30]` and `gs:[0x58]`, where Windows code looks for its
  thread block and its TLS array. Wine uses the same trick; so does mac-loader-native.
- **Thread ids differ everywhere:** Windows' are multiples of 4, macOS's are 64-bit numbers,
  Linux's are small process ids. mac-loader-native makes Windows-style ones, and `winapi.exe` checks.
- **Rosetta's CPU features depend on the macOS version.** Rosetta runs AVX and AVX2 from macOS
  15 on, so `IsProcessorFeaturePresent` asks the CPU at run time (`is_x86_feature_detected!`)
  instead of returning a fixed list.
- **A thread can only set its own QoS class.** `pthread_set_qos_class_self_np` has no "other
  thread" form, so `SetThreadPriority` on another thread records the priority and that thread
  applies it at its next wait or sleep. Windows applies it at once; for a game that sets
  priorities on its own threads as they start, the result is the same.
- **macOS lets low-priority timers drift.** It gives the timers of low-QoS threads more slack, to
  batch wake-ups and save power. The timer service and the pool's wait threads run at
  user-interactive so the title's timers fire on time.
- **The `libc` crate lacks `qos_class_self`.** The Mac-only test declares it itself
  (`<pthread/qos.h>`), and compares classes as numbers because the crate's enum has no
  `PartialEq`.

### 🪟 Windows quirks the code had to copy

- **Time starts on 1 January 1601**, the first year of a 400-year Gregorian cycle (which keeps
  leap-year maths simple), and a Monday, which the weekday calculation relies on. A file time
  counts 100-nanosecond steps from there; 1970 is 116,444,736,000,000,000 steps later.
- **`QueryPerformanceFrequency` says 10 MHz**, as on current Windows: the counter ticks in
  100-nanosecond steps, taken from the system's monotonic clock.
- **The string copy-out rule is an off-by-one trap.** When a buffer is big enough, functions like
  `GetCurrentDirectoryW` return the length *without* the closing zero; when it is too small, they
  return the size needed *with* it. The two answers differ by one, on purpose. Helpers in
  `kernel32.rs` (`out_w`, `out_a`) do it once for everyone.
- **`TlsGetValue` clears the last error on success**, so a program can tell a stored 0 from a
  failure. Copied.
- **An overlapped read at the end of a file fails** with `ERROR_HANDLE_EOF` (38), where a plain
  read just returns 0 bytes. Copied.
- **"Are you a console?" is answered by failing.** The C runtime calls `GetConsoleMode` on its
  output; for a file or a pipe the call fails, and that is how it decides. mac-loader-native fails it
  for anything that is not a terminal.
- **Windows' language-aware sort puts `a` before `A`**, the reverse of character-code order,
  while its C locale folds only ASCII letters when ignoring case. Both copied.
- **`rand()` after `srand(1)` gives 41, then 18467** on Windows; mac-loader-native uses the same
  formula, so a seeded game sees the same "random" numbers.
- **`printf` has Windows manners:** `%p` prints 16 uppercase hex digits with no `0x`, and the NaN
  from 0/0 prints as `-nan(ind)`.
- **clang passes a hidden frame to `_setjmp`.** Building for Windows, the compiler calls
  `_setjmp(buffer, frame)`; that frame is how a Windows `longjmp` knows to unwind (running
  `__finally` blocks on the way) rather than just jump. mac-loader-native's `longjmp` does the same.
- **Half of ntdll is kernel32 under another name.** 58 of the 561 names are ntdll's `Rtl*`/`Nt*`
  (and similar) names for the same functions (`RtlEnterCriticalSection` is `EnterCriticalSection`).
- **Programs check that system DLLs start with `MZ`.** Hence the pretend modules with real-looking
  headers, made read-only after they are written.
- **A DLL with no relocation table can still move.** lld-link leaves `.reloc` out of a DLL whose
  code holds no absolute address. Windows moves such a DLL anyway unless its header sets
  `IMAGE_FILE_RELOCS_STRIPPED`; the image mapper refused at first (`extra.dll` wanted
  `plugin.dll`'s address) and now follows the same rule (`image::relocatable`).
- **`DllMain`'s "reserved" argument says how the DLL came in:** non-null for a DLL loaded through
  the program's imports, null for `LoadLibrary`. `plugin.dll` checks it.
- **`DisableThreadLibraryCalls` is called from inside `DllMain(DLL_PROCESS_ATTACH)`**, before the
  loader would register the DLL for thread notifications, so the loader keeps a per-DLL flag
  and checks it after `DllMain` returns.
- **`FILE_MAP_ALL_ACCESS` (`0xF001F`) includes `FILE_MAP_COPY` (bit 0).** The view's protection
  must test the write bit first (as Wine does), or every all-access view becomes a private copy.
- **A DLL loaded for its resources has its handle's low bits set** (`|1` for a data file, `|2`
  for `LOAD_LIBRARY_AS_IMAGE_RESOURCE`); every resource function masks them off.
- **A completion port's waiters are woken by its last `CloseHandle`** with
  `ERROR_ABANDONED_WAIT_0` (735), so the handle table counts port handles.
- **A plain wait on a completion port must not take a packet.** Only
  `GetQueuedCompletionStatus` takes one; a thread-local flag tells the wait which it is.
- **An abandoned mutex is reported once, to whoever takes it next.** The thread that takes it
  becomes its owner (recursion 1) and gets `WAIT_ABANDONED_0 + index`; the mark is then gone, so
  the next owner gets a plain `WAIT_OBJECT_0`. A mutex created owned (`CreateMutex(…, TRUE, …)`)
  counts as held from the start, and is abandoned the same way if its creator ends.

### 🧪 Testing lessons

- **The emulator was right; the test was wrong.** The first `winapi.exe` hung. It set an
  auto-reset event three times before any thread waited, and an event holds only one signal, so
  two wake-ups were lost. Real Windows would hang the same way. A semaphore, which counts, fixed
  the test.
- **Generated import libraries see only what you show them.** `build.sh` makes `kernel32.lib`
  by reading the `K ` lines in `winapi.c`, and at first it missed `ExitProcess` and `ExitThread`:
  their declarations started with `__declspec(noreturn)`. They now use a `NORETURN` macro after
  the `K`.
- **Byte-identical rebuilds.** After the build script grew a third program, `title.exe` and
  `hello.exe` came out exactly the same bytes as before, which shows the script change touched
  nothing else.
- **Stress before you trust.** The whole suite ran 30 times in a row without a failure, and
  `winapi.exe` 30 times in release and 15 in debug, because thread bugs hide in the one run in
  fifty. `everything.exe` printed the same 17 lines 20 runs in a row.
- **The last error lives in the TEB.** A new mapping test failed with "last error 0, expected
  1132" because it ran on a plain test thread: `SetLastError` writes the thread's TEB, and that
  thread had none. Any test that reads `GetLastError` must run inside `with_teb`.
- **Debug the loader with its own messages.** When `LoadLibrary("extra")` failed, turning its
  `tracing` lines into `eprintln!` for one run showed error 193 and the reason in a minute.
- **Reference counts and "already loaded".** A first version returned an already-loaded DLL
  without counting the new reference when another DLL imported it, so freeing `extra.dll`
  would have unloaded `plugin.dll` under the program. Caught while writing the fixture, before
  it ran; `own_module` now separates the never-freed modules from counted ones.
- **The Mac can be right while the test is wrong (again).** The first Mac run of this round
  failed one test: it set priorities 2, 0, -1, -2, then background mode on and off, and expected
  user-initiated at the end. macOS answered background, which is correct: ending background mode
  gives the thread back its own priority's class, and its priority was still lowest (-2). The
  five other readings matched exactly. The test now sets normal priority before background mode,
  so it checks both the override and the restore. The readings, as numbers: user-interactive
  0x21, user-initiated 0x19, utility 0x11, background 0x09.

### 🚦 GitHub and CI

- **GitHub's Apple silicon runners run out.** For the C runtime's commit (`b0497c9`) and the next
  one (`8922582`) the Mac job was never picked up ("The job was not acquired by Runner of type
  hosted even after multiple attempts" and "Due to capacity constraints, jobs targeting macOS
  arm64 runners may experience longer queue times"). The run shows red, but zero steps ran, so
  nothing failed. Re-run it from the Actions tab (or
  `gh api -X POST repos/A6thGraderFr/MacbookNeoGta6/actions/runs/<run id>/rerun-failed-jobs`).
  On the third push (`3e1e9bf`) a runner was free and the job passed: 87 of 87.
- **4 KiB pages on a 16 KiB Mac.** Apple silicon uses 16 KiB pages, and Windows code assumes
  4 KiB. The `vm` tests that protect a single 4 KiB page, and `winapi.exe`'s read-only page that
  faults into its `__except`, pass on the Mac, so the x86-64 process Rosetta runs works at 4 KiB
  granularity.

## ✅ Next steps, by value

**First, from GitHub (no Mac needed):**

1. **Watch the Native port runs.** `c9f9c7d` linked and ran on the Mac, and `a0ec62e` also ran
   a program's start-up there (`run --execute`). For a later commit,
   if the link fails, the error names the symbol: add it to the shim. If the run crashes in
   the shim, try the slow path on macOS (`teb_or_slow!` → `"jmp 3f"`) to
   tell a fast-path problem from anything else. If the job is cancelled with zero steps run,
   no Mac runner was free: re-run the failed jobs.
2. **Download `mac-loader-macos-native`** from that run and run it on the MacBook Neo:
   `mac-loader run hello.exe`, then `inspect` on the game's executable, then `census` on the
   game folder. `census` says which of the game's imports are covered.
3. ✅ **The title's low memory on macOS: done** (one page of page zero, the image kept at
   4 GiB; CI checks it). If the Mac job's "low memory" step fails, read which check failed:
   - the `otool` check means the linker ignored the flag;
   - a missing cushion line means the reservation below 4 GiB still failed. Check
     `mac-loader-native`'s `VirtualAlloc2` with an address ceiling on macOS first.
   
   The KUSER_SHARED_DATA page is mapped by `mac-loader-native`'s `process::load`, which
   `mac-loader run` does not use yet. Mapping it for the title is a next step of its own.

**The picture (Mac-Loader's part now: [the plan](#-the-metal-backend-the-plan)):**

4. **The Metal backend.** ✅ M1 (the window, seen on a Mac), ✅ M2 (the device and the
   screen) and ✅ M3 (memory) are written. Next:
   - **See M2 and M3 on the Mac.** The Native port workflow's Mac job runs the backend's 16
     GPU tests and `--example clear` (it runs on each push to `main` that touches code, or
     start it by hand on a work branch). If `clear` says "no frame was shown", the runner's
     desktop gave the layer no drawable: try it on a real Mac with
     `cargo run -p mac-loader-metal --target x86_64-apple-darwin --example clear` before
     changing code. If `a_clear_reaches_the_texture` reads the wrong colour, look at the
     render pass in `list.rs` first. If M3's tests fail on the runner's paravirtual GPU only
     (placement heaps, BC formats), check what the runner's `MTLDevice` reports before
     changing code.
   - **M4, shaders.** First check `ir.rs` against `metal_irconverter_runtime.h` from Apple's
     Metal Shader Converter (the entries' layout was written from its documentation). Then
     pipeline states: the translator's DXIL through the converter into `MTLLibrary`s, with the
     root signature each pipeline names (`RootSignature::signature`, already parsed) as the
     converter's root signature, then `MTLRenderPipelineState` and `MTLComputePipelineState`.
     Run the GPU layer against the backend and write what its `is not written yet` lines name,
     in that order.
   - **The title's root signatures** (`mac-loader-gpu/src/root.rs`): resolve
     `D3D12SerializeRootSignature` and friends to the backend instead of `d3d12.dll`, and give
     the title a blob it can call with the Windows convention.
   - **Then M5** (draws, dispatches, root arguments, barriers with untracked heaps, residency
     with `useResource`/`useHeap`, UAV clears, queries) **and M6**.
5. ✅ **A window: done (M1).** See [the game window](#-the-game-window-on-macos). Left for
   it: the title's own window calls (`census` the game, then give them `extern "win64"`
   entries in `mac-loader-hle` that call the shim's window module), and window placement for
   the Windows way of Alt+Enter (macOS' full screen does the job meanwhile).

**Everything around the picture (can be done here, without a Mac):**

6. **Input:** ✅ the keyboard is done. Next is macOS's Game Controller framework behind
   `XInputGetState` and the HID calls, or straight into `mac-loader-hle`'s `gameinput` module
   (which already has a SDL path). ✅ The window's focus now decides whether keys count. The
   window's mouse messages are in; mouse look still needs raw input (`WM_INPUT`) made from
   the mouse events' deltas, and the pointer hidden and held (`ClipCursor`, `ShowCursor`).
7. **Fonts:** Core Text glyph outlines for the button-prompt redraw, then turn its two tests
   back on for macOS.
8. **The rest of the game's imports**, in the order `census` lists them: C++ exceptions and
   `msvcp140`, truly asynchronous file reads (a thread pool behind `ReadFile` with
   `OVERLAPPED`), and whichever system DLLs (`advapi32`, `bcrypt`, …) the list names.
9. **Fewer stand-ins over time.** Several are one-liners over macOS: `timeBeginPeriod` (already a no-op in effect), `K32GetPerformanceInfo` (from
   `host_statistics64`), `GetSystemFirmwareTable` (from `IOPlatformExpertDevice`).

**Speed, once it runs:**

10. Measure the shim with a microbenchmark under Rosetta (calls per second through
   `GetCurrentThreadId`) and the loader's start-up time.
11. Check which QoS class each of the loader's own threads ends up in on the Neo. The title's
    threads follow their Windows priorities; the loader's Rust threads (streaming, shader
    translation) should be *utility* or *background* so they stay off the two fast cores.

## 🍷 The Wine road in plain words

> **Retired in December 2026.** Mac-Loader is Mac only now. The workflow that built the
> Windows program and packed the Mac kit (`.github/workflows/mac-kit.yml`) is deleted, so the
> steps below that download the kit no longer work. What follows is kept as the record of
> what that road found. Its memory and pacing work lives on in the shared code.

- **No CrossOver needed any more:** the free Wine with D3DMetal is Apple's Game Porting Toolkit
  packaged for Homebrew (`brew install --cask gcenx/wine/game-porting-toolkit`, the launcher
  offers it). It turned out to be **Wine 7.7** with D3DMetal 3.0 (its recipe is Apple's original
  one, CrossOver 22.1.1 sources; only D3DMetal changes between toolkit versions), and Mac-Loader
  needed Wine 9.0. Mac-Loader now loads and maps memory on Wine 7.7 and 8.0; see "Done (no CrossOver)"
  below. Free Wine 9+/11 builds (Gcenx's `wine-stable`) exist but ship no D3DMetal.
- **Where the code is:** all work is in `main`. PRs 1, 2, 4, 5 and 6 came from
  `claude/intelligent-goodall-9g1pou`, PR 3 from `claude/adoring-pasteur-wiqe0c`; since the
  native port, commits go straight to `main` from `claude/intelligent-goodall-9g1pou`.
- **Does it build:** the whole workspace type-checks for Windows (`cargo check`). clippy finds
  nothing on lines the Mac work wrote; its findings are in upstream code. **The real Windows
  build works:** the "Mac kit" workflow builds `mac-loader.exe` in release
  (`cargo build --release -p mac-loader` on `windows-latest`) and packs the kit, and it passes on every
  push to `main`, including the native-port commits.
- **Does it run on a Mac:** unknown. It should start on the free toolkit (Wine 7.7) as well as
  CrossOver 24+. The next blocker to look for is whether D3DMetal offers the D3D12 interfaces
  Mac-Loader needs (see "Unverified assumptions").
- **Biggest speed change (PR 5):** game memory is copied inside the process under Wine instead
  of through Windows calls (`MAC_LOADER_WINE_IN_PLACE`). On CrossOver 24 (Wine 9.0) every such read
  froze the whole game (thousands a frame); on newer CrossOver it still saves a system call per
  copy, and every write-back skips a wineserver request. Run
  `Start on Mac.command --check-copies` first on the Mac: it tests this under your Wine.
- **Latest RAM change (PR 6):** translated shaders' code is no longer held in RAM for the whole
  run. It is copied into one file of the run's, mapped, so macOS can drop those pages when memory
  is short instead of swapping (`MAC_LOADER_SHADER_CODE_FILE`). How many MB that is shows in the
  once-a-minute memory line.
- **What it does for speed, with no visual change:** steadier frame pacing, precise short waits
  under Wine, the game's busy-waits rest instead of holding a fast core, write tracking skips
  pages the game rewrites every frame, asset streaming runs below the game's threads and reuses
  its buffers, the shader store is mapped from disk instead of copied.
- **What still lowers the picture (your call):** the launcher writes `texture_detail = 2` (2
  levels down) and `scaling_mode = 1/2` (half render size) into `data/7952987A/settings.ini`,
  and Mac-Loader defaults texture detail to 2 on a Mac. The 30 fps cap stays. To get the full picture
  back: launcher `--textures 0`, and set `scaling_mode` back in F10 or delete that line from
  `settings.ini`. Memory may then run out on 8 GB.
- **To try it:** Actions tab, latest "Mac kit" run, download `mac-loader-mac-kit`, follow
  `docs/macos.md`. Send back `logs/play-*.log` from the first run.

---

# 📚 Reference: the detailed log

Everything below is the working record, section by section, kept for the details: file names,
the reasoning behind each change, what was checked and how. The newest section is the first.

## Done (the Metal backend, M3: memory, `8e6fb7b`)
- `crates/mac-loader-metal/Cargo.toml`: `mac-loader-win32` on every Unix x86-64 build (so the
  Linux tests link what the Mac does); `objc2-foundation` gains `NSRange`, `objc2-metal` gains
  `MTLHeap`, `MTLGPUAddress` and `MTLDepthStencil`.
- `src/lib.rs`: `use mac_loader_win32 as _` (the marshaler's symbols); `install()` also hands
  the front door `root::serialize` and `root::serialize_versioned`.
- `src/layout.rs` (any platform, 7 tests): `Footprint`, `subresources`, `footprints` and
  `write_footprints` (`GetCopyableFootprints`), `extent` of a mip, `storage` from heap
  properties (DEFAULT private; UPLOAD and GPU_UPLOAD shared and write-combined; READBACK
  shared; CUSTOM by its CPU page property), `buffer_allocation`.
- `src/root.rs` (any platform, 5 tests): `Signature` and its parameters, ranges and static
  samplers; `serialize` to a DXBC container with an `RTS0` part (1.0, 1.1, 1.2) and `parse`
  back; `Blob` (`ID3DBlob`); the front door's `serialize` and `serialize_versioned` with D3D12's
  error blobs.
- `src/ir.rs` (any platform, 1 test): `Entry = [u64; 3]` and `buffer`, `typed_buffer`,
  `texture`, `sampler`.
- `src/format.rs` (2 new tests): `Size` (texel or block bytes), `size`, `plane`, `depth`,
  `is_depth`.
- `src/d3d12/resource.rs`: rewritten. `Resource { desc (D3D12_RESOURCE_DESC1), heap
  properties and flags, storage, memory (Buffer or Texture), placed heap }`; `committed` and
  `placed` (deny flags, alignment and the heap's end checked with Metal's sizes);
  `texture_descriptor` (limits: 16384, 2048 3D, 2048 slices; sample counts; layout `UNKNOWN`);
  `Map`, `Unmap`, `GetGPUVirtualAddress`, `GetHeapProperties`, `GetDesc1`.
- `src/d3d12/heap.rs` (new): `ID3D12Heap1` over a placement `MTLHeap`, tracked; alignment 0,
  64 KiB or 4 MiB.
- `src/d3d12/signature.rs` (new): `ID3D12RootSignature` holding a parsed `root::Signature`.
- `src/d3d12/descriptors.rs`: rewritten. `View` (render target, depth stencil, texture,
  buffer, typed buffer, constants, sampler) with its `ir::Entry`; slots behind a mutex; a
  shader-visible heap's entry buffer (`DescriptorHeap::entries` for M5); every view kind;
  samplers cached by description; descriptor copies with overflow-safe bounds.
- `src/d3d12/copy.rs` (new): `Blit` (buffer, textures, to texture, to buffer, region),
  footprint and bounds checks, BC sizes clamped to the level, depth and stencil planes;
  `encode` with one blit encoder for a run of copies.
- `src/d3d12/list.rs`: `ClearDepthStencilView`, `CopyBufferRegion`, `CopyTextureRegion`,
  `CopyResource`; 3D render targets attach by depth plane.
- `src/d3d12/device.rs`: the views, `CreateSampler`/`2`, `CopyDescriptors`/`Simple`,
  `CreateCommittedResource` to `3`, `CreatePlacedResource` to `2`, `CreateHeap`/`1`,
  `CreateRootSignature`, `GetResourceAllocationInfo` to `3`, `GetCopyableFootprints`/`1`.
- `src/d3d12/swapchain.rs`: back buffers are committed resources.
- `src/d3d12/stubs.rs`: 155 written, 149 stubs (Factory 15/12, Adapter 10/6, SwapChain 20/18,
  Device 40/40, Queue 10/6, Fence 9/0, Allocator 6/0, CommandList 15/63, DescriptorHeap 8/0,
  Resource 11/3, Heap 6/1, RootSignature 5/0). `gen/stubs.py` lists `Heap` and
  `RootSignature`; only `Output` is still to come.
- `src/d3d12/tests.rs`: 16 Mac-only tests (8 new).
- `crates/mac-loader-win32`: `graphics.rs` writes `D3D12SerializeRootSignature` and
  `D3D12SerializeVersionedRootSignature` (to the backend, `E_NOTIMPL` without one); the
  stand-ins lose them and gain `CoCreateFreeThreadedMarshaler` (`E_NOTIMPL`). Counts: 74
  forwarded, 62 stand-ins, 40 written (176).
- `third_party/windows-core/src/imp/marshaler.rs`: off Windows, a null marshaler answers
  `E_NOINTERFACE` instead of asserting (noted in `third_party/README.md`).
- **Tests:** 460 of 460 across the workspace in the native build on Linux (15 new); the
  backend's 26 and the shim's 17 on Linux; clippy clean for the backend, the shim and
  `mac-loader` (all targets) on `x86_64-apple-darwin`; `cargo check` of `mac-loader` and the
  runtime with their tests. No Metal call has run yet: that is the Mac job's.

## Done (the Metal backend, M2: the device and the screen, `0b11880`)
- `crates/mac-loader-metal` (was docs and the generator only): `Cargo.toml` now uses
  `windows` and `windows-core` everywhere, and on macOS `mac-loader-win32`, `objc2` 0.6,
  `block2` 0.6, `objc2-foundation`, `objc2-core-foundation`, `objc2-metal` and
  `objc2-quartz-core` 0.3.
- `src/lib.rs`: `install()` gives the shim's front door (`graphics::install`) the backend
  (`Backend { name: "Metal", create_device, create_factory }`); false off the Mac.
- `src/caps.rs` (any platform, 6 tests): `Caps` (name, registry id, unified memory, working
  set, Apple family, BC, ray tracing), `check` for `CheckFeatureSupport` (`OPTIONS` to
  `OPTIONS21`, `ARCHITECTURE`/`1`, `FEATURE_LEVELS`, `FORMAT_SUPPORT`,
  `MULTISAMPLE_QUALITY_LEVELS`, `FORMAT_INFO`, `GPU_VIRTUAL_ADDRESS_SUPPORT`, `SHADER_MODEL`,
  `ROOT_SIGNATURE`, `SHADER_CACHE`, `COMMAND_QUEUE_PRIORITY`; anything else, a wrong size or a
  null is `E_INVALIDARG`), `multisample`, and `check_dxgi` (tearing allowed).
  `RelaxedFormatCasting`, `PSSpecifiedStencilRef`, `VPAndRTArrayIndex` and
  `TextureCopyBetweenDimensions` are false on purpose until a milestone writes them.
- `src/format.rs` (any platform, 5 tests + 1 on the Mac against `objc2-metal`'s numbers): the
  table of 92 formats (DXGI number, `MTLPixelFormat` number, what it can do), sorted for a
  binary search; `typeless`, `layer` (what the layer shows) and `support` (`SUPPORT1`/`2`:
  `R32G32B32` buffers and vertices only, `R16_UINT`/`R32_UINT` index buffers, BC only where the
  GPU has it).
- `src/d3d12.rs` and `src/d3d12/` (macOS only): `metal.rs` (the GPU, its caps, the shared
  event listener, labels; links CoreGraphics), `factory.rs`, `adapter.rs`, `device.rs`,
  `queue.rs`, `fence.rs`, `descriptors.rs`, `resource.rs`, `list.rs`, `swapchain.rs`, and the
  generated `stubs.rs`: 113 methods written, 179 stubs (Factory 15/12, Adapter 10/6,
  SwapChain 20/18, Device 16/64, Queue 10/6, Fence 9/0, Allocator 6/0, CommandList 11/67,
  DescriptorHeap 8/0, Resource 8/6). `create_device` refuses a level above 12_0 and a Mac with
  no GPU (`DXGI_ERROR_UNSUPPORTED`), and answers `S_FALSE` for a null out pointer, as D3D12
  does. `presents()` counts frames shown and dropped.
- `src/d3d12/tests.rs` (7 tests, Mac only, each passing with a note where Metal finds no GPU).
- `gen/stubs.py`: reads one-line empty traits; `Output` and `Heap` are left out until they are
  written (HDR outputs, M3's heaps).
- `examples/clear.rs` (new). `apps/mac-loader`: depends on `mac-loader-metal` off Windows and
  installs it after logging starts (an error is logged if that fails on a Mac).
- `.github/workflows/native.yml`: the Mac job runs `cargo test -p mac-loader-metal` and the
  `clear` example (both allowed to fail until seen).
- **Tests:** 445 of 445 across the workspace in the native build on Linux (11 new); clippy
  clean for the backend (all targets) on `x86_64-apple-darwin`; `cargo check` of `mac-loader`,
  the shim and the backend for `x86_64-apple-darwin`, all targets, with no new warnings. No
  Metal call has run yet: that is the Mac job's.

## Done (the Metal backend, M1: the game window over AppKit)
- The owner handed the GPU part to Mac-Loader: the Metal backend and the game window are
  written here now. The plan (D3D12 and DXGI over Metal as Rust COM objects under the GPU
  layer, in six milestones) is in [the plan](#-the-metal-backend-the-plan).
- `crates/mac-loader-win32/src/window.rs` (new): HWNDs, classes (lower-case name →
  procedure), per-thread message queues, and as `#[unsafe(no_mangle)] extern "C"`:
  `RegisterClassExW`, `CreateWindowExW` (12 arguments; `CW_USEDEFAULT` is 1280 by 720),
  `AdjustWindowRect` (the client size is the window's size on a Mac), `LoadCursorW`,
  `GetMessageW`, `PeekMessageW` (`PM_REMOVE`), `TranslateMessage`, `DispatchMessageW`,
  `SendMessageW`, `CallWindowProcW`, `PostMessageW` (no window: the calling thread),
  `DefWindowProcW` (`SC_CLOSE` → `WM_CLOSE` → Mac-Loader ends), `Get`/`SetWindowLongPtrW`
  (`GWLP_WNDPROC`, `GWL_STYLE`, `GWL_EXSTYLE`, `GWLP_USERDATA`), `Set`/`Get`/`RemovePropW`,
  `GetClientRect`, `IsWindowVisible`, `IsIconic`, `SetWindowTextW`. The hwnd and message
  filters of `GetMessageW`/`PeekMessageW` are not kept. Window procedures are
  `extern "win64"`, as Mac-Loader writes them. `run_main_loop`, `metal_layer`.
- `crates/mac-loader-win32/src/window/appkit.rs` (new, macOS only; `objc2` 0.6 with raw
  `msg_send!`): AppKit started on the first window (regular activation policy,
  `finishLaunching`); work handed to the main thread through a queue, woken by an
  application-defined event; `nextEventMatchingMask` with a 50 ms wait; key, flags-changed,
  mouse and scroll events into messages; each window polled for the keys (`isKeyWindow` and
  `NSApp isActive`), the Dock and its size; a delegate class (`MacLoaderWindowDelegate`,
  made with `ClassBuilder`) answers `windowShouldClose:` with no and posts `SC_CLOSE`. The
  window: titled, closable, miniaturizable, resizable, fitted into nine tenths of the screen,
  content view backed by a retained `CAMetalLayer` (contents scale, drawable size in pixels).
  Option+Return and Control+Command+F: `toggleFullScreen:`.
- `crates/mac-loader-win32/src/keyboard.rs`: `from_mac`, `generic`, `hold`, `release_all`;
  keys from the windows' events once a window is made; `GetForegroundWindow` and
  `GetWindowThreadProcessId` know real windows.
- `crates/mac-loader-win32/src/lib.rs`: 21 out of `stand_ins!` (67 left, renumbered),
  `pub mod window`. `Cargo.toml`: `objc2 = "0.6"` for macOS.
- `apps/mac-loader/src/run.rs`: on macOS the main thread runs `run_main_loop` until the
  title's main thread ends, then joins it.
- `crates/mac-loader-win32/examples/window.rs` (new); `.github/workflows/native.yml`: the Mac
  job builds and runs it (allowed to fail until it has been seen to work).
- **Tests:** 432 of 432 across the workspace in the native build on Linux (5 new); the
  shim's 17; clippy clean for the shim (all targets) on Linux and `x86_64-apple-darwin`;
  `cargo check` of the program for `x86_64-apple-darwin` with no new warnings.

## Done (the Mac keyboard; one page of page zero)
- `crates/mac-loader-win32/src/keyboard.rs` (new): `GetAsyncKeyState` over Quartz
  (`CGEventSourceKeyState`, `CGEventSourceButtonState`), about 110 keys as (virtual key, scan
  code, Mac key code), plain Shift/Ctrl/Alt as either side, Enter as either Enter.
  `MapVirtualKeyW`/`ExW` for all five map types with the US layout; `GetKeyboardLayout` as US
  English. `GetForegroundWindow` answers a pseudo-window of this process (`0x4D414357`) unless
  `MAC_LOADER_MAC_KEYBOARD=0`; `GetWindowThreadProcessId` answers this process and the calling
  thread for it. On the first read, `CGPreflightListenEventAccess`, then
  `CGRequestListenEventAccess` and a warning if it is not allowed. Linked against
  CoreGraphics on macOS; off the Mac no key is down.
- `crates/mac-loader-win32/src/lib.rs`: the six out of `stand_ins!` (88 left, renumbered),
  `pub mod keyboard`.
- `apps/mac-loader/build.rs`: on macOS, `-Wl,-pagezero_size,0x1000` and
  `-Wl,-image_base,0x100000000` for the binary.
- `.github/workflows/native.yml`: both jobs run `run --execute hello.exe` and require the
  `reserved low-4GiB cushion` line (Linux with `timeout`, the Mac with perl's `alarm`). The
  Mac job also requires a one-page `__PAGEZERO` from `otool -l`. That step comes after the
  binary is kept, so a failure still leaves the download.
- **On the Mac (CI, Native port run of `a0ec62e`):** both jobs passed. `__PAGEZERO vmsize
  0x1000`; `run --execute hello.exe` reached the hook search with the cushion at `0x6ef0000`
  (512 MiB); shim 12 of 12, runtime 92 + 5.
- **Tests:** 427 of 427 across the workspace in the native build on Linux (the keyboard's 8
  new); clippy clean for the shim on Linux and `x86_64-apple-darwin`; `cargo check` of the
  program for `x86_64-apple-darwin` clean.

## Done (native port, layer 6: Mac-Loader itself on macOS; the rename; Mac only)
- **`204b396`, the loader as a native macOS program** (230 files; 70,000 of the added lines are
  the vendored crates):
  - `third_party/{windows,windows-core,windows-strings,windows-future}` + `[patch.crates-io]`;
    `third_party/README.md` says what changed in each and how to update them.
  - ABI: every callback the title or the runtime calls → `extern "win64"`.
    `mac_loader_core::callback!` for windows-sys callback types (vectored handlers in `xmem`,
    `crash`, `safecopy`, `watch`, `wcdemand`; `xgameui`; the window procedure in `host.rs`). `sdl.rs`'s `type Export` stays `extern "system"` (SDL's own
    convention). Extern blocks of assembly symbols are `unsafe extern "win64"`
    (`subrender`, `after`, `replay`, `safecopy`). `kernel.rs` `signal`/`on_abort` and
    `threads.rs` `atexit`/`detach_all` are `extern "C"`.
  - `mac-loader-core/src/lib.rs`: `asm_label!`, `asm_def!`, `asm_seh!`, `asm_text!`,
    `callback!`. `mac-loader-core/src/os.rs`: `std::os::windows` over POSIX.
  - `#[link(name = …)]` → `cfg_attr(windows, link(…))` for shcore, user32, gdi32, kernel32
    and ntdll's raw-dylib.
  - `crates/larp-win32` (now `mac-loader-win32`): the thunks, stand-ins and the eight
    written here. `mac-loader-native` gained `handle_into_fd`/`fd_to_handle`.
  - `mac-loader-gpu/src/mapped.rs` over `mmap`/`msync` off Windows;
    `mac-loader-gpu/src/safecopy.rs` with the portable macros.
  - `apps/mac-loader/src/main.rs`: `mac_loader_win32::init()` and the thread notifier
    registered with `teb::register_dll_entry`.
  - CI: the Linux job builds the app with the native cfg and runs it; the Mac job builds it
    for `x86_64-apple-darwin`.
- **`c9f9c7d`, the rename, Mac only, a faster shim** (445 files):
  - The rename, by a context-aware script (see [The rename](#%EF%B8%8F-the-rename-larp--mac-loader)).
    Git records the directories as renames, so history follows them.
  - After the script, by hand: the log filter `info,mac_loader=debug`, the workflow's
    `bin=` variable, the badge, the CLI's about text ("Run an Xbox Series title natively on
    macOS (Apple silicon, through Rosetta)"), the direct-storage magic, the gameinput tag
    `b"MacL"`, the C runtime test's buffer.
  - `apps/mac-loader/build.rs`: no `dxc` off Windows is a warning.
  - `mac-loader-win32`: the fast path (table load, `gs:[0x30]` check), `init()` resolving every
    target up front, `enter()` = `ensure_teb()` + `target()`.
  - `mac-loader-core`: depends on `mac-loader-win32` on unix x86-64 and re-exports it, so
    every test binary links it.
  - `.cargo/config.toml`: the `mac` and `mac-test` aliases, the Rosetta CPU flags.
    `rust-toolchain.toml`: the macOS target.
  - Deleted `.github/workflows/mac-kit.yml`. `native.yml`: Mac-only header, `third_party/**`
    in its paths, `cargo test --workspace` on Linux, the smoke run, the artifact
    `mac-loader-macos-native`.
  - Locales: `menu.choice.3_levels_down` in de, fr, pl, tr, zh-CN, zh-TW.
  - `ziplogs.rs`: `user_name()` from `USERNAME` or `USER`; `/Users/<name>` and `/home/<name>`
    redacted.
  - `mac-loader-game`: the GDI font tests `#[cfg(windows)]`.
  - `mac-loader-loader`: the `move_data` re-export gated on the native cfgs (rustdoc does not
    see `RUSTFLAGS`, so a doctest failed without it).
- **Tests:** 419 of 419 across the workspace in the native build on Linux; `mac-loader-native`
  91 + 5; `mac-loader-win32` 4. `cargo check --target x86_64-apple-darwin` clean for the app,
  the shim and the runtime with their tests.
- **On the Mac (CI, Native port run of `c9f9c7d`):** both jobs passed. Mac job: linked as
  `Mach-O 64-bit executable x86_64`; `--help`, `inspect` and `run hello.exe` as on Linux;
  runtime 92 + 5, shim 4; artifact `mac-loader-macos-native` (6,639,341 bytes).
- **Not run yet:** `run --execute` on the Mac, a measurement of the fast path, the 4 GiB
  `__PAGEZERO` change.

## Done
- `crates/mac-loader-gpu/src/platform.rs`: Wine / macOS detection (`wine_get_host_version`),
  `mac_defaults()` (`MAC_LOADER_MAC_DEFAULTS`), Apple-GPU and AMD-driver decisions, unit tests.
- `host.rs`: Mac GPUs shown as AMD by D3DMetal skip AMD Windows workarounds; Mac log line;
  `unified_memory()`; enhanced-barrier bit not required on Mac (`MAC_LOADER_ENHANCED_BARRIERS`);
  Present skipped while minimized on Mac.
- `cardmem.rs`: texture drop up to 3; unified-memory budget at 3/5 of the system's on Mac.
- `mac-loader-hle/settings.rs`, `mac-loader-game/settings.rs`: "3 levels down"; Mac default 2.
- `pipeline/make.rs`: AMD leave-outs via `is_amd()`; `MAC_LOADER_KEEP_DRAWN` off on Mac.
- `mac/Start on Mac.command`, `.github/workflows/mac-kit.yml`, `docs/macos.md`, README.
- (Superseded below) The launcher once forced a 60 fps cap; the cap is 30 again, from
  `MAC_DEFAULTS`.

## Done (performance pass for the 8 GB MacBook Neo)
- `mac-loader-game/settings.rs` `MAC_DEFAULTS`: only `frame_rate = 30` (the owner wants the picture,
  effects and sound at the title's own settings; an earlier pass that lowered ~60 of them was
  taken back). Applied in `mac-loader-hle/settings.rs` `load` where the file says `default`.
- `mac-loader-gpu/watch.rs` hot pages (`MAC_LOADER_WATCH_HOT`, default 100 ms on Mac): a 64 KiB page found
  written within the window of its re-arming is not re-armed for 1 s (write watch: GetWriteWatch
  without reset + ResetWriteWatch on the other written runs; guards: the block is left open,
  never in `clean`). Unit tests in `hot_tests`. Measure: fault counts / `guards` time on the
  frame line with and without `MAC_LOADER_WATCH_HOT=0`.
- `mac-loader-hle/modules/dstorage.rs`: on Mac, workers default to cores − 2 (min 2) and run at
  below-normal priority (test `worker_tests`). `dstorage/store.rs`: on Mac the cap defaults to
  24 GB and the writer's queue to 64 MiB.
- BCPack decoder looked at: allocations per call are small next to the rANS work; not changed
  without test vectors (bit-exactness).
- `mac-loader-gpu/frame.rs`: even pacing defaults on under `mac_defaults()`.
- `mac-loader-gpu/pipeline/blobs.rs`: on macOS the blob folder is `blobs-mac-<fnv(wine version,
  darwin release)>`; `VKD3D_CONFIG` is not touched on macOS.
- Launcher: only the two lines forcing 60 fps removed (`MAC_LOADER_FRAME_RATE=60`, `frame_rate = 60`).
  An older `data/7952987A/settings.ini` with `frame_rate = 60` still wins: delete that line.

## Done (memory pass)
- `mac-loader-gpu/host.rs` `unified_probe` (Mac only, `MAC_LOADER_UMA_PROBE=0` skips): logs whether
  D3DMetal opens a heap over the process's own memory (`OpenExistingHeapFromAddress`, over a
  pagefile section `OpenExistingHeapFromFileMapping`, over a range `OpenExistingHeapFromAddress1`)
  and places a buffer in it, plus CacheCoherentUMA, tiled tier and GPU upload heaps. Nothing
  goes by it yet: it decides whether a copy-free path for title buffers on a Mac is possible.
- `mac-loader-gpu/hostmem.rs`: with the Mac defaults the per-pool memory line (and the card budget
  line) is written at info level once a minute, so a plain log says where the memory went.
- `docs/macos.md` "Why it needs so much memory".

## Done (efficiency pass: less memory, steadier frames, nothing lowered)
- `mac-loader-gpu/platform.rs` `nap`: under Wine with the Mac defaults a short wait is
  `NtDelayExecution(FALSE, ..)` (Wine: `select()` in the process, microseconds) instead of
  `std::thread::sleep` (a high-resolution waitable timer: wine server, whole ms). Used by frame
  pacing (`frame.rs` `wait`), the queue value watcher (`queue.rs`, 100 µs), the GameInput poll
  and rumble threads and the SDL input loop.
- `mac-loader-gpu/framewaits.rs` `title_sleep`: a `Sleep(0)` loop from one place (next call within
  20 µs of the last return) that has gone on for 2 ms naps 100 µs a pass (`MAC_LOADER_SPIN_EASE`,
  default `mac_defaults()`); the render thread's fence-memory spin held a fast core for the
  GPU's whole frame. Tests `spin_tests` (`spin_pass`). The `MAC_LOADER_CARD_TIMES` timing moved to
  `timed_sleep`, unchanged.
- `mac-loader-gpu/pipeline/created.rs` `stored_containers`: `created-shaders.bin` mapped read-only for
  the run (`map_read_only`); `ListedShaders::stored` makes listed shaders keep slices of it
  (`Shader::container` is a `Cow<'static, [u8]>`, `shader_stored`), and the first save scans the
  mapping instead of reading the file again. A file ending in a torn record is read into memory
  instead (a save must cut that record off, and a file with a mapping open cannot be made
  shorter). `Noted::fresh_shaders` holds `Arc<Shader>`, not a copy of each container, and
  `append` writes through a 1 MiB buffer instead of gathering every body first. Test
  `appended_records_read_back_and_a_torn_one_is_written_over`.
- `shadow.rs` `memory_line`: a `shaders kept for the run` line (containers, of them mapped bytes,
  translations; `pipeline::kept`).
- `mac-loader-hle/modules/dstorage.rs` `Scratch`: per-worker reused buffers (source read and plain-read
  bounce; zlib stage before BCPack), up to 4 MiB each (`SCRATCH_KEEP`), larger requests get
  their own. Test `scratch_tests`.

## Done (PR 5: copies of game memory inside the process under Wine)
- Found in Wine's source (`dlls/ntdll/unix/virtual.c`, `server/mach.c`): up to Wine 9.10,
  `NtReadVirtualMemory` of the own process is a `read_process_memory` wineserver request; on
  macOS the server answers it with `task_suspend` of the whole process, `mach_vm_read`,
  `task_resume`. Wine 9.20 and 10.0 read the own process locally (a `memmove` under
  `__TRY` after touching each destination page). `NtWriteVirtualMemory` is a server request
  (`mach_vm_write` on macOS) in every version. Mac-Loader read write-watched heaps and the 4 MiB
  windows through `ReadProcessMemory` (`host::read_to`), wrote what shaders wrote back with
  `ReadProcessMemory` used as a write under Wine (`host::write_mapped`), and made CPU title
  copies the same way (`host::copy_mapped`). CrossOver 24 is Wine 9.0, CrossOver 25 Wine 10.0;
  Whisky and Apple's first toolkit are Wine 7.7 (which cannot run Mac-Loader at all, see the
  compatibility check).
- `safecopy.rs` `wine`: those copies are made with a second `rep movsb` routine
  (`mac_loader_copy_wine`) whose faults (access violation, in-page error, guard page) go to its
  failure return, then the old kernel path runs unchanged. Only where each title side lies in
  one title reservation (`regions::in_title_reserved`, a new set of every `XMemVirtualAlloc`
  range: never a thread stack), and with each title side held against the runtime's remaps
  (`watch::title_memory_reading_now`; a remap under way sends the copy the old way).
  `MAC_LOADER_WINE_IN_PLACE` (default `mac_defaults()` under Wine; `1` any Wine; `0` off). Counted
  in `WINE_COPIES`, logged once a minute beside the memory line (`hostmem::second`).
- `watch.rs`: the write-guard handler leaves faults alone on a thread inside `our_write`
  (`HOLDS_GUARDS`; it held the guards' lock and would have locked it again), and the gap
  handler does not wait on a copy-in-place fault of a thread holding a `Reading`
  (`READS_HELD`; the remap would wait for that read, the read for the fault). The second also
  covers upstream's own in-place read (`safecopy::read`), a latent hang.
- `tools/wine-copy-check`: a standalone exe with the same routine and handler that checks a
  good copy, no-access, uncommitted and guard pages, a write into write-watched memory (and
  that `GetWriteWatch` reports it), a write into a read-only page, and times
  `ReadProcessMemory` / `NtWriteVirtualMemory` against the copy. Built by the Mac kit
  workflow into `bin/`; `Start on Mac.command --check-copies` runs it under the kit's Wine.

## Done (PR 6, RAM: translated shaders' code in a mapped file of the run's)
- Every shader the run translates is kept for the run (`pipeline.rs` `Shader::translated`,
  a `OnceLock` per shader), and with it its DXIL, though only a pipeline's making reads it.
  The title has thousands of programs (2,677 compute programs alone).
- `mac-loader-shader` `HostShader::dxil` is now `Cow<'static, [u8]>`. `pipeline.rs` `keep_code`
  moves each kept translation's code (and each quad mask variant's) into
  `mapped::Arena`: one file per run, `translated-code-<pid>.bin` in the pipeline cache folder,
  opened delete-on-close (a crash deletes it too; leftovers are removed at the next start),
  mapped in 16 MiB chunks (each a section and a writable view; the file grows with each), 16
  bytes aligned, at most 4 GiB. A chunk is flushed (`FlushViewOfFile`) when the next opens, so
  its pages are clean before macOS needs them. Replacements and translations from any source
  (cache hit, miss, no cache) all go there; with no pipeline cache folder, a refused chunk or a
  full file, the code stays in memory (said once).
- First version (not merged) mapped each shader cache entry file instead. The compatibility
  check below found that under Wine every mapped view holds its file open in the wineserver,
  so it was replaced before merge.
- Counted: `pipeline::kept()[5]`, in the memory line and the diagnostics memory line.
- `MAC_LOADER_SHADER_CODE_FILE=0` (or `off`) keeps the code in memory.
- The shader cache keys on the translator's sources while `translation-manifest.txt` is stale
  (it already was on `main`); `HostShader`'s field type changed, so a cache from an older build
  is translated once more. The owner has not run the game yet: no cost there.

## Done (no CrossOver: Mac-Loader on Wine 7.7 / 8.0, the free Game Porting Toolkit build)
- **What the free toolkit is.** Gcenx's Homebrew cask `game-porting-toolkit` 3.0-3 is built
  from `apple/homebrew-apple` commit 2bc4428, whose formula is still `version "1.1"` on
  `crossover-sources-22.1.1` (Wine 7.7); its patches add no placeholder code. The cask puts
  `wine64` in `/Applications/Game Porting Toolkit.app/Contents/Resources/wine/bin`. Gcenx's
  `wine-stable` (11.0) and `wine@devel` (11.2x) are upstream Wine without D3DMetal.
- **How it was checked.** mac-loader.exe was linked here for `x86_64-pc-windows-gnu` (stand-in
  objects for the C++ allocator) and its import table (359 functions, 25 DLLs) compared with
  upstream Wine 7.7's `.spec` export lists and its API-set schema
  (`scratchpad` script, not in the repo). Six problems: `MapViewOfFile3`, `UnmapViewOfFile2`,
  `DiscardVirtualMemory`, `SetProcessInformation` absent (the loader would refuse mac-loader.exe);
  `ProcessPrng` in `bcryptprimitives.dll`, which Wine has only from 9.0 (Rust's standard
  library imports it); `RoOriginateErrorW` a stub. After the changes below every import
  resolves but that stub, which Mac-Loader no longer calls under Wine.
- **Changes.**
  - `platform::placeholder_calls` looks `MapViewOfFile3` / `UnmapViewOfFile2` up and probes
    them once; `MAC_LOADER_PLACEHOLDERS=0` turns them off (to try the other path on Windows).
  - `xmem.rs` without placeholders: a physical-page reservation is a plain reservation
    (`Physical::pieces`); mapping a view releases the reservations under its range and
    reserves again what lies outside it (`carve`), then `MapViewOfFileEx` at the address;
    taking a view away (`unmap_view`) reserves its range again. `join` has nothing to do. The
    risk: in the instant a range is free, another thread's allocation can land there and that
    mapping fails (logged `physical pages: mapping failed (no placeholders)`).
  - `xmem.rs` `host_alloc`: Wine 7.7 ignores `VirtualAlloc2`'s address requirements (32-bit
    and 40-bit title memory); memory placed outside them is freed and the range searched
    with `VirtualQuery` (`search`), once-only warning.
  - `streamed.rs` (`DiscardVirtualMemory`, `MEM_RESET` otherwise) and `runtime.rs`
    (`SetProcessInformation`) look their function up.
  - `platform::error` replaces `windows::core::Error::new` in `host.rs`: that calls
    `RoOriginateErrorW`, a stub in Wine 9.0 and 10.0 as well (checked; implemented in 11.0),
    so on CrossOver 24/25 a refused device ended the run with "unimplemented function".
  - `mac/prng`: a no_std `bcryptprimitives.dll` (26 KB) exporting `ProcessPrng` over
    `SystemFunction036`; its imports all exist in Wine 7.7. The workflow builds it with
    MinGW in the pack job into `compat/`; the launcher copies it into `bin/` when the Wine
    has no `bcryptprimitives.dll` of its own and removes it otherwise.
  - `build.rs`: D3D12MemAlloc built with `_DISABLE_CONSTEXPR_MUTEX_CONSTRUCTOR`, so its
    `std::mutex` is made by `_Mtx_init_in_situ` (in Wine 7.7's `msvcp140`) rather than the
    VS 17.10+ inline form only new runtimes know. Its read-write lock is an SRW lock.
  - Launcher: the free toolkit is looked for first (`--crossover` puts CrossOver first),
    offers the Homebrew install when no Wine is found (`brew tap`, `brew trust` if that
    exists, `brew install --cask`), no longer refuses Wine before 9.0, checks the Wine has
    D3DMetal (`lib/external`) and copies `redist/lib` from a mounted toolkit dmg if not.
    Dry-run here with stub macOS tools: Wine 7.7 path (stand-in copied), Wine 9.0 path
    (stand-in removed, D3DMetal copied from a fake dmg).
  - `run.rs`: the placeholder line is a `host note`, not a `host problem`.

## Done (native port, layer 1: `crates/mac-loader-native`)
The Windows platform Mac-Loader's runtime and the title's code stand on, rebuilt over POSIX, for an
x86-64 macOS process (Rosetta runs it on Apple silicon). Linux x86-64 shares the code, so it is
built and tested here; it compiles and assembles for `x86_64-apple-darwin` (checked from
Linux). 42 tests, 0 failures in 200 stress runs (debug, 16 threads) and in release.
CI (`.github/workflows/native.yml`) also runs them on an Apple silicon Mac under Rosetta. Its
first runs found three platform differences, all fixed: `shm_open` refuses `O_CLOEXEC` on
macOS; macOS will not map shared memory copy-on-write (such views are now private copies);
Rust's 8 KiB per-thread signal stack is too small for a debug build's fault handler on Linux
(threads that can fault get 128 KiB: `exception::signal::ensure_alt_stack`). CI is green on
both since `7a467bd`.
- `vm`: `VirtualAlloc`/`Free`/`Protect`/`Query` over `mmap`, guard pages, write watching,
  placeholders, address requirements.
- `section`: file mappings over `memfd`/`shm_open`, views into placeholders (`xmem`'s shape).
- `image`: PE mapper (relocations, imports through a callback, protections, TLS template,
  function tables). The exe takes TLS index 0, so the title's `gs:[0x58]` loads need no
  patching (on Windows `mac-loader-loader` rewrites them).
- `teb`: TEB/PEB at `gs` (Linux `arch_prctl`; macOS the two TSD slots reserved for Windows
  code at `gs:[0x30]`/`gs:[0x58]`, as Wine does), per-thread TLS, TLS callbacks, TLS slots,
  title threads.
- `process` and `shared`: a title started as Windows starts a process (PEB, TLS index 0,
  fault handlers, `KUSER_SHARED_DATA` at `0x7ffe0000`, `DLL_PROCESS_ATTACH`, the entry point
  on a thread with the exe's stack reserve).
- `exception`: signals become Windows exceptions dispatched on the faulting thread's stack
  (outside the handler); vectored handlers, `RtlVirtualUnwind`, `__C_specific_handler`,
  `RtlUnwindEx`, `RaiseException`, `RtlCaptureContext`/`RtlRestoreContext` (resumes without
  touching the System V red zone, so Mac-Loader's own code can be resumed by its vectored handlers).
- Test exe: `crates/mac-loader-native/tests/fixtures/title.c`, built freestanding by `build.sh`
  there (clang + lld-link, no Windows SDK), checked in as `title.exe`.
- Not done then: the title's CRT imports (now layer 2, below), `mac-loader-hle`/`mac-loader-gpu` off the
  `windows` crate, Metal. See `docs/native-macos.md`.

## Done (native port, layer 2: the title's C runtime, `crates/mac-loader-native/src/crt`)
On Windows a title's `ucrtbase`/`api-ms-win-crt-*` and `vcruntime140` imports bind to the
host's DLLs; natively `crt` provides them: 832 functions, about 9,600 lines of Rust.
`crt::bind(dll, symbol)` answers for any of the runtime's DLL names by function name.
Chosen over mapping Wine's PE `ucrtbase`, which would have needed a large `ntdll` first.
- Windows behaviour where POSIX differs: 32-bit `long`, UTF-16 `wchar_t`, Windows `errno`
  values, a `printf`/`scanf` engine over Windows `va_list`s (`%I64d`, `%ls`, Windows' `%p` and
  `%a`, `-nan(ind)`, each entry point's truncation rules), Windows `stat`/`tm`/`_finddata`
  layouts, `FILE` text mode, Windows' `rand`, the control word over MXCSR.
- `setjmp`/`longjmp` in `exception/jump.rs`: a `longjmp` with a frame unwinds there with
  `STATUS_LONGJUMP`, running the `__finally` blocks between; also `RtlUnwind`, `_local_unwind`.
- Hooks for Mac-Loader: `set_path_mapper` (title paths to host paths; by default only `\` to `/`),
  `set_command_line`, `set_exit_handler`.
- Tests: 24 in `crt/tests.rs`, calling every area through the exported addresses with the
  Windows convention. `title.exe` now imports from `vcruntime140.dll` and four
  `api-ms-win-crt-*` DLLs (import libraries made by `build.sh`) and calls them from its own
  code: a variadic `snprintf` wrapper, `qsort` with its comparator, the heap and strings, and a
  `longjmp` through three `__finally` blocks. 66 tests on Linux, 0 failures in 40 runs and in
  release; clippy clean for Linux and both macOS targets; the crate still checks for Windows.
- Not in it: C++ exception handling (`_CxxThrowException`, `__CxxFrameHandler3/4`), RTTI
  casts, `msvcp140`, `_beginthreadex` (belongs with `CreateThread`), `fscanf`, `_get_osfhandle`,
  `_spawn*`/`_popen`. The locale is always C, multibyte is UTF-8, text mode does not add `\r`
  on writing, and invalid parameters warn and fail with `EINVAL` (Windows would end the
  process) unless the title set a handler.

## Done (native port, layer 3: a Windows program runs natively)
- `crates/mac-loader-native/tests/fixtures/hello.c` → `hello.exe` (built by `build.sh`, which now makes
  one import library per C runtime DLL, the functions both fixtures use; `title.exe` came out
  byte-identical). It imports only the C runtime and starts as an MSVC program does.
- `crates/mac-loader-native/examples/run.rs`: `cargo run -p mac-loader-native --example run -- <exe> [args]`
  loads a program, binds its imports with `crt::bind`, runs it and exits with its code; imports
  it cannot bind are listed and the program is not started (exit 3).
- `crates/mac-loader-native/tests/run_example.rs` (3 tests) runs the built example on `hello.exe` and
  checks every output line and the exit codes; CI runs `hello.exe` as a step on Linux and on the
  Mac, so its output is in the logs. On Linux: works, 69 tests pass, also in release.
- Next for real programs was a `kernel32`/`ntdll` layer (every MSVC program's start-up imports
  some: `GetModuleHandleW`, `QueryPerformanceCounter`, `IsProcessorFeaturePresent`, ...): done,
  see the next section.

## Done (native port, layer 4: kernel32, `crates/mac-loader-native/src/kernel32`)
The Windows API itself: 468 names (415 functions and 53 ntdll `Rtl*`/`Nt*` names for the same
ones), 7,087 lines with tests. `kernel32::bind` answers for `kernel32`, `kernelbase`, `ntdll`
and every `api-ms-win-core-*` set by name; `mac_loader_native::bind` tries the C runtime first, then
kernel32. Plain-words tour above ("kernel32 in plain words").
- **Shared state with the C runtime:** `crt/runtime.rs` now exposes `exit_process` (flush, then
  end), `command_line`, `program`, `env_get`/`env_set`/`env_all`; `crt.rs` re-exports them with
  the string helpers (`utf16_to_utf8`, `wide`, case tables) and `flush_all`/`host_path`.
- **`teb.rs`:** `thread_id()` gives Windows-style ids (from `0x100`, step 4) from a thread-local
  set by `new_thread_id()`; a thread started by `CreateThread` takes its id with
  `adopt_thread_id(id)` so the creator can return it before the thread runs.
- **`process.rs`:** the process heap comes from `kernel32::process_heap()` (so `GetProcessHeap`
  and the PEB agree), and the entry point runs through `kernel32::run_guarded`, so `ExitThread`
  and `ExitProcess` work from the main thread.
- **Locks (`sync.rs`, `park.rs`):** critical sections keep Windows' layout (`LockCount` -1 when
  free, `OwningThread`, recursion count, spin count up to 4000); SRW locks are one word (bit 0
  exclusive, readers in steps of 2); condition variables a generation counter (a wake wakes all
  and each sleeper re-checks); `InitOnce` states 0/1/2; SList with a lock per header. Waiting is
  `park::wait(addr, still_true, timeout)` on 128 address stripes with SeqCst fences, so a wake
  between the check and the sleep is never lost.
- **Objects (`object.rs`):** one `WAIT` mutex and one `CHANGED` condvar (notify_all); each object
  has `ready()` and `acquire()`, and `WaitForMultipleObjects` with `bWaitAll` takes all only when
  all are ready. Results: `WAIT_OBJECT_0 + i`, `WAIT_TIMEOUT` (0x102), `WAIT_FAILED`
  (a mutex whose owner exits is not reported as abandoned). Named objects are found by name within the process (`ERROR_ALREADY_EXISTS` on
  reuse).
- **Threads (`thread.rs`):** stacks of at least 1 MiB, rounded to 64 KiB; a new thread adopts its
  id, waits while created suspended, sets up its TEB, runs the program's TLS callbacks with
  `DLL_THREAD_ATTACH`, runs the start routine under `run_guarded` (which runs the fiber-local
  storage callbacks when it ends), then the TLS callbacks with `DLL_THREAD_DETACH`, and marks
  itself done. `call_guarded`/`leave_guarded` are naked
  System V functions that save and restore rbp, rbx, r12 to r15 and the stack pointer. FLS has
  4,080 slots with generation numbers (odd: allocated), so a slot freed and taken again does not
  run an old callback.
- **Memory (`memory.rs`):** `VirtualAlloc2` honours address requirements through
  `vm::allocate_in`; heaps put a 16-byte header with the size before each block from `malloc`;
  private heaps track their blocks so `HeapDestroy` frees them all; `LocalAlloc`/`GlobalAlloc`
  and ntdll's `RtlAllocateHeap` family are aliases.
- **Files (`file.rs`):** a handle holds an fd (closed on drop when the handle owns it), the path and delete-on-close.
  `CreateFile` dispositions 1 to 5, folders with `FILE_FLAG_BACKUP_SEMANTICS`, `O_CLOEXEC`
  always; overlapped `ReadFile`/`WriteFile` use the OVERLAPPED offset with `pread`/`pwrite` and
  complete at once (status, byte count, event); std-handle writes flush the C runtime's buffers
  first, so output from both stays in order. `FindFirstFile` matches Windows wildcards
  case-insensitively (`*.*` matches names without dots) and lists `.` and `..`. Share modes are
  accepted and not enforced.
- **System (`system.rs`):** calendar maths by Howard Hinnant's civil-date algorithms; local time
  from `tm_gmtoff`; `GetSystemInfo` says x64 with the host's processor count and 64 KiB
  allocation granularity; `GlobalMemoryStatusEx` reads the physical page count from
  `KUSER_SHARED_DATA` when it is mapped; the version is 10.0.19041; `ExitProcess` runs the
  program's TLS callbacks with `DLL_PROCESS_DETACH`, then ends through the C runtime.
  `SetUnhandledExceptionFilter` hands the program's filter to `exception`.
- **Text (`text.rs`):** `MultiByteToWideChar`/`WideCharToMultiByte` with
  `MB_ERR_INVALID_CHARS`/`WC_ERR_INVALID_CHARS` (`ERROR_NO_UNICODE_TRANSLATION`) for UTF-8,
  1252, Latin-1 and ASCII; `CompareString*` (ordinal exactly, linguistic approximately: letters
  without case first, then lower before upper); `LCMapString`; en-US for every locale query;
  `FormatMessage` with inserts, `FORMAT_MESSAGE_ALLOCATE_BUFFER`, and a table of common system
  messages (others: error 317, as Windows answers for a message it does not have).
- **Tests:** 17 in `kernel32/tests.rs`, and `tests/fixtures/winapi.c` → `winapi.exe` (10 KB, 64
  kernel32 imports) run by `tests/run_example.rs`, which checks all 13 output lines and that
  `--exit 5` ends the process with 5 through `ExitProcess`. CI runs `winapi.exe` as a step on
  Linux and on the Mac.
- **Verified (Linux):** 87 tests (83 unit, 4 integration) pass in debug and release; 30 runs of the
  whole suite in a row and 45 runs of `winapi.exe` (30 release, 15 debug) without a failure;
  clippy is clean for Linux and `x86_64-apple-darwin` (`aarch64-apple-darwin` only shows the older
  `set_image_protection` warning); the crate still checks for Windows.
- **Verified (Mac):** CI on an Apple silicon runner under Rosetta at `3e1e9bf`: 87 of 87 tests,
  single-threaded and in parallel, and both programs with the same output as on Linux.

## Done (native port, layer 5: the rest of the Windows API, DLLs, Mac tuning)

Commits `66b1ede` (the API), `7821fd7` (tuning and unit tests), `11a5a6b` (DLL fixture, image
relocation rule). Plain-words tour above ("New this round").

- **Waits** (`object.rs`): the global wait lock now holds a list of (object key, waiting thread);
  each `ThreadState` has its own `wake` condition variable and an APC queue. `changed(key, f)`
  makes a change under the lock and wakes only that key's waiters. `wait()` settles the thread's
  QoS, registers once, and on `WAIT_IO_COMPLETION` runs the APCs after dropping the lock.
  `QueueUserAPC`, `QueueUserAPC2`, `SleepEx`, the `…Ex` waits.
- **Timers** (`timer.rs`): one "Mac-Loader timers" host thread with a `BTreeMap<(Instant, id), Task>`;
  `schedule`/`cancel`; `due_instant` (negative = relative 100 ns units, positive = absolute
  FILETIME). Waitable timers re-arm by generation, so a `SetWaitableTimer` during a firing wins.
  Timer queues run callbacks on the pool and implement all three `DeleteTimerQueueTimer`
  completion modes.
- **Thread pool** (`pool.rs`): workers are Windows threads (TEB, `DLL_THREAD_ATTACH`), never exit
  once made, start at the processor count and grow by one per 10 ms of starvation (at most 512).
  Pool objects are `Arc` pointers registered in a live map (pointer → type), so a stale or wrong
  handle is refused instead of crashing. Cleanup groups, instance actions, private pools (their
  limits are accepted, not enforced), pool waits and timers, pool I/O, `TrySubmitThreadpoolCallback`,
  `QueueUserWorkItem`, `RegisterWaitForSingleObject`/`UnregisterWait(Ex)`, the `Tp*` ntdll names.
- **Completion ports** (`port.rs`) and file completion (`file.rs`): `Completion::{Port, Pool}` per
  file; a successful overlapped operation posts unless the event's low bit is set or
  `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS` is on; an operation that fails at once posts nothing.
  `ReadFileEx`/`WriteFileEx` fill the `OVERLAPPED` (not its event) and queue the routine; a read
  at the end reports `ERROR_HANDLE_EOF` to the routine.
- **Mappings** (`mapping.rs`): all the `CreateFileMapping*`, `OpenFileMapping*`, `MapViewOfFile*`
  (including `3` and `Numa2` with placeholders), `UnmapViewOfFile*`, `FlushViewOfFile`;
  `SEC_IMAGE` refused with `ERROR_NOT_SUPPORTED`; offsets must be 64 KiB multiples
  (`ERROR_MAPPED_ALIGNMENT`); an empty file without a size is `ERROR_FILE_INVALID`.
- **Resources** (`resource.rs`): data directory 2 of the mapped image, names upper-cased, ids,
  `#123`; language order as Wine's `find_entry` with en-US as the user and system language.
- **DLLs** (`module.rs`, `teb.rs`, `process.rs`, `system.rs`, `lib.rs`): `load_locked` maps a DLL
  and its imports with a per-image cache of dependencies; `attach_pending` runs TLS callbacks and
  `DllMain` in load order; `free_locked` detaches, unregisters TLS, unmaps and releases
  dependencies; `bind_dll` lets `mac_loader_native::bind` load a program's DLL at import time;
  `register_dll_tls` gives import-time DLLs TLS indices after the program's own (index 0);
  `attach_dlls` runs their `DllMain` on the main thread before the program's TLS callbacks
  (a FALSE ends the start with `STATUS_DLL_INIT_FAILED`); `detach_dlls` runs at `ExitProcess`.
  `teb::register_dll_entry` keeps the entry points told of threads (attach before the TLS
  callbacks, detach after them, last loaded first). The `run` example adds the program's folder
  to the search path.
- **C runtime:** `_beginthreadex`, `_beginthread` (its handle closes itself at thread end),
  `_endthreadex`, `_endthread`, over `kernel32::create_thread`.
- **Tuning:** `thread::host_priority`/`settle_priority`/`service_thread_priority`, SRW spinning
  (`sync::spin_until`, 1,024 rounds, not on one processor), `[profile.release.package.mac-loader-native]
  codegen-units = 1`.
- **Tests:** +8 on Linux (2 resource, priorities map, completion ports, file mappings, pool work
  and timer queues, APCs, `everything.exe`), +1 on a Mac (QoS read back). 95 on Linux, debug and
  release; clippy clean for Linux and `x86_64-apple-darwin`; Windows check clean.

## Done (native port, layer 5 follow-ups: the first Mac run, abandoned mutexes)

- **Docs** (`eded9f6`): README "Running without Wine" status section, this file's new-round
  section and field notes, `docs/native-macos.md` for the new kernel32 parts.
- **First Mac run of the round** (run `48384707515`, `11a5a6b`): cancelled twice with zero steps
  (no Apple silicon runner: "The job was not acquired by Runner of type hosted even after
  multiple attempts"), then ran on the third try: 90 of 91 library tests passed. The failure was
  `a_thread_runs_at_the_qos_its_priority_asks_for`'s expectation (left `[33, 25, 17, 9, 9, 9]`,
  expected `[…, 9, 9, 25]`); fixed in `c50fb30` (sequence now 2, 0, -1, -2, 0, background on,
  background off). The job stops at the first failing step, so the integration tests and the
  three programs did not run on the Mac that time.
- **Abandoned mutexes** (`ecdc0a8`): `Mutant.abandoned`; `ThreadState.mutexes` (weak references
  to the mutexes a thread owns: added when a wait takes a free mutex or `CreateMutex` makes one
  owned, removed by the last `ReleaseMutex`); `object::abandon_mutexes` runs from
  `ThreadState::finish` (after `DLL_THREAD_DETACH`, so a DLL can still release them) and frees,
  marks and wakes each still-owned one under `changed`. `acquire` returns whether it took an
  abandoned mutex, and `wait` returns `WAIT_ABANDONED_0` (0x80) plus the index. Lock order: the
  wait lock before a thread's mutex list. Pool waits map `WAIT_ABANDONED_0` to `WAIT_OBJECT_0`.
  Threads that are not started by `CreateThread` (the main thread, pool workers) do not abandon
  anything: the main thread ending is the process ending, and workers never end.
- **Tests:** +1 (`a_mutex_whose_owner_ends_is_abandoned`: take and leave, wait-all index 0x81,
  created owned). 96 on Linux (97 on a Mac), debug and release, 20 full library runs in a row;
  clippy clean for Linux and `x86_64-apple-darwin`; Windows check clean.

## Native macOS: what built before layer 6 (superseded: everything builds now)
Checked with `cargo check --target x86_64-apple-darwin` (clang standing in for Apple's C
compiler) and `aarch64-apple-darwin`:
- Builds: `mac-loader-core`, `mac-loader-formats`, `mac-loader-pe`, `mac-loader-tracy`, `mac-loader-pipeline`, `mac-loader-shader`
  (the 47k-line shader translator) and now `mac-loader-game` (it used `tracing` without depending
  on it off Windows; fixed). On aarch64 `blake3`'s C code needs Apple's SDK headers.
- Fails: `mac-loader-loader` (5 errors: the TLS callback section is a PE section name, SEH-based
  console-instruction emulation, Windows path encoding), and `mac-loader-hle`, `mac-loader-gpu`, `mac-loader`
  (the `windows` crate itself does not build off Windows).
- What a real port needs: a Metal back end for `mac-loader-gpu` (117k lines of D3D12; Apple's Metal
  Shader Converter can turn mac-loader-shader's DXIL into Metal IR, so the translator could stay),
  the title's x86-64 code run under Rosetta in an x86-64 macOS process with Windows' x64
  calling convention on every HLE export (`extern "system"` is the System V ABI there), the
  TEB at `gs` (macOS keeps its own thread data there), signal handlers in place of SEH, and
  every host-Windows import the title makes. Months of work, not a switch.

## macOS compatibility check (PR 6, from Wine's source; wine-mirror tags 7.7, 8.0, 9.0, 10.0)
- **Mapped files and the wineserver.** `server/mapping.c` `map_view` makes every view hold the
  mapping's fd (`view->fd = grab_object(mapping->fd)`); views of one file share one fd
  (`get_fd_object_for_mapping` matches the inode, access and sharing), another file is a
  `dup` of its descriptor. The wineserver serves every process of the bottle, with the open
  file limit Wine's loader raises to `kern.maxfilesperproc` (at least `OPEN_MAX`, 10,240;
  `dlls/ntdll/unix/loader.c` `set_max_limit`). It also finds views by walking a per-process
  list (`find_mapped_view`) on each unmap and committed-range request, which the title's
  physical page maps make. One mapped file per translation would have used thousands of fds
  and list entries: fixed by the single run file. Other mappings checked: the stored containers
  (one file), the title's physical pages (one temp file per section, a few sections), the
  startup probes (released): fine.
- **Writable file views on macOS.** `map_file_into_view` maps a writable view of a file with
  `mmap(MAP_SHARED)`, so the run file's pages are the file's; `NtFlushVirtualMemory` of the own
  process is a local `msync(MS_ASYNC)`. A section larger than its file grows it (`grow_file`,
  sparse: `pwrite` of one byte and `ftruncate`) when the handle can write. Chunks start on 64
  KiB offsets, so every mapping lines up with macOS's 16 KiB pages under Rosetta.
- **Wine 9.0 or newer was required (no longer: see "Done (no CrossOver)").** The title's memory (`mac-loader-hle` xmem) is reserved with
  `VirtualAlloc2` (`MEM_RESERVE_PLACEHOLDER`, address requirements) and its physical pages
  mapped with `MapViewOfFile3` (`MEM_REPLACE_PLACEHOLDER`), split and joined with
  `MEM_PRESERVE_PLACEHOLDER` / `MEM_COALESCE_PLACEHOLDERS`. Wine 9.0 and 10.0 have all of it.
  Wine 8.0 (CrossOver 23) has no placeholder support in `ntdll` and ignores extended
  parameters in `NtMapViewOfSectionEx`. Wine 7.7 (Whisky, Apple's first toolkit) ignores every
  extended parameter of `NtAllocateVirtualMemoryEx` and does not export `MapViewOfFile3` or
  `UnmapViewOfFile2` at all. Added then: the launcher stopped on a Wine before 9.0 and Mac-Loader
  printed `host problem`; both are gone now that Mac-Loader maps memory without placeholders there
  (the launcher still reads the version; Mac-Loader still probes and prints a `host note`).
- **CPU under Rosetta.** No compile-time CPU flags (`.cargo/config.toml`, workflow); the one
  AVX2 routine in Mac-Loader (`shadow.rs` `changed_runs_avx2`) is behind `is_x86_feature_detected!`.
  The title itself is built for Zen 2: Mac-Loader now prints `host problem` at start when the CPU
  reports no AVX, AVX2, FMA, F16C, BMI1 or BMI2 (Rosetta before macOS 15, or no
  `ROSETTA_ADVERTISE_AVX=1`).
- **Launcher.** `bash -n` passes; shellcheck finds only SC2155 (style, old lines). The new
  version check uses only bash 3.2 and BSD tools (`PlistBuddy`, `sed -n`, `head -n`); its
  parse was tried on `wine-7.7`, `wine-9.0 (CrossOver)` and an unreadable answer.

## Bug scan (8 December, after PR 4)
- Read this fork's own Mac code: precise naps (`platform::nap`), resting busy-waits
  (`framewaits`), hot pages (`watch::Hot`), reused streaming buffers (`dstorage::Scratch`:
  every reader fills what it reads, short file reads fail), the mapped shader store
  (`created::stored_containers`: never unmapped while held, never cut below the mapped length
  by `append`). No bug found.
- Workspace clippy, grouped by lint: style and complexity only; `unused_assignments` at
  `fsr.rs:255` is a false positive (read through the descriptor chain's raw pointer).
- Found and fixed: the gap handler's hang for a faulting in-place read holding a `Reading`
  (above). shellcheck on the launcher: only SC2155 (style).

## Where the memory goes (from the code; Mac figures still to be read)
- The title plans for Series S's 7,776 MiB (`console.rs`); its physical pages are pagefile
  sections, which Wine on macOS backs with an unlinked temp file (sparse; dirty pages page out
  to that file uncompressed, macOS's compressor does not take them).
- Second copies of what the GPU reads (`shadow.rs`): title buffers, big ones with a staging side
  and a "before" twin (3x), 4 MiB windows outside buffers (3.3 GB in one PC run, about half ever
  asked for), CPU snapshots of declared write ranges (pool keeps up to 512 MB), textures loaded
  whole (title memory and host texture; streamed mips go straight to the host texture).
- Shader containers and translations are kept for the run (`pipeline.rs` `KEPT`; at info in
  the once-a-minute memory line). Containers stored by earlier runs are now pages of the
  mapped `created-shaders.bin`; translations' code is now pages of the run's code file (PR 6),
  the small rest of each translation the process's own memory.
- Not changed: the window grid (a 256 KiB grid tripled copying per frame), the snapshot pool
  size and card copies (both trade RAM for CPU time; the memory line shows which is larger).

## Looked at, not changed (needs a Mac to measure)
- Card-side copies of big title buffers (`shadow.rs` `card_for`) double their memory on unified
  memory with no bus to save; but the card path finds shader writes the host path misses
  (missing walls), so not turned off.
- `MAC_LOADER_GUARD_HOT`, `MAC_LOADER_WINE_NO_SPARSE`, `MAC_LOADER_LOOP_EXIT`, `MAC_LOADER_JOIN_EDGES` are documented in
  `docs/environment-variables.md` but do not exist in this fork's code.
- Deflating kept shader containers and translations in memory: dropped. zlib-rs on LLVM bitcode
  (the DXIL format) measured 1.36x at level 1 and 1.5x at level 6; macOS compresses cold
  anonymous pages itself; and every pipeline's blob name hashes its DXIL, so each start would
  inflate every translation. Mapping the stored containers (above) frees more for less.
- Texture detiling (`mac-loader-formats` `Layout::walk`): already copies precomputed runs per row, as
  fixed-size chunks where the runs allow; a GPU kernel for it would be a project of its own.

## Verified
- `cargo check --target x86_64-pc-windows-msvc --workspace --all-targets` passes (no new warnings;
  the app's build script needs `dxc`, given a stub here), also `-p mac-loader-gpu --features
  diagnostics --tests`; `cargo clippy` adds nothing in the changed code.
- `platform.rs` tests pass (run on Linux by including the file in a scratch crate); so do the
  efficiency pass's `spin_tests`, the append test and `scratch_tests` (same way).
- Launcher: `bash -n` and shellcheck (style warnings only). The Mac kit workflow (release
  build of `mac-loader.exe`, the copy check tool, SDL3, the zipped kit with the launcher) passed on
  `main` at `7c9148d`, `04bf56c` and `7be4f5f`, and on PR 6's commits; a kit is about 12 MB.
- Re-checked on `main` at `7c9148d` (8 December): `cargo check --target x86_64-pc-windows-msvc
  --workspace --all-targets` passes with only the old warnings; `cargo clippy` findings in the
  files changed since PR 3 are all on lines from upstream commits.

- PR 5: `cargo check` of the workspace and of `mac-loader-gpu --features diagnostics --tests`
  pass with only the old warnings; clippy adds nothing on the changed lines. The check tool
  builds for `x86_64-pc-windows-gnu` and checks for `-msvc`. It could not be run here: Wine
  9.0 installs in this container but aborts in its own loader (`free(): invalid pointer`)
  before any Windows code runs. Nothing of PR 5 has run under Wine yet.

- PR 6: `cargo check` of the workspace (all targets) and of `mac-loader-gpu --features diagnostics
  --tests` pass with only the old warnings; clippy adds nothing on the changed lines. A scratch
  test on Linux runs `Arena::keep`'s own code with the mapping calls replaced by memory: copies
  16-byte aligned, a chunk filled exactly, the next one opened and the old one flushed, a thing
  bigger than a chunk in a chunk of its own (64 KiB multiple), nothing kept past the cap.
  `mac-loader-shader` unit tests pass on Linux. Nothing of PR 6 has run under Wine or on a Mac,
  including the placeholder probe and the CPU line.

- No CrossOver work: `cargo check` of the workspace (all targets) and of `mac-loader-gpu` /
  `mac-loader-hle` with `diagnostics --tests` pass with only the old warnings; clippy is clean on
  the changed lines. A linked mac-loader.exe's imports all resolve against upstream Wine 7.7's
  export lists (above). The `bcryptprimitives.dll` stand-in builds and exports `ProcessPrng`.
  Launcher dry runs pass. Nothing of it has run under Wine or on a Mac.

## Unverified assumptions
- No CrossOver work: that the toolkit's CrossOver 22.1.1 Wine exports what upstream 7.7 does
  (it is a patched fork; the check used upstream's lists); that D3DMetal 3.0's `d3d12.dll`
  works with Mac-Loader the way CrossOver's does; that `FILE_MAP_WRITE` views and plain
  reservations behave in Wine 7.7 as in Windows; that the toolkit dmg's D3DMetal is in
  `redist/lib` (GPTK 2's layout); that `brew trust` is what newer Homebrew asks for third-party
  taps (Sikarugir's instructions use it).
- PR 6: that CrossOver's Wine keeps upstream's mapping code (above); that
  `FILE_FLAG_DELETE_ON_CLOSE` with a mapped file deletes it at exit there as upstream does;
  which Wine Apple's Game Porting Toolkit 2/3 builds on (the launcher reads `wine --version`
  rather than guessing). That Rosetta on macOS 15+ reports FMA, F16C and BMI1/2 with
  `ROSETTA_ADVERTISE_AVX=1` (community reports; the new line will show it).
- PR 5: that CrossOver's and Apple's Wine builds keep upstream's `NtReadVirtualMemory` and
  `server/mach.c` (they are patched forks); that Rosetta reports the exact `rep movsb`
  address on a fault (upstream's in-place reads already rely on it on a Mac).
- Whether D3DMetal exposes `ID3D12Device10` / `ID3D12GraphicsCommandList7` (needed even
  with `assume`), mesh shaders and SM 6.6 on the A18 Pro. GPTK 4 reports FL 12_2 on M5.
- `CX_GRAPHICS_BACKEND=d3dmetal` as CrossOver's backend switch (the launcher sets it; the
  user may need to pick D3DMetal in the bottle settings).
- `ROSETTA_ADVERTISE_AVX=1` exposing AVX2 to the title (community-documented, macOS 15.4+).

## Checked for free frame time (no visual cost), nothing to change
- Shader clean-up passes (`MAC_LOADER_SHADER_OPT`) already default to all passes.
- The CPU fast paths in `perf_flags.rs` already default on.
- Debug checks (`MAC_LOADER_HEAP_CHECK`, `MAC_LOADER_KEPT_CHECK`, `MAC_LOADER_GPU_TIMING`, object names)
  already default off.
- Thread placement (`MAC_LOADER_CORES`) binds only when the host reports different core classes.
  macOS ignores hard affinity, so it should have no effect there; check the log line.
