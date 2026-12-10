# Mac-Loader on a Mac under Wine (retired)

> **This road is retired (December 2026).** Mac-Loader is now a native macOS program with no
> Wine (see the README and `docs/native-macos.md`), and the workflow that built the Windows
> program and packed the Mac kit described below has been deleted. This page is kept as the
> record of the Wine road: what it needed, how it was tuned for 8 GB, and what it found.

This fork adds a jerry-rigged path for Apple silicon Macs, aimed at the
**8 GB MacBook Neo (A18 Pro)**. It is an experiment: expect it to crash, to
stop at the first shader build, or to run at a few frames a second. Nothing
here is tested on a real Mac yet.

You still need your own game files (the folder with `game_scarlett_master.exe`
and the `.rpf` archives). This repository contains none.

## What you need

- An Apple silicon Mac on **macOS 15.4 or newer** (Rosetta runs AVX2 code from there).
- **Rosetta 2** (the launcher offers to install it).
- A Wine with Apple's **D3DMetal**. **No CrossOver needed**: the free one is Apple's **Game
  Porting Toolkit**, packaged for Homebrew by Gcenx:
  `brew install --cask gcenx/wine/game-porting-toolkit` (the launcher offers to run this when
  it finds no Wine; it installs `/Applications/Game Porting Toolkit.app`). That build is
  **Wine 7.7 with D3DMetal 3.0** (its Wine comes from Apple's original toolkit recipe,
  CrossOver 22.1.1 sources; only D3DMetal is new). CrossOver 24 or newer works too and is
  used with `--crossover`; Whisky (also Wine 7.7, with D3DMetal) should work the same way (untested).
  Newer D3DMetal matters: Mac-Loader needs DirectX 12 Ultimate features.
- On a Wine older than 9.0, Mac-Loader runs **without memory placeholders** (experimental): the
  game's physical memory is normally mapped with `MEM_RESERVE_PLACEHOLDER` and `MapViewOfFile3`,
  which Wine has only from 9.0. Instead each reservation is a plain one, released and reserved
  again around each view; in the instant between, another thread's allocation could land
  there and that mapping fails. Mac-Loader prints a `host note` line saying which way it maps.
  The launcher also puts `compat/bcryptprimitives.dll` next to `mac-loader.exe` for such a Wine
  (Rust's runtime imports `ProcessPrng` from it, and Wine before 9.0 has no such DLL).
- If the Wine has no D3DMetal (`lib/external/D3DMetal.framework`), the launcher says so; open
  Apple's Game Porting Toolkit `.dmg` (developer.apple.com/games, free Apple account) and
  start the launcher again: it copies the dmg's `redist/lib` into that Wine.
- About 30 GB free disk space (shader cache and macOS swap).

## Steps

1. On GitHub, open this repository's **Actions** tab, pick the latest **Mac kit** run, and
   download **mac-loader-mac-kit** (enable Actions for the fork first if GitHub asks).
2. Unzip it twice (the download holds `mac-loader-mac-kit.zip`) into a folder in your home folder.
3. Right-click **Start on Mac.command** > **Open** (the first time only; it is not signed).
4. Choose your game folder when asked. The first start translates every shader once; on this
   Mac that can take an hour or more. Leave the window visible: D3DMetal can hang if the
   game window is hidden.

Options (run from Terminal): `--crossover` to use CrossOver even when the free toolkit is
installed, `./Start\ on\ Mac.command --textures 3` for the lowest textures,
`--pick-game` to choose the game folder again, `--no-hud` to hide Apple's performance HUD,
`--check-copies` to test Mac-Loader's in-process memory copy under your Wine without starting the
game (it prints PASS or FAIL per check and how long Wine's own copy takes; the output is also
in `logs/check-copies.log`).

## What the Mac changes do

- Mac-Loader sees that it runs under Wine on macOS (`wine_get_host_version`) and logs a
  `host           Wine ... on Darwin` line.
- D3DMetal may present the Mac's GPU as an AMD card; Mac-Loader no longer turns on the AMD
  Windows driver workarounds for it.
- Mac-Loader normally refuses a GPU without D3D12 *enhanced barriers*. On a Mac it goes on if the
  translation layer has the needed interfaces (`MAC_LOADER_ENHANCED_BARRIERS=assume`).
- **Game memory copied inside the process** (`MAC_LOADER_WINE_IN_PLACE`, on by default): every
  frame Mac-Loader copies thousands of pieces of game memory to the GPU's copies and back (what
  shaders wrote). It used to ask Windows to do each copy (`ReadProcessMemory`,
  `NtWriteVirtualMemory`). In Wine 9.0 to 9.10 (CrossOver 24 is built on 9.0), each such
  read is a request to the wineserver, which on macOS
  suspends every thread of the game around a `mach_vm_read` of it; each write is a
  wineserver request in every Wine. Mac-Loader now makes the copy itself, the way Wine 9.20 and
  later do their own read (a plain copy that a fault stops), and falls back to the old way
  for any copy that hits a page that is not there. Picture and behaviour are unchanged.
  `MAC_LOADER_WINE_IN_PLACE=0` turns it off; a log line once a minute counts the copies.
