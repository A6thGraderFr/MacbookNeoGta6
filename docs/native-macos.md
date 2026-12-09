# Running natively on macOS (no Wine): plan and state

larp runs the title's own x86-64 machine code inside its process. On a Mac today that process
is a Windows program under Wine (the free Game Porting Toolkit build, or CrossOver), and
Rosetta runs the x86-64 code. The native port removes Wine: larp becomes an x86-64 macOS
program (Rosetta still runs it on Apple silicon) that provides the Windows platform the
title's code expects by itself, on POSIX.

**State (9 December 2026): the bottom layers, the title's C runtime and the Windows API
(`kernel32`) exist and are tested; Windows programs run natively; the game does not yet.**
They are built and tested on Linux x86-64, which shares the code (only the `gs` set-up and the
signal-context layout differ), and **CI runs the same tests on an Apple silicon Mac, as an
x86-64 program under Rosetta**. The first CI runs found three platform differences, all fixed:
macOS' `shm_open` refuses `O_CLOEXEC`; macOS will not map a shared-memory object
copy-on-write (those views are now private copies); and Rust gives each thread an 8 KiB signal
stack on most x86-64 Linux machines, which a debug build's fault handler overflows (threads
that can fault now get 128 KiB of their own). **The 42 tests of those layers pass on both.**
The C runtime (24 tests), running whole programs (4) and `kernel32` (17) bring the total to 87,
all passing on Linux in debug and release, **and on the Mac**: after two pushes for which GitHub
had no Apple silicon runner free, the C runtime and `kernel32` passed on their first Mac run
(`3e1e9bf`), single-threaded and in parallel, and `hello.exe` and `winapi.exe` printed there
exactly what they print on Linux.

In numbers: **1,300 Windows functions** (832 in the C runtime, 468 in `kernel32`), about 22,000
lines of Rust.

## What is done: `crates/larp-native`

