# larp on a Mac (experimental)

This fork adds a jerry-rigged path for Apple silicon Macs, aimed at the
**8 GB MacBook Neo (A18 Pro)**. It is an experiment: expect it to crash, to
stop at the first shader build, or to run at a few frames a second. Nothing
here is tested on a real Mac yet.

You still need your own game files (the folder with `game_scarlett_master.exe`
and the `.rpf` archives). This repository contains none.

## What you need

- An Apple silicon Mac on **macOS 15.4 or newer** (Rosetta runs AVX2 code from there).
- **Rosetta 2** (the launcher offers to install it).
- A Wine with Apple's **D3DMetal**: the newest **CrossOver** (free trial, recommended),
  or Whisky / Apple's Game Porting Toolkit. Newer D3DMetal (GPTK 3/4) matters: larp needs
  DirectX 12 Ultimate features.
- About 30 GB free disk space (shader cache and macOS swap).

## Steps

1. On GitHub, open this repository's **Actions** tab, pick the latest **Mac kit** run, and
   download **larp-mac-kit** (enable Actions for the fork first if GitHub asks).
2. Unzip it twice (the download holds `larp-mac-kit.zip`) into a folder in your home folder.
3. Right-click **Start on Mac.command** > **Open** (the first time only; it is not signed).
4. Choose your game folder when asked. The first start translates every shader once; on this
   Mac that can take an hour or more. Leave the window visible: D3DMetal can hang if the
   game window is hidden.

Options (run from Terminal): `./Start\ on\ Mac.command --textures 3` for the lowest textures,
`--pick-game` to choose the game folder again, `--no-hud` to hide Apple's performance HUD.

## What the Mac changes do

- larp sees that it runs under Wine on macOS (`wine_get_host_version`) and logs a
  `host           Wine ... on Darwin` line.
- D3DMetal may present the Mac's GPU as an AMD card; larp no longer turns on the AMD
  Windows driver workarounds for it.
- larp normally refuses a GPU without D3D12 *enhanced barriers*. On a Mac it goes on if the
  translation layer has the needed interfaces (`LARP_ENHANCED_BARRIERS=assume`).
- **30 fps cap by default** (`MAC_DEFAULTS` in `crates/larp-game/src/settings.rs`): the
  title's own console rate. The picture, effects and sound stay the title's own settings.
  `settings.ini` or F10 overrides it.
- **Hot pages** (`LARP_WATCH_HOT`, on by default): memory the title rewrites every frame is no
  longer re-armed for write tracking each time. Under Wine every re-armed 4 KiB page costs a
  memory fault on the title's next write to it, which on a Mac goes through a Mach exception
  under Rosetta; a page written again within 100 ms of its re-arming stays unarmed for a second
  and is simply copied at each refresh. No write can be missed this way. `LARP_WATCH_HOT=0`
  turns it off, a number sets the window in milliseconds.
- **Streaming beside the title**: the DirectStorage workers that read, inflate and unpack the
  title's assets run below the title's threads, and two fewer than the cores (4 on a MacBook
  Neo), so streaming while driving does not take a frame thread's turn. `LARP_DSTORAGE_WORKERS`
  still sets the count.
- **Decoded-texture store sized for a Mac**: at most 24 GB on disk (was 256 GB, more than a
  MacBook Neo's whole disk, which macOS's swap needs room on), and 64 MB of decoded bytes queued
  in memory for its writer (was 256 MB). `LARP_DSTORAGE_CACHE_GB` still sets the cap.
- **Even frame pacing** on by default: a frame starts one interval (33.3 ms) after the last,
  never early to catch up after a slow one, so a near-miss does not show as 45 ms / 21 ms
  judder. `LARP_EVEN_PACING=0` turns it off.
- **Pipeline cache keyed for D3DMetal**: compiled pipelines are kept in
  `cache/pipelines/blobs-mac-<hash>` (Wine's version and the macOS release), not in a folder
  named from vkd3d-proton's blob header, which D3DMetal's blobs do not have. A CrossOver or
  macOS update starts a new folder (one long compile once).
- Lower memory use: Series S mode, a small streaming budget, the layer's GPU budget at 3/5 of
  what the system offers, no frame generation.
- Kept pipelines off (`LARP_KEEP_DRAWN`, `1` turns it back on): less RAM, a short hitch at
  a pipeline's first draw.
- While the game window is minimized larp skips presenting (D3DMetal can hang there for good)
  and sleeps a frame instead. A window merely covered by others is not detected: keep it visible.
- `LARP_MAC_DEFAULTS=0` turns the Mac defaults off; `=1` forces them on.

## Reading what happened

Logs are in `logs/` beside the launcher. Look for:

| Log says | Meaning |
|---|---|
| `skipping adapter` / `no ID3D12Device10` | This D3DMetal lacks enhanced barriers: try a newer CrossOver / GPTK. |
| `host device: mesh shaders supported=false` | No mesh shaders: much of the world will not draw. |
| illegal instruction, exit right away | Rosetta without AVX2: update macOS. |
| `device removed`, freezes, swap full | Out of memory: `--textures 3`, quit every other app. |

With 8 GB of memory shared by macOS, the GPU and a game made for a console with 10 GB,
running at all would be a win. Playable frame rates are not expected.