- **30 fps cap by default** (`MAC_DEFAULTS` in `crates/mac-loader-game/src/settings.rs`): the
  title's own console rate. The picture, effects and sound stay the title's own settings.
  `settings.ini` or F10 overrides it.
- **Hot pages** (`MAC_LOADER_WATCH_HOT`, on by default): memory the title rewrites every frame is no
  longer re-armed for write tracking each time. Under Wine every re-armed 4 KiB page costs a
  memory fault on the title's next write to it, which on a Mac goes through a Mach exception
  under Rosetta; a page written again within 100 ms of its re-arming stays unarmed for a second
  and is simply copied at each refresh. No write can be missed this way. `MAC_LOADER_WATCH_HOT=0`
  turns it off, a number sets the window in milliseconds.
- **Streaming beside the title**: the DirectStorage workers that read, inflate and unpack the
  title's assets run below the title's threads, and two fewer than the cores (4 on a MacBook
  Neo), so streaming while driving does not take a frame thread's turn. `MAC_LOADER_DSTORAGE_WORKERS`
  still sets the count.
- **Decoded-texture store sized for a Mac**: at most 24 GB on disk (was 256 GB, more than a
  MacBook Neo's whole disk, which macOS's swap needs room on), and 64 MB of decoded bytes queued
  in memory for its writer (was 256 MB). `MAC_LOADER_DSTORAGE_CACHE_GB` still sets the cap.
- **Streaming buffers reused**: each DirectStorage worker keeps its read and inflate buffers (up
  to 4 MB each) for the next request. It used to allocate, zero and free them for every
  request; under Wine one past half a MB is memory mapped and unmapped each time, under the
  process's one lock on its address space.
- **Even frame pacing** on by default: a frame starts one interval (33.3 ms) after the last,
  never early to catch up after a slow one, so a near-miss does not show as 45 ms / 21 ms
  judder. `MAC_LOADER_EVEN_PACING=0` turns it off.
- **Waits to the microsecond**: the layer's short waits (frame pacing, the watch of a GPU
  memory value a queue waits for, the controller polls) sleep inside the process
  (`NtDelayExecution`). A plain sleep under Wine is a wine server timer: whole milliseconds and
  server round trips each time, so a frame started up to a millisecond after its interval ended.
- **Busy-waits that rest** (`MAC_LOADER_SPIN_EASE`, on by default): the game's render thread waits for
  the GPU by calling `Sleep(0)` in a loop, which under Wine returns at once, so it held one of
  the two fast cores for the whole wait and warmed a Mac that has no fan. Once such a loop has
  gone on for 2 ms it sleeps 0.1 ms a pass: the game sees the GPU finish at most 0.1 ms later,
  and the core runs the other threads meanwhile. The log names the first places it happens
  (`title waits: a Sleep(0) poll went on for 2 ms; it naps between its passes`).
  `MAC_LOADER_SPIN_EASE=0` turns it off.
