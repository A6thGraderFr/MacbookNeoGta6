# Handoff: Mac port state (December 2026)

Everything is on `main`. Nothing here has run on a Mac yet.

## Status in plain words (8 December 2026)
- **Where the code is:** all work is in `main` (head `7c9148d`). PR 1 and PR 2 came from
  `claude/intelligent-goodall-9g1pou`, PR 3 from `claude/adoring-pasteur-wiqe0c`, and four
  later commits went straight to `main` from that second branch. No branch holds anything
  `main` lacks.
- **Does it build:** the whole workspace type-checks for Windows (`cargo check`, re-run on
  `main` at `7c9148d`). clippy finds nothing on lines the Mac work wrote; its findings are in
  upstream code. A real Windows build (`cargo build --release`) has not finished anywhere yet:
  the Mac kit workflow's only run was stopped when Actions were turned off.
- **Does it run on a Mac:** unknown. The first blocker to look for is whether D3DMetal offers
  the D3D12 interfaces larp needs (see "Unverified assumptions").
- **What it does for speed, with no visual change:** steadier frame pacing, precise short
  waits under Wine, the game's busy-waits rest instead of holding a fast core, write
  tracking skips pages the game rewrites every frame, asset streaming runs below the game's
  threads and reuses its buffers, the shader store is mapped from disk instead of copied.
- **What still lowers the picture (from the first pass, your call):** the launcher writes
  `texture_detail = 2` (2 levels down) and `scaling_mode = 1/2` (half render size) into
  `data/7952987A/settings.ini`, and larp defaults texture detail to 2 on a Mac. The 30 fps
  cap stays. To get the full picture back: launcher `--textures 0`, and set
  `scaling_mode` back in F10 or delete that line from `settings.ini`. Memory may then run out
  on 8 GB.
- **To try it:** turn Actions back on, run "Mac kit", download `larp-mac-kit`, follow
  `docs/macos.md`. Send back `logs/play-*.log` from the first run.

## Done
- `crates/larp-gpu/src/platform.rs`: Wine / macOS detection (`wine_get_host_version`),
  `mac_defaults()` (`LARP_MAC_DEFAULTS`), Apple-GPU and AMD-driver decisions, unit tests.
- `host.rs`: Mac GPUs shown as AMD by D3DMetal skip AMD Windows workarounds; Mac log line;
  `unified_memory()`; enhanced-barrier bit not required on Mac (`LARP_ENHANCED_BARRIERS`);
  Present skipped while minimized on Mac.
- `cardmem.rs`: texture drop up to 3; unified-memory budget at 3/5 of the system's on Mac.
- `larp-hle/settings.rs`, `larp-game/settings.rs`: "3 levels down"; Mac default 2.
- `pipeline/make.rs`: AMD leave-outs via `is_amd()`; `LARP_KEEP_DRAWN` off on Mac.
- `mac/Start on Mac.command`, `.github/workflows/mac-kit.yml`, `docs/macos.md`, README.
- (Superseded below) The launcher once forced a 60 fps cap; the cap is 30 again, from
  `MAC_DEFAULTS`.

## Done (performance pass for the 8 GB MacBook Neo)
- `larp-game/settings.rs` `MAC_DEFAULTS`: only `frame_rate = 30` (the owner wants the picture,
  effects and sound at the title's own settings; an earlier pass that lowered ~60 of them was
  taken back). Applied in `larp-hle/settings.rs` `load` where the file says `default`.
- `larp-gpu/watch.rs` hot pages (`LARP_WATCH_HOT`, default 100 ms on Mac): a 64 KiB page found
  written within the window of its re-arming is not re-armed for 1 s (write watch: GetWriteWatch
  without reset + ResetWriteWatch on the other written runs; guards: the block is left open,
  never in `clean`). Unit tests in `hot_tests`. Measure: fault counts / `guards` time on the
  frame line with and without `LARP_WATCH_HOT=0`.
