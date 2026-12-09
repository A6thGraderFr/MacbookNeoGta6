# Handoff: Mac port state (December 2026)

Mac port by [A6thGraderFr](https://github.com/A6thGraderFr). Everything is on `main`,
including the run without CrossOver (the free Game Porting Toolkit build's Wine 7.7) and the
native port (`crates/larp-native`, no Wine at all). Nothing here has run on a Mac yet.

## Status in plain words (9 December 2026)
- **No CrossOver needed any more (newest work, branch above):** the free Wine with D3DMetal
  is Apple's Game Porting Toolkit packaged for Homebrew
  (`brew install --cask gcenx/wine/game-porting-toolkit`, the launcher offers it). It turned
  out to be **Wine 7.7** with D3DMetal 3.0 (its recipe is Apple's original one, CrossOver
  22.1.1 sources; only D3DMetal changes between toolkit versions), and larp needed Wine 9.0.
  larp now loads and maps memory on Wine 7.7 and 8.0; see "Done (no CrossOver)". Free Wine
  9+/11 builds (Gcenx's `wine-stable`) exist but ship no D3DMetal.
- **Native (no Wine at all): started, far from running the game.** `crates/larp-native` now
  provides the Windows platform's bottom layers on POSIX, tested with real code: Windows
  memory and sections, a PE image mapper, TEBs and TLS at `gs`, and Windows exceptions from
  signals (vectored handlers, the title's own `__try`/`__except`/`__finally`), a title
  started like a Windows process, and now **the title's C runtime** (832 `ucrtbase`/`vcruntime140`
  functions, in Rust; see "Done (native port, layer 2)"), and **a whole Windows console program
  now runs natively** (`hello.exe` through the `run` example: printf, qsort, the heap, atexit,
  and its own `__except` catching a segfault). The 42 tests of the first layer pass
  in CI on Linux and on an Apple silicon Mac under Rosetta; with the C runtime's 24 and the
  `run` example's 3, all 69 pass on Linux. **The C runtime has not run on a Mac yet:** for its commit (`b0497c9`) GitHub
  assigned no Apple silicon runner in four attempts ("not acquired by Runner of type hosted",
  a capacity notice for macOS arm64), so the macos-rosetta job was cancelled with no step run
  and the Native port run shows as failed. Re-run it from the Actions tab, or run
  `cargo test -p larp-native --target x86_64-apple-darwin` on a Mac. What remains: C++
  exceptions and `msvcp140` (if the title imports them), `larp-hle`/`larp-gpu` off the
  `windows` crate, and a Metal back end in place of D3D12. Plan and state:
  [docs/native-macos.md](docs/native-macos.md).
- **README:** restyled (CI and platform badges, a state-at-a-glance table, the long tables
  folded into click-to-open sections) and credits the Mac port's author; content unchanged.
- **Where the code is:** all work is in `main`. PRs 1, 2, 4, 5 and 6 came from
  `claude/intelligent-goodall-9g1pou`, PR 3 from `claude/adoring-pasteur-wiqe0c`, and four
  commits went straight to `main` from that second branch.
- **Does it build:** the whole workspace type-checks for Windows (`cargo check`, re-run after
  PR 6). clippy finds nothing on lines the Mac work wrote; its findings are in upstream code.
  **The real Windows build works:** Actions are on again and the "Mac kit" workflow builds
  `larp.exe` in release (`cargo build --release -p larp` on `windows-latest`) and packs the kit;
  it passed on `main` after PRs 4 and 5 and on every PR 6 commit (see "Verified").
- **Does it run on a Mac:** unknown. With the newest work it should start on the free
  toolkit (Wine 7.7) as well as CrossOver 24+. The next blocker to look for is whether
  D3DMetal offers the D3D12 interfaces larp needs (see "Unverified assumptions").
- **Biggest speed change (PR 5):** game memory is copied inside the process under Wine
  instead of through Windows calls (`LARP_WINE_IN_PLACE`). On CrossOver 24 (Wine 9.0) every
  such read froze the whole game (thousands a frame); on newer CrossOver it
  still saves a system call per copy, and every write-back skips a wineserver request.
  Run `Start on Mac.command --check-copies` first on the Mac: it tests this under your Wine.
- **Latest RAM change (PR 6):** translated shaders' code is no longer held in RAM for the
  whole run. It is copied into one file of the run's, mapped, so macOS can drop those pages
  when memory is short instead of swapping (`LARP_SHADER_CODE_FILE`). How many MB that is shows
  in the once-a-minute memory line (`... translations N MB (M MB of them pages of the run's
  code file ...)`).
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
- **To try it:** Actions tab, latest "Mac kit" run (on the branch above for the free path),
  download `larp-mac-kit`, follow `docs/macos.md`. Send back `logs/play-*.log` from the first
  run.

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
  copies the same way (`host::copy_mapped`). CrossOver 24 is Wine 9.0, CrossOver 25 Wine 10.0;
  Whisky and Apple's first toolkit are Wine 7.7 (which cannot run larp at all, see the
  compatibility check).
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

## Done (PR 6, RAM: translated shaders' code in a mapped file of the run's)
- Every shader the run translates is kept for the run (`pipeline.rs` `Shader::translated`,
  a `OnceLock` per shader), and with it its DXIL, though only a pipeline's making reads it.
  The title has thousands of programs (2,677 compute programs alone).
- `larp-shader` `HostShader::dxil` is now `Cow<'static, [u8]>`. `pipeline.rs` `keep_code`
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
- `LARP_SHADER_CODE_FILE=0` (or `off`) keeps the code in memory.
- The shader cache keys on the translator's sources while `translation-manifest.txt` is stale
  (it already was on `main`); `HostShader`'s field type changed, so a cache from an older build
  is translated once more. The owner has not run the game yet: no cost there.

## Done (no CrossOver: larp on Wine 7.7 / 8.0, the free Game Porting Toolkit build)
- **What the free toolkit is.** Gcenx's Homebrew cask `game-porting-toolkit` 3.0-3 is built
  from `apple/homebrew-apple` commit 2bc4428, whose formula is still `version "1.1"` on
  `crossover-sources-22.1.1` (Wine 7.7); its patches add no placeholder code. The cask puts
  `wine64` in `/Applications/Game Porting Toolkit.app/Contents/Resources/wine/bin`. Gcenx's
  `wine-stable` (11.0) and `wine@devel` (11.2x) are upstream Wine without D3DMetal.
- **How it was checked.** larp.exe was linked here for `x86_64-pc-windows-gnu` (stand-in
  objects for the C++ allocator) and its import table (359 functions, 25 DLLs) compared with
  upstream Wine 7.7's `.spec` export lists and its API-set schema
  (`scratchpad` script, not in the repo). Six problems: `MapViewOfFile3`, `UnmapViewOfFile2`,
  `DiscardVirtualMemory`, `SetProcessInformation` absent (the loader would refuse larp.exe);
  `ProcessPrng` in `bcryptprimitives.dll`, which Wine has only from 9.0 (Rust's standard
  library imports it); `RoOriginateErrorW` a stub. After the changes below every import
  resolves but that stub, which larp no longer calls under Wine.
- **Changes.**
  - `platform::placeholder_calls` looks `MapViewOfFile3` / `UnmapViewOfFile2` up and probes
    them once; `LARP_PLACEHOLDERS=0` turns them off (to try the other path on Windows).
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

## Done (native port, layer 1: `crates/larp-native`)
The Windows platform larp's runtime and the title's code stand on, rebuilt over POSIX, for an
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
  patching (on Windows `larp-loader` rewrites them).
- `teb`: TEB/PEB at `gs` (Linux `arch_prctl`; macOS the two TSD slots reserved for Windows
  code at `gs:[0x30]`/`gs:[0x58]`, as Wine does), per-thread TLS, TLS callbacks, TLS slots,
  title threads.
- `process` and `shared`: a title started as Windows starts a process (PEB, TLS index 0,
  fault handlers, `KUSER_SHARED_DATA` at `0x7ffe0000`, `DLL_PROCESS_ATTACH`, the entry point
  on a thread with the exe's stack reserve).
- `exception`: signals become Windows exceptions dispatched on the faulting thread's stack
  (outside the handler); vectored handlers, `RtlVirtualUnwind`, `__C_specific_handler`,
  `RtlUnwindEx`, `RaiseException`, `RtlCaptureContext`/`RtlRestoreContext` (resumes without
  touching the System V red zone, so larp's own code can be resumed by its vectored handlers).
- Test exe: `crates/larp-native/tests/fixtures/title.c`, built freestanding by `build.sh`
  there (clang + lld-link, no Windows SDK), checked in as `title.exe`.
- Not done then: the title's CRT imports (now layer 2, below), `larp-hle`/`larp-gpu` off the
  `windows` crate, Metal. See `docs/native-macos.md`.

## Done (native port, layer 2: the title's C runtime, `crates/larp-native/src/crt`)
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
- Hooks for larp: `set_path_mapper` (title paths to host paths; by default only `\` to `/`),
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

## Done (native port: a Windows program runs natively)
- `crates/larp-native/tests/fixtures/hello.c` → `hello.exe` (built by `build.sh`, which now makes
  one import library per C runtime DLL, the functions both fixtures use; `title.exe` came out
  byte-identical). It imports only the C runtime and starts as an MSVC program does.
- `crates/larp-native/examples/run.rs`: `cargo run -p larp-native --example run -- <exe> [args]`
  loads a program, binds its imports with `crt::bind`, runs it and exits with its code; imports
  it cannot bind are listed and the program is not started (exit 3).
- `crates/larp-native/tests/run_example.rs` (3 tests) runs the built example on `hello.exe` and
  checks every output line and the exit codes; CI runs `hello.exe` as a step on Linux and on the
  Mac, so its output is in the logs. On Linux: works, 69 tests pass, also in release.
- Next for real programs: `kernel32`/`ntdll` functions over `vm`/`section`/`teb`/`exception`
  (every MSVC program's start-up imports some: `GetModuleHandleW`, `QueryPerformanceCounter`,
  `IsProcessorFeaturePresent`, ...).

## Native macOS: what builds today (no Wine)
Checked with `cargo check --target x86_64-apple-darwin` (clang standing in for Apple's C
compiler) and `aarch64-apple-darwin`:
- Builds: `larp-core`, `larp-formats`, `larp-pe`, `larp-tracy`, `larp-pipeline`, `larp-shader`
  (the 47k-line shader translator) and now `larp-game` (it used `tracing` without depending
  on it off Windows; fixed). On aarch64 `blake3`'s C code needs Apple's SDK headers.
- Fails: `larp-loader` (5 errors: the TLS callback section is a PE section name, SEH-based
  console-instruction emulation, Windows path encoding), and `larp-hle`, `larp-gpu`, `larp`
  (the `windows` crate itself does not build off Windows).
- What a real port needs: a Metal back end for `larp-gpu` (117k lines of D3D12; Apple's Metal
  Shader Converter can turn larp-shader's DXIL into Metal IR, so the translator could stay),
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
- **Wine 9.0 or newer was required (no longer: see "Done (no CrossOver)").** The title's memory (`larp-hle` xmem) is reserved with
  `VirtualAlloc2` (`MEM_RESERVE_PLACEHOLDER`, address requirements) and its physical pages
  mapped with `MapViewOfFile3` (`MEM_REPLACE_PLACEHOLDER`), split and joined with
  `MEM_PRESERVE_PLACEHOLDER` / `MEM_COALESCE_PLACEHOLDERS`. Wine 9.0 and 10.0 have all of it.
  Wine 8.0 (CrossOver 23) has no placeholder support in `ntdll` and ignores extended
  parameters in `NtMapViewOfSectionEx`. Wine 7.7 (Whisky, Apple's first toolkit) ignores every
  extended parameter of `NtAllocateVirtualMemoryEx` and does not export `MapViewOfFile3` or
  `UnmapViewOfFile2` at all. Added then: the launcher stopped on a Wine before 9.0 and larp
  printed `host problem`; both are gone now that larp maps memory without placeholders there
  (the launcher still reads the version; larp still probes and prints a `host note`).
- **CPU under Rosetta.** No compile-time CPU flags (`.cargo/config.toml`, workflow); the one
  AVX2 routine in larp (`shadow.rs` `changed_runs_avx2`) is behind `is_x86_feature_detected!`.
  The title itself is built for Zen 2: larp now prints `host problem` at start when the CPU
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
- Launcher: `bash -n` and shellcheck (style warnings only). The Mac kit workflow (release
  build of `larp.exe`, the copy check tool, SDL3, the zipped kit with the launcher) passed on
  `main` at `7c9148d`, `04bf56c` and `7be4f5f`, and on PR 6's commits; a kit is about 12 MB.
- Re-checked on `main` at `7c9148d` (8 December): `cargo check --target x86_64-pc-windows-msvc
  --workspace --all-targets` passes with only the old warnings; `cargo clippy` findings in the
  files changed since PR 3 are all on lines from upstream commits.

- PR 5: `cargo check` of the workspace and of `larp-gpu --features diagnostics --tests`
  pass with only the old warnings; clippy adds nothing on the changed lines. The check tool
  builds for `x86_64-pc-windows-gnu` and checks for `-msvc`. It could not be run here: Wine
  9.0 installs in this container but aborts in its own loader (`free(): invalid pointer`)
  before any Windows code runs. Nothing of PR 5 has run under Wine yet.

- PR 6: `cargo check` of the workspace (all targets) and of `larp-gpu --features diagnostics
  --tests` pass with only the old warnings; clippy adds nothing on the changed lines. A scratch
  test on Linux runs `Arena::keep`'s own code with the mapping calls replaced by memory: copies
  16-byte aligned, a chunk filled exactly, the next one opened and the old one flushed, a thing
  bigger than a chunk in a chunk of its own (64 KiB multiple), nothing kept past the cap.
  `larp-shader` unit tests pass on Linux. Nothing of PR 6 has run under Wine or on a Mac,
  including the placeholder probe and the CPU line.

- No CrossOver work: `cargo check` of the workspace (all targets) and of `larp-gpu` /
  `larp-hle` with `diagnostics --tests` pass with only the old warnings; clippy is clean on
  the changed lines. A linked larp.exe's imports all resolve against upstream Wine 7.7's
  export lists (above). The `bcryptprimitives.dll` stand-in builds and exports `ProcessPrng`.
  Launcher dry runs pass. Nothing of it has run under Wine or on a Mac.

## Unverified assumptions
- No CrossOver work: that the toolkit's CrossOver 22.1.1 Wine exports what upstream 7.7 does
  (it is a patched fork; the check used upstream's lists); that D3DMetal 3.0's `d3d12.dll`
  works with larp the way CrossOver's does; that `FILE_MAP_WRITE` views and plain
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
- Shader clean-up passes (`LARP_SHADER_OPT`) already default to all passes.
- The CPU fast paths in `perf_flags.rs` already default on.
- Debug checks (`LARP_HEAP_CHECK`, `LARP_KEPT_CHECK`, `LARP_GPU_TIMING`, object names)
  already default off.
- Thread placement (`LARP_CORES`) binds only when the host reports different core classes.
  macOS ignores hard affinity, so it should have no effect there; check the log line.

## Next steps, by value
1. Download the latest Mac kit (the branch above for the free path).
2. On the Mac (free toolkit, or CrossOver 24+ with `--crossover`): `Start on Mac.command --check-copies` (all PASS expected; the timing line says
   what Wine's own copy costs there), then the first run: read the `host device:` lines
   (adapter, barriers, mesh shaders, wave lanes), the once-a-minute copy line, and the memory
   line's `translations ... MB (... MB of them pages of the run's code file)`.
3. If D3DMetal lacks the enhanced-barrier interfaces: a legacy `ResourceBarrier` fallback in
   `crates/larp-gpu/src/barriers.rs` (layouts map to states; buffers need state tracking).
4. Compact always-on FPS counter (was started then dropped): reuse the sampler in
   `crates/larp-gpu/src/overlay/perf.rs`, which already computes 1% / 0.1% lows.
5. No-visual-cost frame ideas still open: fewer render-pass splits on Apple's tile GPU
   (barriers between draws break Metal render encoders), and dropping `MTL_HUD_ENABLED`
   and `LARP_PERF_OVERLAY` once measuring is done.
