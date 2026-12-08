# Handoff: Mac port state (December 2026)

Branch: `claude/intelligent-goodall-9g1pou`. Nothing here has run on a Mac yet.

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
- `larp-game/settings.rs` `MAC_DEFAULTS`: 1280x720 at 1/2 render scale, 30 fps cap, textures 2
  down, ~60 of the title's quality fields low/off (shadows, GI, reflections, volumetrics, water,
  RT shadows + BVH quality, lod_scale 0.5, grass_lod 0.25, texture streaming). Applied in
  `larp-hle/settings.rs` `load` where the file says `default` and `mac_defaults()` is on; logged.
  Tests: every entry is a valid choice; 30 fps at 720p.
- `larp-gpu/frame.rs`: even pacing defaults on under `mac_defaults()`.
- `larp-gpu/pipeline/blobs.rs`: on macOS the blob folder is `blobs-mac-<fnv(wine version,
  darwin release)>`; `VKD3D_CONFIG` is not touched on macOS.
- Launcher: only the two lines forcing 60 fps removed (`LARP_FRAME_RATE=60`, `frame_rate = 60`).
  An older `data/7952987A/settings.ini` with `frame_rate = 60` still wins: delete that line.

## Looked at, not changed (needs a Mac to measure)
- Write watching under Wine (`larp-gpu/watch.rs`): Wine emulates `GetWriteWatch` with page
  protection and faults; under Rosetta on macOS each fault is expensive. Likely the biggest CPU
  cost of the layer on the Neo. Measure first (frame line, `LARP_CARD_TIMES=1`).
- Card-side copies of big title buffers (`shadow.rs` `card_for`) double their memory on unified
  memory with no bus to save; but the card path finds shader writes the host path misses
  (missing walls), so not turned off.
- `LARP_GUARD_HOT`, `LARP_WINE_NO_SPARSE`, `LARP_LOOP_EXIT`, `LARP_JOIN_EDGES` are documented in
  `docs/environment-variables.md` but do not exist in this fork's code.

## Verified
- `cargo check --target x86_64-pc-windows-msvc --workspace --all-targets` passes (no new warnings).
- `platform.rs` tests pass (run on Linux by including the file in a scratch crate).
- Launcher: `bash -n` only. The Mac kit workflow has not completed a run yet (Actions were
  turned off after the first start).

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