| Layer | File | What it gives | Tests |
|---|---|---|---|
| Virtual memory | `src/vm.rs` | `VirtualAlloc`/`VirtualFree`/`VirtualProtect`/`VirtualQuery` semantics over `mmap`/`mprotect`: 64 KiB reservations, commit/decommit (decommitted pages read back as zeros), per-page protections, guard pages, write watching (`GetWriteWatch`, `ResetWriteWatch`), placeholders (split, coalesce, replace), `MEM_RESET`, address-range requirements; NTSTATUS and Win32 error codes | 13 |
| Sections | `src/section.rs` | `CreateFileMapping`/`MapViewOfFile3`/`UnmapViewOfFile2`: pagefile-backed sections (`memfd_create` on Linux, unlinked `shm_open` on macOS) or file-backed ones; views anywhere, at an address, or in place of a placeholder (one `mmap(MAP_FIXED)`), copy-on-write views (on macOS a pagefile-backed section's are private copies), unmapping back to a placeholder. This is the shape of `xmem`'s physical memory | 9 |
| Image mapper | `src/image.rs` | maps a PE32+ exe/DLL: preferred base or anywhere, sections copied, base relocations, every import bound through a callback (delay imports too), section protections, exports, the TLS template, function-table registration (`RtlLookupFunctionEntry`, `RtlPcToFileHeader`) | 8 |
| Threads | `src/teb.rs` | TEB and PEB, `gs` set up so the title finds them (Linux: `arch_prctl(ARCH_SET_GS)`; macOS: the two TSD slots Apple reserves for Windows code, which sit at `gs:[0x30]` and `gs:[0x58]`, as Wine does), static TLS per thread (the exe takes index 0 as on Windows), TLS callbacks on thread start/end, `TlsAlloc`/`TlsGetValue`/`TlsSetValue` with expansion slots, `GetLastError`, title threads | 2 |
| Process start | `src/process.rs` | starts a title as Windows starts a process: maps the exe, makes the PEB, gives its static TLS index 0, installs the fault handlers, maps `KUSER_SHARED_DATA`, then runs the TLS callbacks with `DLL_PROCESS_ATTACH` and the entry point on a thread with the stack the exe reserves | 1 |
| Shared user data | `src/shared.rs` | `KUSER_SHARED_DATA` at `0x7ffe0000` (time, tick count, OS version, processor features), read-only to the title, its clocks refreshed every millisecond through a second, writable view of the same page | (in the above) |
| Exceptions | `src/exception.rs`, `src/exception/` | signals to Windows exceptions: access violations (read/write/execute, guard pages), illegal and privileged instructions, divide by zero and float faults, breakpoints; vectored handlers; the title's `__try`/`__except`/`__finally` through its unwind tables (`RtlVirtualUnwind` with epilogs and chained entries, `__C_specific_handler`, `RtlUnwindEx`, `RtlUnwind`, `_local_unwind`); `RaiseException`; `RtlCaptureContext`/`RtlRestoreContext`; `setjmp`/`longjmp` (a `longjmp` unwinds to the `setjmp` frame, running the `__finally` blocks between, as on Windows); the unhandled-exception filter and a crash report | 9 |
| C runtime | `src/crt.rs`, `src/crt/` | the title's `ucrtbase`/`api-ms-win-crt-*` imports and the C parts of `vcruntime140`: 832 functions (see "The C runtime" below) | 24 |
| Windows API | `src/kernel32.rs`, `src/kernel32/` | `kernel32`, `kernelbase`, `ntdll` and the `api-ms-win-core-*` sets: threads, locks, waits, TLS and FLS, virtual memory and heaps, files and the console, clocks and the calendar, system information, modules, code pages and strings: 468 functions (see "The Windows API" below) | 17 |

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
cargo run -p larp-native --example run -- crates/larp-native/tests/fixtures/hello.exe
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
cargo run -p larp-native --example run -- crates/larp-native/tests/fixtures/winapi.exe
```

`tests/run_example.rs` runs both programs that way and checks every output line and the exit
codes, and CI runs both on Linux and on the Mac. A program that imports anything larp-native does
not provide (`user32.dll`, say) is refused with the list of what is missing.

Run the tests (Linux x86-64):

```bash
cargo test -p larp-native
```

CI (`.github/workflows/native.yml`) runs them on Linux, and as an x86-64 macOS program under
Rosetta on an Apple silicon runner: the first run of this code on a Mac.

Check the macOS build from Linux (clang stands in for Apple's compiler):

```bash
CC_x86_64_apple_darwin=clang cargo clippy --target x86_64-apple-darwin -p larp-native --all-targets
```

## How it works, and why

- **The title's code runs as it is.** Xbox Series executables are x86-64 PE32+ images; Rosetta
  runs x86-64 code in an x86-64 macOS process. larp is that process (so larp is built for
  `x86_64-apple-darwin`, not arm64). Functions the title calls are Rust `extern "win64"`
  functions: the Windows x64 calling convention, whatever the platform's own.
- **Memory follows Windows rules in a table** (`vm`), and each operation becomes `mmap` or
  `mprotect` on the ranges it changes. A fixed reservation asks the kernel for exactly its
  range and fails rather than take another.
- **No patching of the title for TLS.** On Windows larp maps the exe as a DLL, which gets a TLS
  index other than 0, so `larp-loader` rewrites the title's `gs:[0x58]` loads. Mapped natively
  as what it is, the exe takes index 0 and its code is right unchanged.
- **Exceptions are dispatched on the faulting thread, outside the signal handler.** The handler
  settles write-watch faults on the spot (they are larp's hottest path), and for anything else
  writes a `CONTEXT` and an `EXCEPTION_RECORD` below the thread's red zone and returns into a
  trampoline. Vectored handlers, filters and `__finally` blocks then run as ordinary code, with
  no async-signal-safety limits, and resuming is `RtlRestoreContext`, which jumps through words
  written below the red zone so interrupted larp code keeps its own.
- **The frame walk covers the title's frames only.** larp's own Rust code has DWARF unwind
  information, not Windows tables, so a walk that reaches it stops. The title raises
  exceptions by calling `RaiseException`, which `larp-native` implements as a stub that saves
  the title's frame before anything of larp's runs.

## The C runtime (`crt`)

On Windows a title's C runtime imports bind to the host's `ucrtbase.dll` (directly, or through
the `api-ms-win-crt-*` API sets) and `vcruntime140.dll`. Natively nothing provides them, so
`crt` does, in Rust. The other option, mapping Wine's PE build of `ucrtbase` and giving it the
`ntdll` and `kernel32` it imports, would have needed a sizeable `ntdll` first; the C library
itself was the smaller job.

- **Binding:** `crt::bind(dll, symbol)` answers for any of the runtime's DLL names (`ucrtbase`,
  `api-ms-win-crt-*`, `vcruntime140*`, `msvcrt`) by function name, so it does not matter which
  API set a title imports a function from. `crt::names()` lists the 832 names. The `_l` locale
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
  `type_info` helpers.
- **larp's hooks:** `crt::set_path_mapper` turns the title's paths into host paths (by default
  only `\` becomes `/`; larp must map drive letters and the title's mount names),
  `crt::set_command_line` sets `argv` (by default `title.exe`), and `crt::set_exit_handler`
  says what `exit` and `abort` end with (by default the host process exits).
- **Not in it yet:** C++ exception handling (`_CxxThrowException`, `__CxxFrameHandler3/4`),
  RTTI casts (`__RTDynamicCast`), the C++ library (`msvcp140.dll`), `_beginthreadex` (a small
  addition now that `kernel32` has `CreateThread`), `fscanf` and `scanf` on streams,
  `_get_osfhandle`/`_open_osfhandle`, `_spawn*`/`_exec*`/`_popen`. A title that imports one of
  these fails to bind it, by name, at load; the real title's import list decides which come
  next.

## The Windows API (`kernel32`)

Every real Windows program imports `kernel32.dll`, if only for its start-up
(`GetModuleHandleW`, `QueryPerformanceCounter`, `IsProcessorFeaturePresent`). `kernel32`
provides 468 names, 415 functions and 53 of ntdll's `Rtl*`/`Nt*` names for the same ones, over
`vm`, `teb`, `exception` and the host's threads and files.

- **Binding:** `kernel32::bind(dll, symbol)` answers for `kernel32`, `kernelbase`, `ntdll` and
  every `api-ms-win-core-*` set by function name; `larp_native::bind` tries the C runtime first,
  then `kernel32`, so the `run` example and larp bind any import with one call.
  `kernel32::names()` lists the names.
- **Locks are the program's own bytes.** Critical sections keep Windows' layout (`LockCount`,
  `RecursionCount`, `OwningThread`), an SRW lock is one word, a condition variable a counter,
  `InitOnce` a state word. Threads that must wait park on the lock's address (`park.rs`: 128
  stripes, fences so a wake between the check and the sleep is not lost). Nothing is allocated,
  so a lock the program zero-fills or copies works as on Windows. `WaitOnAddress` and the
  SList functions use the same parking.
- **Waitable objects** (events, semaphores, mutexes, threads) are checked and taken under one
  wait lock, so `WaitForMultipleObjects` with `bWaitAll` takes all of them or none. Handles
  count in fours from `0x1000`; `-1` and `-2` are the current process and thread.
- **Threads:** `CreateThread` (suspended or not; stacks of at least 1 MiB) starts a host thread
  that adopts a Windows-style id (`teb`: multiples of 4 from `0x100`), sets up its TEB, runs the
  program's TLS callbacks with `DLL_THREAD_ATTACH`, runs the start routine, then the
  fiber-local-storage callbacks and `DLL_THREAD_DETACH`. `ExitThread` returns to a point saved
  when the thread started, past the program's frames, without unwinding them, as Windows does.
  The entry point runs the same way, so `ExitThread` and `ExitProcess` work on the main thread.
- **Memory:** `VirtualAlloc`/`VirtualAlloc2` (address requirements too), `VirtualProtect`,
  `VirtualQuery`, write watching, all over `vm`; heaps over `malloc` (private heaps free all
  their blocks when destroyed); `LocalAlloc`/`GlobalAlloc` and ntdll's heap names as aliases.
- **Files:** `CreateFile` (all dispositions, folders with `FILE_FLAG_BACKUP_SEMANTICS`, delete on
  close), `ReadFile`/`WriteFile` with OVERLAPPED offsets and events (completed at once),
  sizes, pointers, times, attributes, `GetFileInformationByHandle(Ex)`, folders, `FindFirstFile`
  with Windows' wildcards, moving and copying, the current folder, temp files, disk and volume
  queries, and the console (`WriteConsoleW`, code page 65001). Paths go through the C runtime's
  path mapper, so larp maps the title's paths in one place.
- **System:** `QueryPerformanceCounter` at 10 MHz, file times and the calendar (from 1601),
  local time and the time zone, `GetSystemInfo`, memory status, processor features as the CPU
  (Rosetta's, on a Mac) reports them, logical processor information, the version (10.0.19041),
  the environment (shared with the C runtime's), `ExitProcess`, last errors, vectored handlers,
  `SetUnhandledExceptionFilter`, `RtlVirtualUnwind` and friends, `EncodePointer`, and
  `OutputDebugString` into larp's log.
- **Modules:** system and C runtime DLLs are pretend modules, a read-only page each with a valid
  `MZ`/PE header, for programs that check it; `GetProcAddress` on them uses the Rust tables, on
  the program's own image its real export table (ordinals and forwarders too). `LoadLibrary` of a
  DLL larp-native does not know fails with error 126.
- **Text:** UTF-8 (the program's ANSI and OEM code page is 65001), Windows-1252, Latin-1 and
  ASCII in `MultiByteToWideChar`/`WideCharToMultiByte` (strict flags too), `lstr*`,
  `CompareString*` (ordinal exactly, linguistic approximately), `LCMapString`, en-US locale
  queries, and `FormatMessage` (inserts, allocated buffers, common system messages).
- **Not in it yet:** sections through `kernel32` (`CreateFileMapping`, `MapViewOfFile`: `section`
  has the work, the wiring is missing), I/O completion ports, waitable timers, timer queues and
  thread pools, resources (`FindResource`), APCs, processes and pipes, `DeviceIoControl`, file
  locks, directory change notifications, loading DLL files from disk. As with the C runtime, a
  program that imports one is refused at load with the names.

## What is left, in order

1. **Bind the real title's imports to larp's runtime** and start it with `process::load` and
   `Title::run`. Done for programs that import the C runtime and `kernel32` (see `hello.exe` and
   `winapi.exe`). What remains is item 2 (the title's console imports are larp's own HLE
   modules), and whatever of the "not in it yet" lists of the C runtime and `kernel32` the title
   imports.
2. **`larp-hle` and `larp-gpu` off Windows.** Both use the `windows` crate throughout
   (167k lines together), which does not build for macOS. The memory, section, thread and
   exception calls map onto `larp-native` one for one: `xmem` onto `vm` and `section`, the
   vectored handlers onto `exception::add_vectored_handler`. Files, events, waits and threads can
   use the code `kernel32` now has; timers and audio need macOS implementations.
3. **Graphics: a Metal back end** in place of D3D12 through D3DMetal. `larp-shader` already
   builds for macOS; Apple's Metal Shader Converter can turn its DXIL into Metal IR. The D3D12
   back end (`larp-gpu`, 117k lines) has to be rewritten against Metal. This is the largest
   item by far.
4. **`KUSER_SHARED_DATA` on macOS** (done in `shared`): `0x7ffe0000` is inside the 4 GiB
   `__PAGEZERO` a macOS binary gets by default, so larp's binary must be linked with
   `-pagezero_size 0x1000` for the page to go there (the start continues without it).
5. **The console-instruction loop.** Rosetta has no `clzero` (nor SSE4a's `extrq`/`insertq`):
   each one costs a signal and a dispatch, and the title zeroes memory with a `clzero` loop all
   through a frame. `larp-loader`'s emulation already does a whole loop per exception;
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
  `GetThreadContext` is not there. A mutex whose owner exits is not reported as abandoned.
- **`kernel32`'s waits** all share one lock and one condition variable, and every change wakes
  every waiter to re-check. Correct, and simple enough to trust; if the title waits very often
  from many threads it is the place to split up.
- **`kernel32`'s files:** share modes are accepted and not enforced, overlapped I/O completes
  before the call returns, and named objects are named within the process only.
- **Generated code:** `RtlAddFunctionTable` and `RtlInstallFunctionTableCallback` accept the
  tables and ignore them, so an exception inside code the program generates cannot be unwound.
- **Rosetta** must deliver the signal contexts and the `gs` TSD slots as an x86-64 Mac does;
  Wine depends on the same, so this is expected, but unverified here. Rosetta on macOS 15 and
  later runs AVX and AVX2, which the title uses.
