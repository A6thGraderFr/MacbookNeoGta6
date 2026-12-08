# Handoff: Mac port state (December 2026)

Everything up to PR 5 is on `main`; the translated-shader memory change (below, "Done (RAM:
translated shaders...)") is on `claude/intelligent-goodall-9g1pou` until it is merged.
Nothing here has run on a Mac yet.

## Status in plain words (8 December 2026)
- **Where the code is:** all work is in `main`. PRs 1, 2, 4 and 5 came from
  `claude/intelligent-goodall-9g1pou`, PR 3 from `claude/adoring-pasteur-wiqe0c`, and four
  commits went straight to `main` from that second branch.
- **Does it build:** the whole workspace type-checks for Windows (`cargo check`, re-run after
  PR 5). clippy finds nothing on lines the Mac work wrote; its findings are in upstream code. A real Windows build (`cargo build --release`) has not finished anywhere yet:
  the Mac kit workflow's only run was stopped when Actions were turned off.
- **Does it run on a Mac:** unknown. The first blocker to look for is whether D3DMetal offers
  the D3D12 interfaces larp needs (see "Unverified assumptions").
- **Biggest speed change (PR 5):** game memory is copied inside the process under Wine
  instead of through Windows calls (`LARP_WINE_IN_PLACE`). On CrossOver 24, GPTK 2 and
  Whisky every such read froze the whole game (thousands a frame); on newer CrossOver it
  still saves a system call per copy, and every write-back skips a wineserver request.
  Run `Start on Mac.command --check-copies` first on the Mac: it tests this under your Wine.
- **Latest RAM change (after PR 5):** translated shaders are no longer copied into RAM for the
  whole run. Their code is read from the shader cache's files, mapped read-only, so macOS can
  drop those pages when memory is short instead of swapping (`LARP_SHADER_CACHE_MAP`). How
  many MB that is shows in the once-a-minute memory line (`... translations N MB (M MB of them
  pages of the shader cache's files ...)`).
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

## Done (PR 5: copies of game memory inside the process under Wine)
- Found in Wine's source (`dlls/ntdll/unix/virtual.c`, `server/mach.c`): up to Wine 9.10,
  `NtReadVirtualMemory` of the own process is a `read_process_memory` wineserver request; on
  macOS the server answers it with `task_suspend` of the whole process, `mach_vm_read`,
  `task_resume`. Wine 9.20 and 10.0 read the own process locally (a `memmove` under
  `__TRY` after touching each destination page). `NtWriteVirtualMemory` is a server request
  (`mach_vm_write` on macOS) in every version. larp read write-watched heaps and the 4 MiB
  windows through `ReadProcessMemory` (`host::read_to`), wrote what shaders wrote back with
  `ReadProcessMemory` used as a write under Wine (`host::write_mapped`), and made CPU title
  copies the same way (`host::copy_mapped`). CrossOver 24 is Wine 9.0, GPTK 2 is CrossOver
  24, Whisky and GPTK 1 are Wine 7.7.
- `safecopy.rs` `wine`: those copies are made with a second `rep movsb` routine
  (`larp_copy_wine`) whose faults (access violation, in-page error, guard page) go to its
  failure return, then the old kernel path runs unchanged. Only where each title side lies in
  one title reservation (`regions::in_title_reserved`, a new set of every `XMemVirtualAlloc`
  range: never a thread stack), and with each title side held against the runtime's remaps
  (`watch::title_memory_reading_now`; a remap under way sends the copy the old way).
  `LARP_WINE_IN_PLACE` (default `mac_defaults()` under Wine; `1` any Wine; `0` off). Counted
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

## Done (RAM: translated shaders as pages of the shader cache's files)
- Every shader the run translates is kept for the run (`pipeline.rs` `Shader::translated`,
  a `OnceLock` per shader), and with it its DXIL: read from the shader cache entry into a
  `Vec`, memory of the process's own for the whole run, though only a pipeline's making
  reads it. The title has thousands of programs (2,677 compute programs alone).
