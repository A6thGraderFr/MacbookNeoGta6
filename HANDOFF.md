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
- Frame cap raised from 30 to 60 in the launcher (`LARP_FRAME_RATE=60` plus `settings.ini`).
  No visual change; it only matters if the Mac beats 30 fps. An older `settings.ini` with 30
  is overridden by the env var.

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