- **Pipeline cache keyed for D3DMetal**: compiled pipelines are kept in
  `cache/pipelines/blobs-mac-<hash>` (Wine's version and the macOS release), not in a folder
  named from vkd3d-proton's blob header, which D3DMetal's blobs do not have. A CrossOver or
  macOS update starts a new folder (one long compile once).
- **Shader containers from disk**: the containers of every shader earlier runs saw
  (`created-shaders.bin` beside the pipeline blobs) are mapped from that file for the run, not
  copied into memory. macOS can drop those pages and read them again when it is short of RAM,
  where copies could only be compressed or swapped. The start no longer holds the file twice,
  and the list of new shaders waiting to be saved holds the shaders, not another copy of each.
- **Translated shaders' code in a file** (`MAC_LOADER_SHADER_CODE_FILE`, on by default, every OS):
  the translated code (DXIL) of every shader the run uses was held in memory for the whole run,
  though only a pipeline's making reads it. It is now copied into one file of the run's
  (`translated-code-<n>.bin` in the pipeline cache folder), mapped in 16 MB chunks, and
  deleted when the run ends. macOS drops those pages for free when it is short of RAM (each
  chunk is written to the file when the next opens) and reads them back if a pipeline needs
  them. One file and not one per shader: under Wine every mapped file stays open in the
  wineserver, which serves every Windows program of the bottle and has a limit on open files;
  thousands of shaders would have used that up. The memory line says how many MB of
  translations are in the file. `=0` keeps them in memory as before.
- Lower memory use: Series S mode, a small streaming budget, the layer's GPU budget at 3/5 of
  what the system offers, no frame generation.
- Kept pipelines off (`MAC_LOADER_KEEP_DRAWN`, `1` turns it back on): less RAM, a short hitch at
  a pipeline's first draw.
- While the game window is minimized Mac-Loader skips presenting (D3DMetal can hang there for good)
  and sleeps a frame instead. A window merely covered by others is not detected: keep it visible.
- `MAC_LOADER_MAC_DEFAULTS=0` turns the Mac defaults off; `=1` forces them on.

## Why it needs so much memory

The game is a Series S title and plans for 7.6 GB of memory of its own, the console's
amount; it sizes its streaming pools from that, not from the Mac. Mac-Loader then holds a second
copy of what the GPU reads, because the console's GPU reads the game's memory in its own
layout and a PC GPU cannot:

- **Textures**: each texture the game loads whole sits in its memory and again in the GPU's
  layout. Streamed mip levels are the exception: they go straight to the GPU's copy.
- **Buffers**: each game buffer a draw uses gets a copy the GPU reads, brought up to date from
  the game's memory before each submission. Big ones (1 MB and up, while the budget allows)
  also get a side the CPU fills, and, where shaders write them, one more the GPU compares
  against to find what they wrote.
- **Memory outside buffers**: what draws read from the game's own allocator is copied in 4 MB
  windows. One measured PC run held 3.3 GB of these windows during gameplay.
- On top of that: macOS, Wine, Rosetta's translated code and D3DMetal's compiled pipelines.

On a Mac all of these copies are the same RAM, so the copies are pure duplication there. The
fix that keeps every texture and effect is to let the GPU read the game's memory where it lies.
Whether D3DMetal allows that is checked at start:

    host device: unified memory: can the GPU read game memory where it lies ...
      heap_from_address=... heap_from_section=... heap_from_range=...

`yes ... a buffer placed in it: yes` on these means a copy-free path for buffers can be built;
`no` means the copies have to stay. Send that line from your first run.

Once a minute the log also says where the layer's memory is:

- `memory: process ... MB private and resident; host copies of title memory ...`: the copies,
  the windows and the snapshot buffers.
- `the layer's memory on the host device, MB: ...`: the GPU side by purpose (streamed textures,
  the game's textures, copies, ray tracing, ...), what the system counts, and the budget line.
- `shaders kept for the run: ... containers ... MB (... MB of them pages of the stored file,
  which the system can let go), ... translations ... MB`: what the shader table holds.

## Reading what happened

Logs are in `logs/` beside the launcher. Look for:

| Log says | Meaning |
|---|---|
| `host note      this Wine (...) lacks memory placeholders` | Wine older than 9.0 (the free toolkit): the game's memory is mapped without them. Expected there. |
| `physical pages: mapping failed (no placeholders)` | On such a Wine, another allocation took the spot in the instant a view was moved. Report it; CrossOver 24+ avoids it. |
| a dialog or log line that `bcryptprimitives.dll` is missing | Wine before 9.0 without the kit's stand-in: use the launcher (it copies `compat/bcryptprimitives.dll` into `bin/`). |
| `unimplemented function ...` | This Wine lacks a function Mac-Loader calls: send the log line. |
| `host problem   the CPU (or Rosetta) reports no AVX2...` | macOS older than 15, or started without `ROSETTA_ADVERTISE_AVX=1` (use the launcher). |
| `skipping adapter` / `no ID3D12Device10` | This D3DMetal lacks enhanced barriers: try a newer CrossOver / GPTK. |
| `host device: mesh shaders supported=false` | No mesh shaders: much of the world will not draw. |
| illegal instruction, exit right away | Rosetta without AVX2: update macOS. |
| `device removed`, freezes, swap full | Out of memory: `--textures 3`, quit every other app. |
| `title memory copies in the process under Wine: ... given back to the kernel` | Copies that hit a missing page and went the old way. A few are normal; a crash or hang after this line: start with `MAC_LOADER_WINE_IN_PLACE=0`. |

With 8 GB of memory shared by macOS, the GPU and a game made for a console with 10 GB,
running at all would be a win. Playable frame rates are not expected.