- `larp-hle/modules/dstorage.rs`: on Mac, workers default to cores − 2 (min 2) and run at
  below-normal priority (test `worker_tests`). `dstorage/store.rs`: on Mac the cap defaults to
  24 GB and the writer's queue to 64 MiB.
- BCPack decoder looked at: allocations per call are small next to the rANS work; not changed
  without test vectors (bit-exactness).
- `larp-gpu/frame.rs`: even pacing defaults on under `mac_defaults()`.
- `larp-gpu/pipeline/blobs.rs`: on macOS the blob folder is `blobs-mac-<fnv(wine version,
  darwin release)>`; `VKD3D_CONFIG` is not touched on macOS.
- Launcher: only the two lines forcing 60 fps removed (`LARP_FRAME_RATE=60`, `frame_rate = 60`).
  An older `data/7952987A/settings.ini` with `frame_rate = 60` still wins: delete that line.

## Done (memory pass)
- `larp-gpu/host.rs` `unified_probe` (Mac only, `LARP_UMA_PROBE=0` skips): logs whether
  D3DMetal opens a heap over the process's own memory (`OpenExistingHeapFromAddress`, over a
  pagefile section `OpenExistingHeapFromFileMapping`, over a range `OpenExistingHeapFromAddress1`)
  and places a buffer in it, plus CacheCoherentUMA, tiled tier and GPU upload heaps. Nothing
  goes by it yet: it decides whether a copy-free path for title buffers on a Mac is possible.
- `larp-gpu/hostmem.rs`: with the Mac defaults the per-pool memory line (and the card budget
  line) is written at info level once a minute, so a plain log says where the memory went.
- `docs/macos.md` "Why it needs so much memory".

## Done (efficiency pass: less memory, steadier frames, nothing lowered)
- `larp-gpu/platform.rs` `nap`: under Wine with the Mac defaults a short wait is
  `NtDelayExecution(FALSE, ..)` (Wine: `select()` in the process, microseconds) instead of
  `std::thread::sleep` (a high-resolution waitable timer: wine server, whole ms). Used by frame
  pacing (`frame.rs` `wait`), the queue value watcher (`queue.rs`, 100 µs), the GameInput poll
  and rumble threads and the SDL input loop.
- `larp-gpu/framewaits.rs` `title_sleep`: a `Sleep(0)` loop from one place (next call within
  20 µs of the last return) that has gone on for 2 ms naps 100 µs a pass (`LARP_SPIN_EASE`,
  default `mac_defaults()`); the render thread's fence-memory spin held a fast core for the
  GPU's whole frame. Tests `spin_tests` (`spin_pass`). The `LARP_CARD_TIMES` timing moved to
  `timed_sleep`, unchanged.
- `larp-gpu/pipeline/created.rs` `stored_containers`: `created-shaders.bin` mapped read-only for
  the run (`map_read_only`); `ListedShaders::stored` makes listed shaders keep slices of it
  (`Shader::container` is a `Cow<'static, [u8]>`, `shader_stored`), and the first save scans the
  mapping instead of reading the file again. A file ending in a torn record is read into memory
  instead (a save must cut that record off, and a file with a mapping open cannot be made
  shorter). `Noted::fresh_shaders` holds `Arc<Shader>`, not a copy of each container, and
  `append` writes through a 1 MiB buffer instead of gathering every body first. Test
  `appended_records_read_back_and_a_torn_one_is_written_over`.
- `shadow.rs` `memory_line`: a `shaders kept for the run` line (containers, of them mapped bytes,
  translations; `pipeline::kept`).
- `larp-hle/modules/dstorage.rs` `Scratch`: per-worker reused buffers (source read and plain-read
  bounce; zlib stage before BCPack), up to 4 MiB each (`SCRATCH_KEEP`), larger requests get
  their own. Test `scratch_tests`.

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
  mapped `created-shaders.bin`; translations are still the process's own memory.
