<div align="center">

# 🍎 MacbookNeoGta6

**larp on an Apple silicon Mac, aimed at the 8 GB MacBook Neo (A18 Pro)**

[![Native port](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/native.yml/badge.svg)](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/native.yml)
[![Mac kit](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/mac-kit.yml/badge.svg)](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/mac-kit.yml)
![macOS 15.4+](https://img.shields.io/badge/macOS-15.4%2B-black?logo=apple)
![Apple silicon](https://img.shields.io/badge/Apple%20silicon-Rosetta%202-555?logo=apple)
![Rust](https://img.shields.io/badge/Rust-larp--native-orange?logo=rust)
![Windows functions rebuilt](https://img.shields.io/badge/Windows%20functions%20rebuilt-1%2C300-2ea44f)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)

Mac port by **[A6thGraderFr](https://github.com/A6thGraderFr)**

[Quick start](#-quick-start-mac) · [What changes](#-what-this-fork-changes) ·
[No Wine](#-running-without-wine-in-progress) · [Things we found](#-interesting-things-we-found-along-the-way) ·
[Handoff](HANDOFF.md) · [Credits](#-credits-and-license)

</div>

---

larp is a compatibility layer that runs Xbox Series titles on Windows from files you supply.
This fork does two things with it:

1. 🍷 makes it start under **Wine + Apple's D3DMetal** on macOS, with settings cut down for a
   small Mac, and
2. 🦀 builds a **native macOS runtime with no Wine at all**, by rebuilding the parts of Windows
   that programs use, one function at a time, in Rust.

| | State |
|---|---|
| 🍷 **On Wine** (free Game Porting Toolkit or CrossOver) | Built and packaged as the Mac kit; **not yet run on a Mac** |
| 🦀 **Without Wine** (`crates/larp-native`) | Windows memory, executables, threads, exceptions, the C runtime and now **kernel32** (1,300 Windows functions in all) done and tested; **Windows programs that use the Windows API run natively**; the game does not yet |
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
   That build is Wine 7.7 with D3DMetal 3.0; larp now runs on Wine that old (experimental,
   see below). CrossOver 24+ still works (`--crossover`).
2. In this repository: **Actions → Mac kit → latest run → Artifacts → larp-mac-kit**.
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
| Goes on without the D3D12 enhanced-barrier bit if the interfaces exist | larp refused such GPUs outright; D3DMetal may leave the bit off |
| Texture detail gets a **3 levels down** step; Macs default to 2 | 8 GB is shared by macOS, the GPU and the game |
| GPU budget = 3/5 of what the system offers on unified memory | The "VRAM" is the same RAM the game uses |
| Kept pipelines off on Mac (`LARP_KEEP_DRAWN`) | Saves host RAM; costs a hitch at a pipeline's first draw |
| Present skipped while the window is minimized | D3DMetal can hang for good when the window is hidden |
| 30 fps cap by default on Mac (picture and effects untouched) | The console's own rate; steadier on a fanless Mac |
| **Hot pages**: memory rewritten every frame is not re-armed for write tracking | Each re-arm costs a fault per 4 KiB page under Wine + Rosetta |
| Even frame pacing on by default on Mac | No 45/21 ms judder when a frame just misses |
| Short waits sleep inside the process under Wine (frame pacing, GPU value watch, controller polls) | A plain sleep under Wine is a wine server timer: a millisecond or more, with server round trips |
| The game's long `Sleep(0)` busy-waits rest 0.1 ms a pass after 2 ms (`LARP_SPIN_EASE`) | The render thread held one of the two fast cores for every wait on the GPU |
| Asset streaming workers below the title's priority, cores − 2 | Streaming does not steal the frame threads' CPU |
| Streaming workers reuse their read and inflate buffers | No allocate, zero and free (map and unmap under Wine) per request while the world streams |
| Decoded-texture store: 24 GB cap, 64 MB write queue on Mac | 256 GB / 256 MB defaults do not fit a MacBook Neo |
| Pipeline cache folder keyed by Wine + macOS, not vkd3d-proton's blob header | D3DMetal's blobs have no such header; compiled shaders are reused between runs |
| Stored shader containers mapped from disk for the run, not copied into RAM | macOS can drop and re-read those pages; the start held that file twice and a copy of every container |
| **Translated shaders' code kept in a mapped file**, not in RAM (`LARP_SHADER_CODE_FILE`) | The code of every shader translated in a run was held in RAM for the whole run; now it is pages of one file of the run's, which macOS drops under pressure instead of swapping. Works on every OS |
| **Runs on Wine 7.7 / 8.0** (the free Game Porting Toolkit build, Whisky, CrossOver 22/23), no CrossOver needed | Those Wines lack memory placeholders and five functions larp.exe imported, so it would not even load. Now: the functions are looked up at run time; the game's physical memory is mapped with plain reservations when there are no placeholders (`LARP_PLACEHOLDERS`); Wine's 32-bit address limits are enforced by larp when Wine ignores them; a 26 KB `bcryptprimitives.dll` stand-in in the kit (`compat/`) gives Rust's runtime the `ProcessPrng` those Wines lack. Checked against upstream Wine 7.7's export lists with a linked larp.exe: every import resolves (with the stand-in), but `RoOriginateErrorW`, a stub larp no longer calls under Wine. Not yet run on a Mac |
| Device errors no longer call `RoOriginateErrorW` under Wine | A stub in Wine before 11 (CrossOver 24/25 too): a refused device ended the run with "unimplemented function" instead of the reason |
| Startup check: CPU features under Rosetta (larp) | Without AVX2 the game stops at once; now it says so up front |
| Startup check: can the GPU read game memory where it lies (`LARP_UMA_PROBE`) | On a Mac the GPU's copies of game memory are the same RAM twice; the answer says whether they can go |
| Memory breakdown in the log once a minute on Mac | Says where the 8 GB went: copies, textures, budget |
| **Game memory copied inside the process** under Wine, not through Windows calls (`LARP_WINE_IN_PLACE`) | Wine 9.0 to 9.10 (CrossOver 24 is 9.0) freezes the whole game for each of thousands of copies a frame on macOS; every Wine sends each write through the wineserver |
| `mac/Start on Mac.command` + **Mac kit** workflow | One-click start; a Windows build without a Windows PC |

</details>

### ⚙️ Mac switches

<details>
<summary><b>Environment variables with Mac defaults</b> (click to open)</summary>

| Variable | Default on Mac | Meaning |
|---|---|---|
| `LARP_MAC_DEFAULTS` | on | `0` behaves like a PC; `1` forces Mac defaults anywhere |
| `LARP_ENHANCED_BARRIERS` | `assume` | `require` refuses a GPU that reports no enhanced barriers |
| `LARP_TEXTURE_DETAIL` | `2` | `0` full … `3` lowest (launcher: `--textures N`) |
| `LARP_KEEP_DRAWN` | off | `1` keeps drawn pipelines in RAM again |
| `LARP_EVEN_PACING` | on | `0` lets a frame start early to catch up after a late one |
| `LARP_SPIN_EASE` | on | `0` lets the game's `Sleep(0)` busy-waits spin as on a PC |
| `LARP_WATCH_HOT` | `100` (ms) | `0` re-arms write tracking on every page at every asking, as on a PC |
| `LARP_UMA_PROBE` | on | `0` skips the startup check of whether the GPU can read game memory in place |
| `LARP_WINE_IN_PLACE` | on | `0` copies game memory through Windows calls again (`1` turns it on under any Wine) |
| `LARP_SHADER_CODE_FILE` | on | `0` keeps translated shaders' code in RAM again |
| `LARP_PLACEHOLDERS` | on where the host has them | `0` maps the game's memory without memory placeholders, as on Wine before 9.0 (to try that path anywhere) |

</details>

Every other `LARP_*` switch is in [docs/environment-variables.md](docs/environment-variables.md)
(written for the Windows builds; some rows describe upstream features).

### 🧠 Why it needs so much memory

The game is a Series S title and plans for 7.6 GB of its own, nearly all of the Mac's 8 GB.
larp also keeps a second copy of what the GPU reads: textures in the GPU's format, the game's
buffers, and 4 MB chunks of other game memory (3.3 GB of those in one measured PC run). On a PC
those copies live in the graphics card; on a Mac they share the same RAM. Wine keeps the game's
main memory in a temporary file on macOS, so when RAM runs out macOS writes it to disk instead of
compressing it. The fix that keeps every texture and effect is letting the GPU read game memory
directly; the `host device: unified memory` log line says whether D3DMetal allows it. Details:
[docs/macos.md](docs/macos.md#why-it-needs-so-much-memory).

---

## 🦀 Running without Wine (in progress)

Wine works by pretending to be Windows for a whole Windows program. The long-term plan here is
smaller and more direct: make larp a real macOS program, and give the game's code only the
Windows functions it actually calls, rebuilt in Rust on top of macOS. Rosetta still runs the
x86-64 code (larp's and the game's) on Apple silicon. That runtime is
**`crates/larp-native`**. **The game does not run this way yet**, but ordinary Windows programs
already do.

### 🧱 The idea in one picture

```text
   the game's own x86-64 code (the .exe you supply)
            │  calls Windows functions: CreateThread, printf, VirtualAlloc, ReadFile ...
            ▼
   larp-native: those functions, rebuilt in Rust            ◀── what is being built
     ├─ kernel32    threads, locks, waits, files, heaps, time, modules   468 functions
     ├─ C runtime   printf, malloc, qsort, strings, math, setjmp         832 functions
     └─ the floor   Windows memory, loading .exe files, TEB at gs, exceptions from signals
            │  becomes
            ▼
   macOS: mmap, pthreads, signals, file descriptors   (Rosetta runs all of it on Apple silicon)
```

Every function is written with Windows' calling convention (`extern "win64"`), so the game's
code calls it exactly as it would call the real one on Windows.

### 📈 How far it has come

| Step | What it made possible | Tests |
|---|---|---|
| 1. The floor | Windows memory rules over `mmap`, loading `.exe` files, threads with Windows' thread block at `gs`, Windows exceptions (`__try`/`__except`) from macOS signals | 42 |
| 2. The C runtime | The game's `printf`, `malloc`, `qsort`, strings, files, time and maths: 832 functions | +24 |
| 3. A whole program | `hello.exe` runs from start to exit, with no Wine and no Windows | +3 |
| 4. **kernel32 (new)** | Programs that call Windows itself: threads, critical sections, SRW locks, events, semaphores, waits, thread-local storage, virtual memory, heaps, files and folders, the clock, code pages, modules: 468 functions | +18 |
| **Total** | **1,300 Windows functions, about 22,000 lines of Rust** | **87** |

### 🗂️ Every part

| Part | State |
|---|---|
| Windows memory: `VirtualAlloc`/`Protect`/`Query`, placeholders, write watching, guard pages | ✅ Done, tested |
| Shared-memory sections and views (the shape of the console's memory API) | ✅ Done, tested |
| Loading Windows executables: relocations, imports, TLS, exception tables | ✅ Done, tested |
| Threads: TEB/PEB at `gs`, per-thread TLS, TLS callbacks | ✅ Done, tested |
| Windows exceptions from macOS signals: vectored handlers, `__try`/`__except`/`__finally`, unwinding | ✅ Done, tested |
| Starting a title like Windows starts a process, `KUSER_SHARED_DATA` | ✅ Done, tested |
| The game's C runtime (`ucrtbase`, `api-ms-win-crt-*`, the C parts of `vcruntime140`): 832 functions | ✅ Done, tested (C++ exceptions and `msvcp140` not yet) |
| **kernel32 / kernelbase / ntdll** (the Windows API itself): 468 functions | ✅ Done, tested (no completion ports, waitable timers, thread pools or resources yet) |
| Running whole Windows programs natively (`run` example: `hello.exe`, `winapi.exe`) | ✅ Works on Linux and on an Apple silicon Mac under Rosetta (CI) |
| larp's own code (`larp-hle`, `larp-gpu`) off the Windows API | ❌ Not started (the next big step) |
| A Metal renderer in place of D3D12 | ❌ Not started (the largest part) |

### ▶️ Try it: Windows programs, running with no Wine

Two small Windows x64 console programs live in `crates/larp-native/tests/fixtures`. They were
built with the Windows toolchain (clang for `x86_64-pc-windows-msvc` and lld-link), are checked
in as `.exe` files, and larp-native loads and runs them like Windows would.

**`hello.exe` uses the C runtime only:**

```bash
cargo run -p larp-native --example run -- crates/larp-native/tests/fixtures/hello.exe hi
```

```text
Hello from a Windows x64 program, running natively: no Wine, no Windows.
argv (2): [hello.exe] [hi]
qsort with the program's own comparator: 1 3 7 19 42 64 88
malloc + strcpy_s + strcat_s: "the heap and the secure string functions" (40 characters)
printf: -9000000000 | 0xdeadbeef | 1.4142135624 | 6.022141e+23 | wide text |  99.5%
rand after srand(1): 41 18467 (the numbers Windows gives)
time: 2026-12-09 17:11:04 UTC
getenv("HOME"): /root
SEH: __except caught the null-pointer write (exception code 0xc0000005)
atexit: goodbye from the Windows side
```

**`winapi.exe` (new) talks to Windows itself:** it imports 64 functions from
`kernel32.dll`, starts threads, locks, waits, allocates and protects memory, writes and finds
files, and looks itself up as a module:

```bash
cargo run -p larp-native --example run -- crates/larp-native/tests/fixtures/winapi.exe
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

Every line is a check: 40000 means no increment was lost between four threads, 5050 means no
item was lost between a producer and a consumer, `0xc0000005` is a real fault turned into a
Windows exception and caught by the program's own `__except`. On a Mac, add
`--target x86_64-apple-darwin` after `run` (Rosetta runs it). A program that imports something
larp-native lacks (`user32.dll`, say) is refused up front with the list of what is missing.

### 🧪 Tests

The **Native port** workflow (`.github/workflows/native.yml`) runs all 87 tests on Linux (debug and
release) and on an Apple silicon Mac as an x86-64 program under Rosetta, then runs
`hello.exe` and `winapi.exe` on both. **All 87 pass on both**, and on the Mac both programs
print exactly what they print on Linux. The first Mac runs of the bottom layers found three
things macOS does differently, all fixed (see
[below](#-interesting-things-we-found-along-the-way)); the C runtime and kernel32 then passed on
their very first Mac run (`3e1e9bf`), single-threaded and in parallel. On Linux the whole suite
also ran 30 times back to back without a failure. To run them on your own Mac (Rosetta
installed: `softwareupdate --install-rosetta --agree-to-license`):

```bash
rustup target add x86_64-apple-darwin
```

```bash
cargo test -p larp-native --target x86_64-apple-darwin
```

How it works, what is left and the known caveats: **[docs/native-macos.md](docs/native-macos.md)**.

---

## 🔍 Interesting things we found along the way

Rebuilding Windows one function at a time means meeting all its odd corners. A few favourites:

- 🧵 **Windows thread ids are multiples of 4.** They come from the same table as handles, which
  counts in fours. macOS thread ids are 64-bit numbers and Linux's are small process ids, so
  larp-native hands out Windows-style ids itself, from `0x100` up. `winapi.exe` checks it.
- 🚪 **`ExitThread` does not clean up, on purpose.** Windows ends a thread on the spot: no
  destructors, no `__finally` blocks. larp-native copies that by jumping straight back to where
  the thread started, past every frame of the program's code, instead of unwinding.
- 📅 **Windows counts time from 1 January 1601.** That year starts a 400-year cycle of the
  Gregorian calendar, which keeps the leap-year maths simple (and it was a Monday). A Windows
  file time counts 100-nanosecond steps from there; the Unix start, 1970, is
  116,444,736,000,000,000 steps later.
- 🔡 **Windows sorts `a` before `A`.** Its language-aware string comparison puts lowercase
  first, the opposite of character-code order, where `A` is 65 and `a` is 97.
- 🎲 **Same seed, same "random" numbers.** Windows' `rand()` after `srand(1)` gives 41, then
  18467. larp-native uses the same formula, so a game that seeds its randomness gets exactly
  what it would get on Windows.
- 🪤 **A bug in the test, not in the emulator.** The first `winapi.exe` hung. It signalled an
  auto-reset event three times before anyone was waiting, and an event remembers only one
  signal. It would have hung on real Windows too. It now uses a semaphore, which counts.
- 🕳️ **macOS keeps the first 4 GiB of every program empty** (`__PAGEZERO`), and Windows' shared
  clock page sits at `0x7ffe0000`, right inside it. larp must be linked with a smaller page zero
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
  memory starting with `MZ`, the two letters every Windows executable starts with. larp-native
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
cargo build --release -p larp
```

Or let GitHub build it: the **Mac kit** workflow (`.github/workflows/mac-kit.yml`) does this on
every push. The native runtime builds anywhere with Rust on x86-64 Linux or macOS:
`cargo test -p larp-native`.

> ⚠️ **Never run commands or scripts posted in issue comments**, especially lines with
> `iex`, `irm`, `curl | sh` or `powershell`. Real fixes come as commits in this repository.

---

## 🙏 Credits and license

- **Mac port: [A6thGraderFr](https://github.com/A6thGraderFr)**, who made this fork: the Mac
  support under Wine, the free-Wine (no CrossOver) path, the Mac kit, and the no-Wine native
  runtime in `crates/larp-native` (its memory, loader, threads, exceptions, C runtime and
  kernel32).
- **[larp-amd](https://github.com/iceboerg00/larp-amd)**, **[larp](https://github.com/larpcity/larp)**
  and the **[gamingwithhomie/larp](https://github.com/gamingwithhomie/larp)** fork, with their contributors.
- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and contributors, the base of larp.
- **[Darner](https://github.com/tyr0nsur/Darner)** (DualSense, button prompts, mouse camera) and
  **MrEikka/jaxe** (RX 6000 fixes).

Licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE).
