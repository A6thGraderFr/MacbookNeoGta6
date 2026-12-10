# Running natively on macOS (no Wine): plan and state

Mac-Loader runs the title's own x86-64 machine code inside its process. That process used to be
a Windows program under Wine (the Wine road, now retired). The native port removes Wine:
Mac-Loader is an x86-64 macOS program (Rosetta runs it on Apple silicon) that provides the
Windows platform the title's code expects by itself, on POSIX.

**State (10 December 2026): Mac-Loader itself builds as a macOS program.** Every crate builds
for `x86_64-apple-darwin`, and the loader's own Windows calls (176 symbols) are answered by
`crates/mac-loader-win32`: 74 forwarded to `mac-loader-native` through a thunk that moves the
arguments from the C convention to Windows', 62 stand-ins that return each function's failure,
and 40 written for macOS (`ReadProcessMemory` over `mach_vm_read_overwrite`, the keyboard, the
game window over AppKit with a `CAMetalLayer`, and the GPU's front door). `mac-loader run` maps
a program and binds every import with no Wine, on Linux and on an Apple silicon Mac (CI,
`c9f9c7d`: linked as a Mach-O x86-64 executable, run under Rosetta); all 460 tests of the
workspace pass in the native build on Linux. There is no game picture yet: Mac-Loader is
writing the Metal backend (Direct3D 12 and DXGI over Metal, under the GPU layer,
`crates/mac-loader-metal`) in six steps:

| Step | What | State |
|---|---|---|
| 1 | The game window | ✅ Done, seen on a Mac |
| 2 | The device and the screen (device, queues, fences, a swap chain over the window, a frame cleared and shown) | ✅ Written; ⏳ first run on a Mac's GPU to come |
| 3 | Memory (buffers, textures, heaps, descriptors, samplers, root signatures, copies) | ✅ Written; ⏳ first run on a Mac's GPU to come |
| **4** | **Shaders** (Metal Shader Converter, pipeline states) | 👉 **Next** |
| 5 | Command lists (draws, dispatches, barriers, queries) | ⬜ |
| 6 | Mesh shaders, ray tracing, frame pacing | ⬜ |

The backend is installed at start-up on a Mac; the Mac CI job runs its GPU tests and a frame
cleared and shown. How it works and what was checked: `HANDOFF.md`, "This round: Mac-Loader
itself, as a macOS program", "The game window on macOS" and "The Metal backend: the plan".

**State of the runtime (9 December 2026): the bottom layers, the title's C runtime and the Windows API
(`kernel32`) exist and are tested; Windows programs run natively; the game does not yet.**
They are built and tested on Linux x86-64, which shares the code (only the `gs` set-up and the
signal-context layout differ), and **CI runs the same tests on an Apple silicon Mac, as an
x86-64 program under Rosetta**. The first CI runs found three platform differences, all fixed:
macOS' `shm_open` refuses `O_CLOEXEC`; macOS will not map a shared-memory object
copy-on-write (those views are now private copies); and Rust gives each thread an 8 KiB signal
stack on most x86-64 Linux machines, which a debug build's fault handler overflows (threads
that can fault now get 128 KiB of their own). **The 42 tests of those layers pass on both.**
The C runtime (24 tests), running whole programs (5) and `kernel32` (25, and a 26th on the Mac
only) bring the total to **96 on Linux and 97 on the Mac**, all passing on Linux in debug and
release. The previous round (87 tests) passed on its first Mac run (`3e1e9bf`), single-threaded
and in parallel, with `hello.exe` and `winapi.exe` printing there exactly what they print on
Linux. This round's first Mac run (`11a5a6b`, on the third try: twice GitHub had no Apple
silicon runner free) passed 90 of its 91 library tests, every new part included. The one
failure was the test's own expectation: macOS gave the thread exactly the QoS class each
priority asks for, and the test expected the wrong one after background mode (fixed in
`c50fb30`). A full run of the latest commit waits for a runner.