- `larp-shader` `HostShader::dxil` is now `Cow<'static, [u8]>`. `shader_cache.rs` `Entry`:
  an entry is mapped read-only (`crate::mapped::read_only`, the helper the stored containers
  already used, moved out of `pipeline/created.rs`) and decoded with `decode_with`, which keeps
  the code as a slice of the mapping (offset 12 of the entry); the rest of the entry (bindings,
  samplers) is still decoded into small vectors. A view is never unmapped once it decodes
  (the translation lives as long as the process); one that does not decode is unmapped before
  the entry is removed. A miss writes the entry and maps it the same way, so first runs gain
  too. Replaced shaders (`shader_replace`) and runs with no cache keep owned code.
- Counted: `pipeline::kept()[5]`, shown in the memory line and the diagnostics memory line.
- `LARP_SHADER_CACHE_MAP=0` (or `off`) reads entries into memory as before. Mapping that
  fails falls back to a read (said once).
- The shader cache keys on the translator's sources while `translation-manifest.txt` is stale
  (it already was on `main`), so this change translates every shader once more on a machine
  that has a cache from an older build. The owner has not run the game yet: no cost there.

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
  mapped `created-shaders.bin`; translations' code is now pages of the shader cache's files
  (above), the small rest of each translation the process's own memory.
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

- PR 5: `cargo check` of the workspace and of `larp-gpu --features diagnostics --tests`
  pass with only the old warnings; clippy adds nothing on the changed lines. The check tool
  builds for `x86_64-pc-windows-gnu` and checks for `-msvc`. It could not be run here: Wine
  9.0 installs in this container but aborts in its own loader (`free(): invalid pointer`)
  before any Windows code runs. Nothing of PR 5 has run under Wine yet.

- RAM change (translated shaders): `cargo check` of the workspace (all targets) and of
  `larp-gpu --features diagnostics --tests` pass with only the old warnings; clippy adds
  nothing on the changed lines. A scratch test on Linux runs the new `decode_with` against
  `encode`: the code decodes as a slice at offset 12 of the entry, equal to the original, and
  an entry one byte short or long is refused without the code being kept. `larp-shader` unit
  tests pass on Linux. Not run under Wine or on a Mac.

## Unverified assumptions
- RAM change: that Wine maps a read-only view of a regular file with `mmap` on macOS (it does
  in upstream `map_file_into_view`; the stored containers rely on the same), so the pages are
  the file's and macOS can drop them; that thousands of small views (one per translation,
  64 KiB of address space each) cost nothing worth measuring. Read the memory line.
- PR 5: that CrossOver's and Apple's Wine builds keep upstream's `NtReadVirtualMemory` and
  `server/mach.c` (they are patched forks); that Rosetta reports the exact `rep movsb`
  address on a fault (upstream's in-place reads already rely on it on a Mac).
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
2. On the Mac: `Start on Mac.command --check-copies` (all PASS expected; the timing line says
   what Wine's own copy costs there), then the first run: read the `host device:` lines
   (adapter, barriers, mesh shaders, wave lanes), the once-a-minute copy line, and the memory
   line's `translations ... MB (... MB of them pages of the shader cache's files)`.
3. If D3DMetal lacks the enhanced-barrier interfaces: a legacy `ResourceBarrier` fallback in
   `crates/larp-gpu/src/barriers.rs` (layouts map to states; buffers need state tracking).
4. Compact always-on FPS counter (was started then dropped): reuse the sampler in
   `crates/larp-gpu/src/overlay/perf.rs`, which already computes 1% / 0.1% lows.
5. No-visual-cost frame ideas still open: fewer render-pass splits on Apple's tile GPU
   (barriers between draws break Metal render encoders), and dropping `MTL_HUD_ENABLED`
   and `LARP_PERF_OVERLAY` once measuring is done.
