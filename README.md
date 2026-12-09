<div align="center">

# 🍎 MacbookNeoGta6

**larp on an Apple silicon Mac, aimed at the 8 GB MacBook Neo (A18 Pro)**

[![Native port](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/native.yml/badge.svg)](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/native.yml)
[![Mac kit](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/mac-kit.yml/badge.svg)](https://github.com/A6thGraderFr/MacbookNeoGta6/actions/workflows/mac-kit.yml)
![macOS 15.4+](https://img.shields.io/badge/macOS-15.4%2B-black?logo=apple)
![Apple silicon](https://img.shields.io/badge/Apple%20silicon-Rosetta%202-555?logo=apple)
![Rust](https://img.shields.io/badge/Rust-larp--native-orange?logo=rust)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)

Mac port by **[A6thGraderFr](https://github.com/A6thGraderFr)**

[Quick start](#-quick-start-mac) · [What changes](#-what-this-fork-changes) ·
[No Wine](#-running-without-wine-in-progress) · [Handoff](HANDOFF.md) · [Credits](#-credits-and-license)

</div>

---

larp is a compatibility layer that runs Xbox Series titles on Windows from files you supply.
This fork makes it start under **Wine + Apple's D3DMetal** on macOS, with settings cut down
for a small Mac, and is building a **native macOS runtime with no Wine at all**.

| | State |
|---|---|
| 🍷 **On Wine** (free Game Porting Toolkit or CrossOver) | Built and packaged as the Mac kit; **not yet run on a Mac** |
| 🦀 **Without Wine** (`crates/larp-native`) | Windows memory, executables, threads, exceptions and the game's C runtime done and tested; **small Windows programs run natively**, the game does not yet |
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

## 🛠️ What this fork changes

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

The long-term plan is to drop Wine and run larp as a real macOS program (Rosetta still runs
its x86-64 code, and the game's). The bottom layer, the parts of Windows that larp and the
game's code stand on, is rebuilt over macOS in **`crates/larp-native`**. **The game does not
run this way yet.**

| Part | State |
|---|---|
| Windows memory: `VirtualAlloc`/`Protect`/`Query`, placeholders, write watching, guard pages | ✅ Done, tested |
| Shared-memory sections and views (the shape of the console's memory API) | ✅ Done, tested |
| Loading Windows executables: relocations, imports, TLS, exception tables | ✅ Done, tested |
| Threads: TEB/PEB at `gs`, per-thread TLS, TLS callbacks | ✅ Done, tested |
| Windows exceptions from macOS signals: vectored handlers, `__try`/`__except`/`__finally`, unwinding | ✅ Done, tested |
| Starting a title like Windows starts a process, `KUSER_SHARED_DATA` | ✅ Done, tested |
| Running a whole Windows console program natively (`run` example, `hello.exe`) | ✅ Works on Linux; first Mac run in CI |
| The game's C runtime (`ucrtbase`, `api-ms-win-crt-*`, the C parts of `vcruntime140`): 832 functions | ✅ Done, tested (C++ exceptions and `msvcp140` not yet) |
| larp's own code (`larp-hle`, `larp-gpu`) off the Windows API | ❌ Not started |
| A Metal renderer in place of D3D12 | ❌ Not started (the largest part) |

### ▶️ Try it: a Windows program, running with no Wine

`hello.exe` (`crates/larp-native/tests/fixtures/hello.c`) is a small Windows x64 console
program built with the Windows toolchain. larp-native loads it, binds its imports to its own C
runtime and runs it like Windows would, so its `printf`, `qsort`, `malloc`, `atexit` and its
own `__try`/`__except` all work, with no Wine and no Windows:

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

On a Mac, add `--target x86_64-apple-darwin` after `run` (Rosetta runs it). A program that
imports anything else (`kernel32.dll`, say) is refused with the list of what is missing.

### 🧪 Tests

The **Native port** workflow (`.github/workflows/native.yml`) runs its 69 tests on Linux and on
an Apple silicon Mac as an x86-64 program under Rosetta, then runs `hello.exe`. The 42 from
before the C runtime pass on both; its first Mac runs found three things macOS does differently
(shared memory flags, copy-on-write views of shared memory, signal-stack sizes), all fixed. The
newer ones pass on Linux; for the C runtime's commit GitHub had no Apple silicon runner free in
four attempts (a capacity shortage on GitHub's side, not a failed test), so their Mac result is
still to come. To run the tests on your own Mac (Rosetta installed:
`softwareupdate --install-rosetta --agree-to-license`):

```bash
rustup target add x86_64-apple-darwin
```

```bash
cargo test -p larp-native --target x86_64-apple-darwin
```

How it works, what is left and the known caveats: **[docs/native-macos.md](docs/native-macos.md)**.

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
every push.

> ⚠️ **Never run commands or scripts posted in issue comments**, especially lines with
> `iex`, `irm`, `curl | sh` or `powershell`. Real fixes come as commits in this repository.

---

## 🙏 Credits and license

- **Mac port: [A6thGraderFr](https://github.com/A6thGraderFr)**, who made this fork: the Mac
  support under Wine, the free-Wine (no CrossOver) path, the Mac kit, and the no-Wine native
  runtime in `crates/larp-native`.
- **[larp-amd](https://github.com/iceboerg00/larp-amd)**, **[larp](https://github.com/larpcity/larp)**
  and the **[gamingwithhomie/larp](https://github.com/gamingwithhomie/larp)** fork, with their contributors.
- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and contributors, the base of larp.
- **[Darner](https://github.com/tyr0nsur/Darner)** (DualSense, button prompts, mouse camera) and
  **MrEikka/jaxe** (RX 6000 fixes).

Licensed under **GPL-3.0-or-later**. See [LICENSE](LICENSE).