**New this round:** the rest of the Windows API a game's start-up and worker threads lean on:
alertable waits and APCs, waitable timers and timer queues, the thread pool (work, waits,
timers, I/O, cleanup groups), I/O completion ports, file mappings through `kernel32`, resources
(`FindResource` and friends, with Windows' language fallback), **loading DLL files from disk**
(imports, `DllMain`, reference counts, thread notifications, TLS) and `_beginthreadex`. And
tuning for the MacBook Neo: Windows thread priorities become macOS QoS classes (so the title's
render and audio threads land on the two performance cores and its background work on the four
efficiency cores), SRW locks spin briefly before they sleep, a waiter is woken only when what it
waits on changes, and the crate is built with one code-generation unit in release.

In numbers: **1,397 Windows functions** (836 in the C runtime, 561 in `kernel32`), about 25,900
lines of Rust.

## What is done: `crates/mac-loader-native`

| Layer | File | What it gives | Tests |
|---|---|---|---|
| Virtual memory | `src/vm.rs` | `VirtualAlloc`/`VirtualFree`/`VirtualProtect`/`VirtualQuery` semantics over `mmap`/`mprotect`: 64 KiB reservations, commit/decommit (decommitted pages read back as zeros), per-page protections, guard pages, write watching (`GetWriteWatch`, `ResetWriteWatch`), placeholders (split, coalesce, replace), `MEM_RESET`, address-range requirements; NTSTATUS and Win32 error codes | 13 |
| Sections | `src/section.rs` | `CreateFileMapping`/`MapViewOfFile3`/`UnmapViewOfFile2`: pagefile-backed sections (`memfd_create` on Linux, unlinked `shm_open` on macOS) or file-backed ones; views anywhere, at an address, or in place of a placeholder (one `mmap(MAP_FIXED)`), copy-on-write views (on macOS a pagefile-backed section's are private copies), unmapping back to a placeholder. This is the shape of `xmem`'s physical memory | 9 |
| Image mapper | `src/image.rs` | maps a PE32+ exe/DLL: preferred base or anywhere, sections copied, base relocations, every import bound through a callback (delay imports too), section protections, exports, the TLS template, function-table registration (`RtlLookupFunctionEntry`, `RtlPcToFileHeader`) | 8 |
| Threads | `src/teb.rs` | TEB and PEB, `gs` set up so the title finds them (Linux: `arch_prctl(ARCH_SET_GS)`; macOS: the two TSD slots Apple reserves for Windows code, which sit at `gs:[0x30]` and `gs:[0x58]`, as Wine does), static TLS per thread (the exe takes index 0 as on Windows), TLS callbacks on thread start/end, `TlsAlloc`/`TlsGetValue`/`TlsSetValue` with expansion slots, `GetLastError`, title threads | 2 |
| Process start | `src/process.rs` | starts a title as Windows starts a process: maps the exe, makes the PEB, gives its static TLS index 0, installs the fault handlers, maps `KUSER_SHARED_DATA`, then runs the TLS callbacks with `DLL_PROCESS_ATTACH` and the entry point on a thread with the stack the exe reserves | 1 |
| Shared user data | `src/shared.rs` | `KUSER_SHARED_DATA` at `0x7ffe0000` (time, tick count, OS version, processor features), read-only to the title, its clocks refreshed every millisecond through a second, writable view of the same page | (in the above) |
| Exceptions | `src/exception.rs`, `src/exception/` | signals to Windows exceptions: access violations (read/write/execute, guard pages), illegal and privileged instructions, divide by zero and float faults, breakpoints; vectored handlers; the title's `__try`/`__except`/`__finally` through its unwind tables (`RtlVirtualUnwind` with epilogs and chained entries, `__C_specific_handler`, `RtlUnwindEx`, `RtlUnwind`, `_local_unwind`); `RaiseException`; `RtlCaptureContext`/`RtlRestoreContext`; `setjmp`/`longjmp` (a `longjmp` unwinds to the `setjmp` frame, running the `__finally` blocks between, as on Windows); the unhandled-exception filter and a crash report | 9 |
| C runtime | `src/crt.rs`, `src/crt/` | the title's `ucrtbase`/`api-ms-win-crt-*` imports and the C parts of `vcruntime140`: 836 functions (see "The C runtime" below) | 24 |
| Windows API | `src/kernel32.rs`, `src/kernel32/` | `kernel32`, `kernelbase`, `ntdll` and the `api-ms-win-core-*` sets: threads (with QoS), locks, waits and APCs, timers, the thread pool, completion ports, TLS and FLS, virtual memory, heaps and file mappings, files and the console, clocks and the calendar, system information, modules and DLLs from disk, resources, code pages and strings: 561 functions (see "The Windows API" below) | 26 (25 off a Mac) |

The test exe is `tests/fixtures/title.c`, built freestanding by `tests/fixtures/build.sh` (clang,
lld-link, llvm-dlltool; no Windows SDK) and checked in as `title.exe`. It has imports,
relocations, static TLS with a callback, exports and SEH, and the tests run its code: it calls
back into Rust with the Windows x64 convention, its `__except` catches a real segfault, a
raised exception runs its `__finally` then its `__except`, and each thread sees its own TLS.
It imports C runtime functions from `vcruntime140.dll` and four `api-ms-win-crt-*` DLLs as an
MSVC-built title does, and calls them: its own variadic `snprintf` wrapper over
`__stdio_common_vsprintf`, `qsort` with its own comparator, the heap and string functions, and
a `longjmp` from three frames down that runs the three `__finally` blocks on its way.

**A whole Windows program runs natively.** `tests/fixtures/hello.c`, built by the same script as
`hello.exe`, is a console program that imports only the C runtime and starts the way an
MSVC-built one does (`_configure_narrow_argv`, `__p___argc`/`__p___argv`, then
`exit(main(...))`). The `run` example loads it with `process::load`, binds its imports with
`crt::bind`, runs it with `Title::run` and exits with its exit code; it prints its arguments, a
`qsort`, heap strings, `printf` formats, Windows' `rand`, the time and `HOME`, catches a
null-pointer write in its own `__except`, and says goodbye from an `atexit` function:

```bash
cargo run -p mac-loader-native --example run -- crates/mac-loader-native/tests/fixtures/hello.exe
```

**A program that uses the Windows API runs natively too.** `tests/fixtures/winapi.c`, built as
`winapi.exe`, imports 64 functions from `kernel32.dll` (and a few from the C runtime) and checks
them from its own code: four threads incrementing under a critical section (40000, none lost),
a producer and a consumer on an SRW lock and a condition variable, events, semaphores and
`InitOnce`, TLS and a fiber-local-storage callback at a thread's exit, `VirtualAlloc` with a
read-only page faulting into its own `__except`, heaps, a file written, read at an offset, found
and deleted, its own module and `GetProcAddress`, UTF-8 and UTF-16, the clock and `Sleep`, and an
exit through `ExitProcess`:

```bash
cargo run -p mac-loader-native --example run -- crates/mac-loader-native/tests/fixtures/winapi.exe
```

**A program that brings its own DLLs runs natively.** `tests/fixtures/everything.c`, built as
`everything.exe` with `plugin.dll`, `extra.dll` and `refuse.dll` beside it (and resource scripts
compiled in), checks the rest of the Windows API from its own code in 17 lines: an imported DLL
whose `DllMain` hears of the process and of a thread starting and ending; `LoadLibrary`,
`GetProcAddress` and `FreeLibrary` of a DLL that imports the first (which stays loaded); a DLL
whose `DllMain` refuses (error 1114); resources by name, by number and by language (German,
and French missing: 1815), and from a DLL loaded as a data file; a waitable timer with an APC
and a periodic one; `QueueUserAPC` into a waiting thread; 100 packets through a completion port,
and a file read whose completion arrives there; `ReadFileEx`; the thread pool's work, waits and
timers; two views of one mapping sharing memory; `_beginthreadex` and `_beginthread`; and
thread priorities:

```bash
cargo run -p mac-loader-native --example run -- crates/mac-loader-native/tests/fixtures/everything.exe
```

`tests/run_example.rs` runs the three programs that way and checks every output line and the
exit codes, and CI runs all three on Linux and on the Mac. A program that imports anything
mac-loader-native does not provide (`user32.dll`, say) is refused with the list of what is missing.

Run the tests (Linux x86-64):

```bash
cargo test -p mac-loader-native
```

CI (`.github/workflows/native.yml`) runs them on Linux, and as an x86-64 macOS program under
Rosetta on an Apple silicon runner: the first run of this code on a Mac.

Check the macOS build from Linux (clang stands in for Apple's compiler):

```bash
CC_x86_64_apple_darwin=clang cargo clippy --target x86_64-apple-darwin -p mac-loader-native --all-targets
```

## How it works, and why

- **The title's code runs as it is.** Xbox Series executables are x86-64 PE32+ images; Rosetta
  runs x86-64 code in an x86-64 macOS process. Mac-Loader is that process (so Mac-Loader is built for
  `x86_64-apple-darwin`, not arm64). Functions the title calls are Rust `extern "win64"`
  functions: the Windows x64 calling convention, whatever the platform's own.
- **Memory follows Windows rules in a table** (`vm`), and each operation becomes `mmap` or
  `mprotect` on the ranges it changes. A fixed reservation asks the kernel for exactly its
  range and fails rather than take another.
- **No patching of the title for TLS.** On Windows Mac-Loader maps the exe as a DLL, which gets a TLS
  index other than 0, so `mac-loader-loader` rewrites the title's `gs:[0x58]` loads. Mapped natively
  as what it is, the exe takes index 0 and its code is right unchanged.
- **Exceptions are dispatched on the faulting thread, outside the signal handler.** The handler
  settles write-watch faults on the spot (they are Mac-Loader's hottest path), and for anything else
  writes a `CONTEXT` and an `EXCEPTION_RECORD` below the thread's red zone and returns into a
  trampoline. Vectored handlers, filters and `__finally` blocks then run as ordinary code, with
  no async-signal-safety limits, and resuming is `RtlRestoreContext`, which jumps through words
  written below the red zone so interrupted Mac-Loader code keeps its own.
- **The frame walk covers the title's frames only.** Mac-Loader's own Rust code has DWARF unwind
  information, not Windows tables, so a walk that reaches it stops. The title raises
  exceptions by calling `RaiseException`, which `mac-loader-native` implements as a stub that saves
  the title's frame before anything of Mac-Loader's runs.

## The C runtime (`crt`)

On Windows a title's C runtime imports bind to the host's `ucrtbase.dll` (directly, or through
the `api-ms-win-crt-*` API sets) and `vcruntime140.dll`. Natively nothing provides them, so
`crt` does, in Rust. The other option, mapping Wine's PE build of `ucrtbase` and giving it the
`ntdll` and `kernel32` it imports, would have needed a sizeable `ntdll` first; the C library
itself was the smaller job.

- **Binding:** `crt::bind(dll, symbol)` answers for any of the runtime's DLL names (`ucrtbase`,
  `api-ms-win-crt-*`, `vcruntime140*`, `msvcrt`) by function name, so it does not matter which
  API set a title imports a function from. `crt::names()` lists the 836 names. The `_l` locale
  variants are the plain functions (a Windows x64 callee may ignore a trailing argument).
- **Where Windows and POSIX differ, Windows wins:** `long` is 32 bits and `wchar_t` UTF-16;
  `errno` values are Windows' (`_errno`, with host errors translated); the `printf` engine reads
  Windows `va_list`s, knows `%I64d`, `%ls`/`%S`/`%hs`, Windows' `%p`, `%a` with 13 digits and the
  UCRT's `inf`/`nan`/`-nan(ind)`, and follows each entry point's truncation rules (C99
  `snprintf`, `_snprintf`, `_s` functions); `stat` and `tm` have Windows' layouts; `rand` is
  Windows' generator, so a seeded title gets the numbers it gets on Windows; the
  floating-point control word (`_controlfp_s`, `fenv.h`) is mapped onto MXCSR.
- **What is in it:** start-up (`_initterm(_e)`, `argv`, `environ`, onexit tables, `atexit`,
  `exit`), the heap (with `_aligned_*`), strings and characters (narrow, wide, `_s` versions),
  UTF-8 multibyte conversion, number parsing and printing, `printf`/`scanf` on strings,
  `printf` to streams, `FILE` streams and low-level `_open`/`_read`, `_stat64`, directories and
  `_findfirst64`, paths (`_splitpath_s`, `_fullpath`), time (`_localtime64_s`, `strftime`,
  `_timespec64_get`), math (libm plus Windows' own `_dclass`, `_fpclass`, 32-bit `lround`),
  `qsort`/`bsearch`, `signal`/`raise`, `setlocale` and friends, and from `vcruntime140`:
  `__C_specific_handler`, `_setjmp`/`longjmp`, `_purecall`, the `std::exception` and
  `type_info` helpers. Threads: `_beginthreadex`/`_beginthread` over `kernel32`'s
  `CreateThread` (the handle of a `_beginthread` thread closes itself when the thread ends, as
  on Windows), `_endthreadex`/`_endthread`.
- **Mac-Loader's hooks:** `crt::set_path_mapper` turns the title's paths into host paths (by default
  only `\` becomes `/`; Mac-Loader must map drive letters and the title's mount names),
  `crt::set_command_line` sets `argv` (by default `title.exe`), and `crt::set_exit_handler`
  says what `exit` and `abort` end with (by default the host process exits).
- **Not in it yet:** C++ exception handling (`_CxxThrowException`, `__CxxFrameHandler3/4`),
  RTTI casts (`__RTDynamicCast`), the C++ library (`msvcp140.dll`), `fscanf` and `scanf` on streams,
  `_get_osfhandle`/`_open_osfhandle`, `_spawn*`/`_exec*`/`_popen`. A title that imports one of
  these fails to bind it, by name, at load; the real title's import list decides which come
  next.

## The Windows API (`kernel32`)

Every real Windows program imports `kernel32.dll`, if only for its start-up
(`GetModuleHandleW`, `QueryPerformanceCounter`, `IsProcessorFeaturePresent`). `kernel32`
provides 561 names, 503 functions and 58 of ntdll's names (`Rtl*`, `Nt*` and the like) for the same
ones, over `vm`, `section`, `image`, `teb`, `exception` and the host's threads and files.

- **Binding:** `kernel32::bind(dll, symbol)` answers for `kernel32`, `kernelbase`, `ntdll` and
  every `api-ms-win-core-*` set by function name; `mac_loader_native::bind` tries the C runtime first,
  then `kernel32`, so the `run` example and Mac-Loader bind any import with one call.
  `kernel32::names()` lists the names.
- **Locks are the program's own bytes.** Critical sections keep Windows' layout (`LockCount`,
  `RecursionCount`, `OwningThread`), an SRW lock is one word, a condition variable a counter,
  `InitOnce` a state word. Threads that must wait park on the lock's address (`park.rs`: 128
  stripes, fences so a wake between the check and the sleep is not lost). Nothing is allocated,
  so a lock the program zero-fills or copies works as on Windows. `WaitOnAddress` and the
  SList functions use the same parking. An SRW lock that is taken spins up to 1,024 rounds
  before it parks (only when there is more than one core): a lock held for a few hundred
  nanoseconds is then never a trip through the kernel.
- **Waitable objects** (events, semaphores, mutexes, threads, waitable timers, completion
  ports) are checked and taken under one wait lock, so `WaitForMultipleObjects` with `bWaitAll`
  takes all of them or none. Each waiting thread sleeps on its own condition variable and is
  listed under the objects it waits on, so setting an event wakes that event's waiters only.
  A mutex whose owner thread ends without releasing it is abandoned: it is freed, its waiters
  wake, and the next wait to take it returns `WAIT_ABANDONED_0` plus its index, as on Windows.
  Handles count in fours from `0x1000`; `-1` and `-2` are the current process and thread.
- **APCs and alertable waits:** each thread has an APC queue. `QueueUserAPC`, a waitable timer's
  completion routine and `ReadFileEx`/`WriteFileEx` completions queue there; an alertable wait
  (`SleepEx`, `WaitForSingleObjectEx`, `WaitForMultipleObjectsEx`, `SignalObjectAndWait`, and
  `GetQueuedCompletionStatusEx`) runs them on that thread and returns `WAIT_IO_COMPLETION`.
- **Timers:** one service thread ("Mac-Loader timers", at a raised priority) keeps every due time
  in order and sleeps until the first. Waitable timers (one-shot or periodic, manual or
  auto-reset, with completion routines; due times absolute or relative, in 100 ns units),
  timer queues (`CreateTimerQueueTimer`, with deletion that can wait for running callbacks or
  signal an event once they are done) and the thread pool's timers all use it. Periodic
  timers are scheduled from their due time, not from when the callback ran, so they do not
  drift.
- **The thread pool:** `TrySubmitThreadpoolCallback`, work items, waits, timers and I/O
  (`CreateThreadpoolWork`/`Wait`/`Timer`/`Io`, `Submit`, `Set`, `WaitFor...Callbacks` with
  cancel), callback environments, cleanup groups, the `...WhenCallbackReturns` calls,
  `CallbackMayRunLong`, and the old `QueueUserWorkItem`/`RegisterWaitForSingleObject`. Workers
  are real Windows threads (a TEB, `DLL_THREAD_ATTACH`) that stay for the process: one is
  added when work arrives and none is idle, up to one per core, and past that a watchdog on the
  timer service adds one whenever work has waited with every worker busy (so callbacks that
  block cannot stall the pool). Pool waits run on
  "title wait" threads at a raised priority.
- **Completion ports:** `CreateIoCompletionPort` (new ports, and binding file handles with a
  key), `PostQueuedCompletionStatus`, `GetQueuedCompletionStatus(Ex)` (many packets at once,
  alertable), and the thread-pool I/O objects over the same plumbing. A successful overlapped
  `ReadFile`/`WriteFile` on a bound file posts its packet, except when the OVERLAPPED's event
  has its low bit set or `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS` is on, as on Windows. Closing a
  port wakes its waiters with error 735.
- **Threads:** `CreateThread` (suspended or not; stacks of at least 1 MiB) starts a host thread
  that adopts a Windows-style id (`teb`: multiples of 4 from `0x100`), sets up its TEB, runs the
  program's TLS callbacks with `DLL_THREAD_ATTACH`, runs the start routine, then the
  fiber-local-storage callbacks and `DLL_THREAD_DETACH`. `ExitThread` returns to a point saved
  when the thread started, past the program's frames, without unwinding them, as Windows does.
  The entry point runs the same way, so `ExitThread` and `ExitProcess` work on the main thread.
- **Memory:** `VirtualAlloc`/`VirtualAlloc2` (address requirements too), `VirtualProtect`,
  `VirtualQuery`, write watching, all over `vm`; heaps over `malloc` (private heaps free all
  their blocks when destroyed); `LocalAlloc`/`GlobalAlloc` and ntdll's heap names as aliases.
- **File mappings:** `CreateFileMapping` (every variant: W, A, `FromApp`, `2`, `Numa`),
  `OpenFileMapping`, `MapViewOfFile` (and `Ex`, `ExNuma`, `FromApp`, `3`, `Numa2`),
  `UnmapViewOfFile(Ex/2)` and `FlushViewOfFile`, over `section`: pagefile-backed or file-backed,
  named within the process, read-only, read-write and copy-on-write views. Offsets must be
  multiples of 64 KiB (error 1132) and an empty file cannot be mapped (1006), as on Windows;
  `FILE_MAP_ALL_ACCESS` includes the copy bit and still means read-write.
- **Files:** `CreateFile` (all dispositions, folders with `FILE_FLAG_BACKUP_SEMANTICS`, delete on
  close), `ReadFile`/`WriteFile` with OVERLAPPED offsets and events (completed at once),
  sizes, pointers, times, attributes, `ReadFileEx`/`WriteFileEx` (their completion routine
  runs as an APC), completion ports (above), `GetFileInformationByHandle(Ex)`, folders,
  `FindFirstFile` with Windows' wildcards, moving and copying, the current folder, temp files,
  disk and volume queries, and the console (`WriteConsoleW`, code page 65001). Paths go through
  the C runtime's path mapper, so Mac-Loader maps the title's paths in one place.
- **System:** `QueryPerformanceCounter` at 10 MHz, file times and the calendar (from 1601),
  local time and the time zone, `GetSystemInfo`, memory status, processor features as the CPU
  (Rosetta's, on a Mac) reports them, logical processor information, the version (10.0.19041),
  the environment (shared with the C runtime's), `ExitProcess`, last errors, vectored handlers,
  `SetUnhandledExceptionFilter`, `RtlVirtualUnwind` and friends, `EncodePointer`, and
  `OutputDebugString` into Mac-Loader's log.
- **Modules:** system and C runtime DLLs are pretend modules, a read-only page each with a valid
  `MZ`/PE header, for programs that check it; `GetProcAddress` on them uses the Rust tables, on
  the program's own image and its DLLs their real export tables (ordinals and forwarders too).
- **DLLs from disk:** a DLL the program imports, or asks for with `LoadLibrary(Ex)`, is mapped
  from the program's folder, then the folders `SetDllDirectory`/`AddDllDirectory` add, then the
  current folder (names compared without case, as Windows' file system does). Its own imports
  bind to the C runtime and `kernel32` first, then to other DLLs, loaded the same way. Its
  static TLS gets the next index, and `DllMain` runs with `DLL_PROCESS_ATTACH` once everything
  it imports is attached (with a non-null `reserved` argument for a DLL loaded at start-up, as
  on Windows), and is told of every thread starting and ending unless it calls
  `DisableThreadLibraryCalls`. A refusing `DllMain` makes `LoadLibrary` fail with 1114, a missing
  file with 126, a missing export with 127. Reference counts follow Windows: `FreeLibrary`
  detaches and unmaps a DLL at its last reference, and lets go of the DLLs it imported.
  `LOAD_LIBRARY_AS_DATAFILE` and `..._AS_IMAGE_RESOURCE` map a DLL for its resources only (the
  handle's low bits are 1 or 2), `FreeLibraryAndExitThread` is there, and a recursive loader
  lock lets a `DllMain` load another DLL.
- **Resources:** `FindResource(Ex)` (names, numbers, `#123` strings, any type), `LoadResource`,
  `LockResource`, `SizeofResource`, in the program, its DLLs and data-file DLLs. Languages fall
  back as Wine does it: a specific language to its primary language, then neutral; a request for
  no particular language to neutral, then en-US (Mac-Loader's user language), English, then whichever
  the resource has first.
- **Thread priorities on a Mac:** `SetThreadPriority` gives the thread the macOS QoS class that
  matches: `THREAD_PRIORITY_HIGHEST` and above become user-interactive, normal and above-normal
  user-initiated, below-normal utility, lowest, idle and `THREAD_MODE_BACKGROUND_BEGIN`
  background. macOS schedules by QoS, so the title's high-priority threads go to the
  performance cores and its background work to the efficiency cores. On Linux the same calls set
  nice values.
- **Text:** UTF-8 (the program's ANSI and OEM code page is 65001), Windows-1252, Latin-1 and
  ASCII in `MultiByteToWideChar`/`WideCharToMultiByte` (strict flags too), `lstr*`,
  `CompareString*` (ordinal exactly, linguistic approximately), `LCMapString`, en-US locale
  queries, and `FormatMessage` (inserts, allocated buffers, common system messages).
- **Not in it yet:** truly asynchronous file I/O (an overlapped read completes before the call
  returns; its packet or APC is delivered as Windows would), processes and pipes,
  `DeviceIoControl`, file locks, directory change notifications, system DLLs loaded from disk
  (they are always the pretend modules), and `GetThreadContext`. As with the C runtime, a
  program that imports one is refused at load with the names.

## What is left, in order

1. ✅ **Bind the real title's imports to Mac-Loader's runtime** and start it with `process::load` and
   `Title::run`. Done for programs that import the C runtime and `kernel32`, and for programs
   that bring their own DLLs (see `hello.exe`, `winapi.exe` and `everything.exe`). What
   remains is item 2 (the title's console imports are Mac-Loader's own HLE modules), and whatever
   of the "not in it yet" lists of the C runtime and `kernel32` the title imports.
2. ✅ **`mac-loader-hle` and `mac-loader-gpu` off Windows: done differently (10 December).**
   Instead of rewriting their Windows calls, the `windows` crate is vendored so it builds for
   macOS, and `mac-loader-win32` answers the calls with `mac-loader-native`'s functions; the
   GPU's Direct3D calls are stand-ins for now. Audio still needs a macOS implementation. The
   original plan, kept for reference: both use the `windows` crate throughout
   (167k lines together), which does not build for macOS. The memory, section, thread and
   exception calls map onto `mac-loader-native` one for one: `xmem` onto `vm` and `section`, the
   vectored handlers onto `exception::add_vectored_handler`. Files, events, waits and threads can
   use the code `kernel32` now has, and so can timers (its timer service) and worker threads
   (its thread pool); audio needs a macOS implementation.
3. 🚧 **Graphics: the Metal backend, under way (steps 1 to 3 of 6 written, step 4 next).**
   Instead of rewriting the D3D12 back end (`mac-loader-gpu`, 117k lines) against Metal,
   `crates/mac-loader-metal` gives it a Direct3D 12 and DXGI made of Metal, under it: the game
   window, the device and the screen, and memory are written; shaders (step 4) come next.
   `mac-loader-shader` already builds for macOS, and Apple's Metal Shader Converter turns its
   DXIL into Metal IR. This is the largest item by far; see the table at the top.
4. ✅ **`KUSER_SHARED_DATA` and low memory on macOS** (done in `shared`, and for the
   `mac-loader` binary at `a0ec62e`): `0x7ffe0000` is inside the 4 GiB `__PAGEZERO` a macOS
   binary gets by default, so Mac-Loader's binary is linked with one page of page zero. It
   matters beyond this page too: `xmem` reserves a 512 MiB cushion below 4 GiB for the title's
   32-bit allocations, which the Mac CI job has seen reserved there. Mapping the shared page
   for the title through `mac-loader run` is still to do.
5. **The console-instruction loop.** Rosetta has no `clzero` (nor SSE4a's `extrq`/`insertq`):
   each one costs a signal and a dispatch, and the title zeroes memory with a `clzero` loop all
   through a frame. `mac-loader-loader`'s emulation already does a whole loop per exception;
   rewriting those loops at load time (the loader has the detour machinery) would remove the
   signals altogether.

## Caveats known now

- **Write watching and system calls:** a write-watched page is mapped read-only until written.
  A system call writing into it (`read` into a watched buffer) fails with `EFAULT` instead of
  faulting. Wine has the same problem; callers that read files into watched memory must touch
  the pages first, or the watch must be lifted around the call.
- **Locks in the signal handler:** the handler takes the memory table's lock to settle a
  write-watch fault. A fault while the same thread holds that lock would deadlock; nothing in
  `vm` touches title memory while holding it.
- **Copy-on-write views of pagefile-backed sections on macOS** are copies made when mapped:
  pages the view has not written do not follow later writes to the section, as on Windows they
  would. `xmem` maps its views shared, so this should not matter.
- **Signal stacks:** threads that run title code (or install the handlers) get a 128 KiB
  signal stack; a thread that faults into the handler without one has Rust's (8 KiB on Linux,
  128 KiB on macOS).
- **Stack overflows** go to the handler that was there before (Rust's, which reports them);
  Windows' `STATUS_STACK_OVERFLOW` is not raised.
- **The C runtime's locale is the C locale**, whatever `setlocale` is asked for, and its
  multibyte code page is UTF-8 (65001): case-insensitive comparisons fold ASCII only, as
  Windows' C locale does.
- **The C runtime's text mode** turns `\r\n` into `\n` when reading; writing does not add
  `\r` (files the title writes on the Mac stay Unix-style, which it reads back the same).
- **The C runtime's invalid-parameter default** is a warning and `EINVAL`, where Windows'
  ends the process; a title's own `_set_invalid_parameter_handler` handler is called as on
  Windows. `signal` handlers run for `raise` and for exceptions the start-up filter
  (`_seh_filter_exe`) sees, not for host signals such as Ctrl-C. `system` has no command
  processor.
- **`kernel32`'s threads:** `SuspendThread` on a running thread only counts (POSIX cannot stop
  another thread from outside without signals; it logs a warning), `TerminateThread` fails,
  `GetThreadContext` is not there.
- **`kernel32`'s waits** all share one lock (each waiter has its own condition variable, and
  only an object's own waiters are woken). If the title waits very often from many threads the
  lock is the place to split up next.
- **QoS is the thread's own to set on macOS:** a thread can only change its own QoS class, so
  `SetThreadPriority` on another thread records the priority and that thread applies it when it
  next enters a wait or sleep; on its own thread it applies at once.
- **The thread pool's limits** (`SetThreadpoolThreadMaximum`/`Minimum`) are accepted and not
  enforced; the pool sizes itself by the work waiting.
- **`kernel32`'s files:** share modes are accepted and not enforced, overlapped I/O completes
  before the call returns (its completion packet, event or APC then follows as on Windows), and
  named objects are named within the process only.
- **Generated code:** `RtlAddFunctionTable` and `RtlInstallFunctionTableCallback` accept the
  tables and ignore them, so an exception inside code the program generates cannot be unwound.
- **Rosetta** must deliver the signal contexts and the `gs` TSD slots as an x86-64 Mac does;
  Wine depends on the same, so this is expected, but unverified here. Rosetta on macOS 15 and
  later runs AVX and AVX2, which the title uses.