- Not changed: the window grid (a 256 KiB grid tripled copying per frame), the snapshot pool
  size and card copies (both trade RAM for CPU time; the memory line shows which is larger).

## Looked at, not changed (needs a Mac to measure)
- Card-side copies of big title buffers (`shadow.rs` `card_for`) double their memory on unified
  memory with no bus to save; but the card path finds shader writes the host path misses
  (missing walls), so not turned off.
- `LARP_GUARD_HOT`, `LARP_WINE_NO_SPARSE`, `LARP_LOOP_EXIT`, `LARP_JOIN_EDGES` are documented in
  `docs/environment-variables.md` but do not exist in this fork's code.
- Deflating kept shader containers and translations in memory: dropped. zlib-rs on LLVM bitcode
  (the DXIL format) measured 1.36x at level 1 and 1.5x at level 6; macOS compresses cold
  anonymous pages itself; and every pipeline's blob name hashes its DXIL, so each start would
  inflate every translation. Mapping the stored containers (above) frees more for less.
- Texture detiling (`larp-formats` `Layout::walk`): already copies precomputed runs per row, as
  fixed-size chunks where the runs allow; a GPU kernel for it would be a project of its own.

## Verified
- `cargo check --target x86_64-pc-windows-msvc --workspace --all-targets` passes (no new warnings;
  the app's build script needs `dxc`, given a stub here), also `-p larp-gpu --features
  diagnostics --tests`; `cargo clippy` adds nothing in the changed code.
- `platform.rs` tests pass (run on Linux by including the file in a scratch crate); so do the
  efficiency pass's `spin_tests`, the append test and `scratch_tests` (same way).
- Launcher: `bash -n` only. The Mac kit workflow has not completed a run yet (Actions were
  turned off after the first start).
- Re-checked on `main` at `7c9148d` (8 December): `cargo check --target x86_64-pc-windows-msvc
  --workspace --all-targets` passes with only the old warnings; `cargo clippy` findings in the
  files changed since PR 3 are all on lines from upstream commits.

## Unverified assumptions
- Whether D3DMetal exposes `ID3D12Device10` / `ID3D12GraphicsCommandList7` (needed even
  with `assume`), mesh shaders and SM 6.6 on the A18 Pro. GPTK 4 reports FL 12_2 on M5.
- `CX_GRAPHICS_BACKEND=d3dmetal` as CrossOver's backend switch (the launcher sets it; the
  user may need to pick D3DMetal in the bottle settings).
- `ROSETTA_ADVERTISE_AVX=1` exposing AVX2 to the title (community-documented, macOS 15.4+).

## Checked for free frame time (no visual cost), nothing to change
- Shader clean-up passes (`LARP_SHADER_OPT`) already default to all passes.
- The CPU fast paths in `perf_flags.rs` already default on.
- Debug checks (`LARP_HEAP_CHECK`, `LARP_KEPT_CHECK`, `LARP_GPU_TIMING`, object names)
  already default off.
- Thread placement (`LARP_CORES`) binds only when the host reports different core classes.
  macOS ignores hard affinity, so it should have no effect there; check the log line.

## Next steps, by value
1. Run the Mac kit workflow; fix the Windows build if it fails.
2. First Mac run: read the `host device:` lines (adapter, barriers, mesh shaders, wave lanes).
3. If D3DMetal lacks the enhanced-barrier interfaces: a legacy `ResourceBarrier` fallback in
   `crates/larp-gpu/src/barriers.rs` (layouts map to states; buffers need state tracking).
4. Compact always-on FPS counter (was started then dropped): reuse the sampler in
   `crates/larp-gpu/src/overlay/perf.rs`, which already computes 1% / 0.1% lows.
5. No-visual-cost frame ideas still open: fewer render-pass splits on Apple's tile GPU
   (barriers between draws break Metal render encoders), and dropping `MTL_HUD_ENABLED`
   and `LARP_PERF_OVERLAY` once measuring is done.
