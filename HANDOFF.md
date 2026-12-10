# 🍎 Handoff: the Mac port (December 2026)

> Mac port by **[A6thGraderFr](https://github.com/A6thGraderFr)**. Everything is on `main`.
> This file is for picking up where the work left off: what exists, what was checked, what
> surprised us on the way, and what to do next. **The game has not run on a Mac yet**; the
> native runtime's tests and test programs now pass on one (a GitHub Apple silicon runner).

**Contents:** [Read this first](#-read-this-first-9-december-2026) ·
[Where everything stands](#-where-everything-stands) ·
[The native port, layer by layer](#-the-native-port-layer-by-layer) ·
[New this round](#-new-this-round-the-rest-of-the-windows-api-and-mac-tuning) ·
[kernel32 in plain words](#-kernel32-in-plain-words) ·
[Working on it](#-working-on-mac-loader-native-practical-notes) ·
[Field notes](#-field-notes-interesting-things-found-along-the-way) ·
[Next steps](#-next-steps-by-value) ·
[The Wine road](#-the-wine-road-in-plain-words) ·
[Reference log](#-reference-the-detailed-log)

---

## 📌 Read this first (9 December 2026)

**There are two roads to the Mac, and both are on `main`.**

The first road is **Wine**: Mac-Loader stays a Windows program and runs under Wine with Apple's
D3DMetal on the Mac. That road is finished as far as it can be without a Mac. GitHub builds
`mac-loader.exe` and packs a one-click **Mac kit** on every push, it works on the free Game Porting
Toolkit (Wine 7.7) as well as CrossOver 24+, and every setting is tuned for 8 GB. What nobody
knows yet is whether D3DMetal gives Mac-Loader the graphics features it needs. Only a run on a Mac
will tell.

The second road is **no Wine at all**: Mac-Loader becomes a real macOS program, and the Windows
functions the game's code calls are rebuilt in Rust in `crates/mac-loader-native`. This road is long
(the graphics alone are months of work), but each layer is useful and tested on its own, and
the newest one is a big step:

> 🆕 **The rest of the Windows API, real DLLs, and Mac tuning.** On top of kernel32, mac-loader-native
> now has waitable timers, timer queues, the thread pool, I/O completion ports, APCs and
> alertable waits, file mappings, resources, `_beginthreadex`, and **real DLL loading**: a
> program's own DLLs are found beside it, their imports loaded, their `DllMain` run and told of
> every thread. Windows thread priorities now pick the Mac's performance or efficiency cores.
> A third test program, `everything.exe`, imports `plugin.dll`, loads and frees `extra.dll`,
> and checks all of it in 17 lines. That makes **1,397 Windows functions (561 kernel32, 836 C
> runtime), about 25,900 lines of Rust, and 96 tests** (97 on a Mac), all passing on Linux.
>
> 🆕 **Latest (`ecdc0a8`): abandoned mutexes.** A mutex whose owner thread ends without
> releasing it is now reported the Windows way: the next wait to take it returns
> `WAIT_ABANDONED_0`. One more of kernel32's known gaps closed.

**It works on a Mac.** The first 42 tests have passed on an Apple silicon Mac under Rosetta
since `7a467bd`; the C runtime and kernel32 passed on their first run there (`3e1e9bf`: all 87
tests, with `hello.exe` and `winapi.exe` printing exactly what they print on Linux); and this
round's first Mac run (`11a5a6b`, after GitHub twice had no Mac free) passed **90 of its 91
library tests**. Every new part works under Rosetta: timers, the thread pool, completion ports,
mappings, APCs, resources. The one failure was the test's own mistake, and it proved the Mac
tuning works: macOS really gave the thread the QoS class each Windows priority asks for
(user-interactive, user-initiated, utility, background), but the test expected the wrong class
after background mode on a thread still at lowest priority. Fixed in `c50fb30`. The next full
Mac run, which also runs the three programs, waits on GitHub's scarce Mac runners (see the
Actions tab). So the native road's open questions are about size (porting Mac-Loader itself, then
the renderer), not about whether the approach holds up on the Mac.

## 🧭 Where everything stands

| Road | What works | Ran on a Mac? | Next |
|---|---|---|---|
| 🍷 **Wine** (Mac kit) | `mac-loader.exe` builds in release on every push; the kit packs; the launcher passes dry runs with both Wine paths | ❌ Not yet | Download the kit, run `Start on Mac.command --check-copies`, then the game; send back `logs/play-*.log` |
| 🦀 **No Wine** (`crates/mac-loader-native`) | Memory, executables and DLLs, threads, timers, the thread pool, completion ports, exceptions, the C runtime, kernel32; `hello.exe`, `winapi.exe` and `everything.exe` (with three DLLs) run start to finish | ✅ Under Rosetta (CI): all 87 tests and two programs of `3e1e9bf`; this round, 90 of 91 library tests at `11a5a6b` (the one failure was the test's expectation, fixed in `c50fb30`); a full run of the latest commit is queued on GitHub's runners | Move `mac-loader-hle` off the `windows` crate onto mac-loader-native |
| 🪟 **Windows** | Behaves like upstream larp-amd (Mac changes stay off) | n/a | Nothing |

## 🦀 The native port, layer by layer

Each layer stands on the ones above it in this table. Line counts include each layer's tests.

| # | Layer | Where | Lines | Tests | What it gives the program |
|---|---|---|---|---|---|
| 1 | Virtual memory | `src/vm.rs` | 844 | 13 | `VirtualAlloc` rules over `mmap`: reservations, commit, protections, guard pages, write watching, placeholders |
| 1 | Sections | `src/section.rs` | 399 | 9 | Shared memory and views, the shape of the console's memory API |
| 1 | Executables | `src/image.rs` | 485 | 8 | Loads a Windows `.exe` or `.dll`: relocations, imports, TLS, exception tables |
| 1 | Threads | `src/teb.rs` | 585 | 2 | Windows' thread block (TEB) at `gs`, per-thread TLS, TLS callbacks, DLL thread notifications, Windows thread ids |
| 1 | Process start | `src/process.rs`, `src/shared.rs` | 289 | 1 | Starts a title as Windows starts a process; the shared clock page at `0x7ffe0000` |
| 1 | Exceptions | `src/exception.rs`, `src/exception/` | 2,128 | 9 | macOS signals become Windows exceptions; `__try`/`__except`/`__finally`, unwinding, `setjmp`/`longjmp` |
| 2 | C runtime | `src/crt.rs`, `src/crt/` | 9,530 | 24 | 836 functions: `printf`, `malloc`, strings, files, time, maths, `_beginthreadex` |
| 3 | Whole programs | `examples/run.rs`, `tests/run_example.rs` | | 5 | Load, bind, run, exit with the program's code; the program's own DLLs from beside it |
| 4 | kernel32 | `src/kernel32.rs`, `src/kernel32/` | 10,580 | 26 (25 off a Mac) | 561 functions: the Windows API itself (below) |
| 5 | **…its new parts** 🆕 | `kernel32/{timer,pool,port,mapping,resource}.rs`, the loader in `module.rs` | (in the 10,580) | (in the 26) | Timers, the thread pool, completion ports, mappings, resources, DLLs, QoS, abandoned mutexes |

The whole crate is about 25,900 lines. `mac_loader_native::bind(dll, symbol)` finds any import in the
C runtime first, then in kernel32, so a program can import a function from whichever DLL
name it likes (`kernel32`, `kernelbase`, `ntdll` or an `api-ms-win-core-*` set).

## 🆕 New this round: the rest of the Windows API, and Mac tuning

What a game does besides "start a thread and open a file", in plain words:

| What | In plain words | Where |
|---|---|---|
| **Waits that wake the right thread** | Every waiting thread now sleeps on its own condition variable, listed under each object it waits for. Setting an event wakes the threads waiting on that event and nobody else. | `object.rs` |
| **Abandoned mutexes** 🆕 | Each thread lists the mutexes it owns. If it ends holding one, the mutex is freed and marked abandoned, its waiters wake, and the next wait to take it returns `WAIT_ABANDONED_0` plus its index (with "wait for all", the index of the first abandoned one), then the mark is cleared, as on Windows. The thread pool's waits count it as signaled. | `object.rs`, `thread.rs` |
| **APCs and alertable waits** | A thread can be handed a function to run "next time you are idle in an alertable wait" (`QueueUserAPC`, `SleepEx(…, TRUE)`, the `…Ex` waits). The wait then returns `WAIT_IO_COMPLETION`. Timers and `ReadFileEx` use this to call back. | `object.rs`, `thread.rs` |
| **Waitable timers** | Objects that become signaled at a time, once or every N ms, optionally queuing a routine as an APC. One service thread holds every timer in a sorted map and sleeps until the next. | `timer.rs` |
| **Timer queues** | The older timer API: callbacks run on the thread pool, with Windows' rules for deleting a timer whose callback is running (wait for it, signal an event, or `ERROR_IO_PENDING`). | `timer.rs` |
| **The thread pool** | Work items, pool timers, pool waits, pool I/O, cleanup groups, "when the callback returns, release this lock / set this event" actions, private pools, plus `QueueUserWorkItem` and `RegisterWaitForSingleObject`. Workers are real Windows threads (TEB, DLL thread notifications); one per processor at first, more when all are busy and work waits. | `pool.rs` |
| **I/O completion ports** | Queues of "this finished" packets that a pool of the game's own threads pulls from. Files tied to a port post a packet when an overlapped read or write finishes. Closing the port's last handle wakes its waiters with `ERROR_ABANDONED_WAIT_0`. | `port.rs`, `file.rs` |
| **File mappings** | `CreateFileMapping`/`MapViewOfFile` over the existing `section` layer: memory shared between views, named mappings, file-backed views, placeholders. | `mapping.rs` |
| **Resources** | Data compiled into an `.exe` or `.dll` (icons, strings, the game's own blobs), found by type, name and language straight from the mapped image. | `resource.rs` |
| **Real DLLs** | `LoadLibrary` maps a DLL file, loads what it imports first (recursively, reference-counted), runs its TLS callbacks and `DllMain`, and registers it for thread notifications; `FreeLibrary` undoes all of it. DLLs the *program* imports load before it starts, and `ExitProcess` tells them it is ending. A recursive loader lock makes `LoadLibrary` from inside `DllMain` work. | `module.rs`, `teb.rs`, `process.rs` |
| **`_beginthreadex`** | The C runtime's thread start (and `_beginthread`, whose handle closes itself). | `crt/runtime.rs`, `thread.rs` |
| **Mac tuning** | Priorities → QoS classes (P-cores/E-cores); our timer and wait threads at the top class so macOS does not let them drift; SRW locks spin up to 1,024 rounds before sleeping; mac-loader-native built as one code-generation unit in release. | `thread.rs`, `sync.rs`, `Cargo.toml` |

**The priority map** (`thread::host_priority`, tested on Linux, and on a Mac by reading back
`qos_class_self()`):

| Windows priority | macOS QoS class | Cores on Apple silicon |
|---|---|---|
| `TIME_CRITICAL` (15), `HIGHEST` (2) | user-interactive | performance, first in line |
| `ABOVE_NORMAL` (1), `NORMAL` (0) | user-initiated | performance |
| `BELOW_NORMAL` (-1) | utility | either |
| `LOWEST` (-2), `IDLE` (-15), background mode | background | efficiency |

A thread applies its own class (macOS only lets a thread set its own QoS): when it starts,
when it calls `SetThreadPriority` on itself, and at its next wait or sleep when another thread
changed its priority. On Linux the same map becomes nice values (-5, 0, 5, 15), and a refusal
(an unprivileged process may not raise its priority) is ignored.

**everything.exe** (`tests/fixtures/everything.c`, with `plugin.c`, `extra.c` and the `.rc`
files) is the end-to-end check: it prints 17 lines, compared exactly by
`tests/run_example.rs` and run by both CI jobs. It printed the same output 20 runs in a row.

## 🧩 kernel32 in plain words

When a Windows program wants something from the system (a thread, a file, a lock, the time) it
calls a function in `kernel32.dll`. mac-loader-native now answers those calls itself. What is in it,
file by file:

| File | What it covers |
|---|---|
| `kernel32.rs` | The function table, binding, the handle table, error codes (`GetLastError` values), string helpers that follow Windows' copy-out rules |
| `kernel32/park.rs` | An address-keyed parking lot (128 stripes): threads sleep on an address and are woken by it. Every lock below is built on it |
| `kernel32/sync.rs` | Critical sections, SRW locks, condition variables, `InitOnce`, `WaitOnAddress`, lock-free lists (SList), and ntdll's `Rtl*` names for them |
| `kernel32/object.rs` | Events, semaphores, mutexes (abandoned ones too), `WaitForSingleObject`, `WaitForMultipleObjects` (any or all), `SignalObjectAndWait`, named objects, `CloseHandle`, `DuplicateHandle` |
| `kernel32/thread.rs` | `CreateThread` (suspended or not), `ExitThread`, exit codes, thread names, `Sleep`, TLS slots, fiber-local storage with its callbacks |
| `kernel32/memory.rs` | `VirtualAlloc` and friends over `vm`, write watching, heaps (`HeapAlloc`, private heaps), `LocalAlloc`/`GlobalAlloc` |
| `kernel32/file.rs` | `CreateFile`, `ReadFile`/`WriteFile` (with overlapped offsets and events), file sizes, times and attributes, folders, `FindFirstFile`, paths, temp files, disk space, the console |
| `kernel32/system.rs` | Clocks (`QueryPerformanceCounter`, file times, calendar), time zone, CPU and memory info, the Windows version, processes, environment, errors, vectored handlers, unwinding, `EncodePointer` |
| `kernel32/module.rs` | `GetModuleHandle`, `GetModuleFileName`, `GetProcAddress` (also into the program's own exports), and the DLL loader: `LoadLibrary(Ex)`, `FreeLibrary`, the search path, `DllMain` |
| `kernel32/timer.rs` 🆕 | The timer service thread, waitable timers, timer queues |
| `kernel32/pool.rs` 🆕 | The thread pool (modern and old), its handle registry, callback instances, cleanup groups |
| `kernel32/port.rs` 🆕 | I/O completion ports |
| `kernel32/mapping.rs` 🆕 | File mappings and views |
| `kernel32/resource.rs` 🆕 | Resources, with Windows' language fallback |
| `kernel32/text.rs` | UTF-16 ↔ UTF-8 and other code pages, `lstr*`, string comparison and case mapping, the locale (en-US), `FormatMessage` |
| `kernel32/tests.rs` | 24 tests that call each area through its exported address, with Windows' calling convention (one runs on macOS only) |

### How it is built (the decisions worth knowing)

- **Locks live in the program's own memory, like on Windows.** A `CRITICAL_SECTION` or an SRW
  lock is a few bytes the program owns, often zeroed or copied by hand. mac-loader-native keeps all
  its state in those bytes (an SRW lock is one word: bit 0 for a writer, readers counted in
  twos) and parks waiting threads by address, so nothing is allocated behind the program's back
  and a zero-filled lock just works.
- **Waitable objects share one wait lock, but not one wake-up.** Events, semaphores, mutexes,
  threads, timers and ports are checked and taken under one global lock, which keeps
  `WaitForMultipleObjects(..., TRUE, ...)` (take all or nothing) simple and correct. Each
  waiting thread sleeps on its own condition variable, registered under the key (the state's
  address) of every object it waits for, and a change wakes only those threads. Lock order:
  the wait lock before a thread's APC queue; a timer's own lock before the wait lock.
- **Handles count in fours from `0x1000`**, as Windows' do. `-1` is the current process, `-2`
  the current thread, and the three standard streams have small fixed handles until the program
  replaces them with `SetStdHandle`.
- **Thread ids are Windows-style** (multiples of 4 from `0x100`), handed out by `teb`.
- **`ExitThread` jumps, it does not unwind.** Every thread starts through `call_guarded`, which
  saves its registers and stack pointer; `ExitThread` restores them and returns from there, so
  the program's frames are dropped exactly as Windows drops them. The entry point of the whole
  program runs the same way, so `ExitThread` on the main thread works too.
- **System DLLs are pretend modules; the program's own DLLs are real.**
  `GetModuleHandle("kernel32")` returns a page with a made-up but valid `MZ`/PE header, and
  `GetProcAddress` on it looks the name up in the Rust tables. A DLL file of the program's own
  is mapped and run for real. A DLL that is neither (a system DLL mac-loader-native lacks, such as
  `d3d12.dll`) fails `LoadLibrary` with error 126, which is what programs probing for optional
  DLLs expect.
- **One process state for both runtimes.** The environment, the command line and process exit
  live in the C runtime (`crt/runtime.rs`) and kernel32 uses the same ones, so
  `SetEnvironmentVariableW` and `getenv` agree, and `ExitProcess` flushes the C runtime's files.
- **Text is UTF-8 underneath.** The program's "ANSI" code page is 65001 (UTF-8); Windows-1252,
  Latin-1 and ASCII are also there for programs that ask by number.

### What is not in it yet

| Missing | Why it matters, and how hard |
|---|---|
| Truly asynchronous I/O | Every read and write finishes before the call returns, then reports the Windows way (event, port packet, pool callback or APC). Correct, but a slow read blocks its thread; a host I/O thread (or `dispatch_io` on macOS) would fix it |
| `SuspendThread` on a running thread, `TerminateThread`, `GetThreadContext` | POSIX cannot stop another thread from outside without signals; `SuspendThread` only counts today (with a warning) |
| `RtlAddFunctionTable` for generated code | Accepted and ignored, so an exception inside code the program generates cannot unwind |
| Processes, pipes, `DeviceIoControl`, file locks, directory change notifications | Rare in a game; add when the title's import list asks |
| C++ exceptions, `msvcp140` | The C++ side of the runtime: `_CxxThrowException`, `__CxxFrameHandler4`, the C++ standard library |
| Other system DLLs | `user32`, `gdi32`, `advapi32`, COM, `dxgi`, `d3d12`, `xaudio2`, `ws2_32`, `bcrypt`: refused at load with the list of names |

The real title's import list decides the order. A program that imports something missing is
refused at load with the list of names, so nothing fails quietly at run time.

## 🔧 Working on mac-loader-native (practical notes)

- **Test everything (Linux x86-64):**

  ```bash
  cargo test -p mac-loader-native
  ```

- **Check the macOS build from Linux** (clang stands in for Apple's compiler):

  ```bash
  CC_x86_64_apple_darwin=clang cargo clippy --target x86_64-apple-darwin -p mac-loader-native --all-targets
  ```

- **Run a program:** `cargo run -p mac-loader-native --example run -- <program.exe> [args]`.
- **Do not run `cargo fmt` on this crate.** The workspace's `rustfmt.toml` says 100 columns, but
  mac-loader-native is formatted at 120. Running `cargo fmt` once rewrapped 31 files that had no real
  change. Format a new file on its own with
  `rustfmt --edition 2024 --config max_width=120,use_small_heuristics=Max,use_field_init_shorthand=true <file>`.
- **The test programs** (`tests/fixtures/*.c`, `*.rc`) are rebuilt with `tests/fixtures/build.sh`
  (clang, lld-link, llvm-dlltool and llvm-rc; no Windows SDK) and checked in as `.exe` and
  `.dll` files, so CI and you never need the toolchain. In `winapi.c` and `everything.c` every
  kernel32 function is declared on a line starting with `K `; the script reads those lines to
  make each program's `kernel32.lib`. To use a new function there, declare it the same way.
  After a rebuild, check `title.exe`, `hello.exe` and `winapi.exe` are byte-identical
  (`sha256sum` before and after): they have been every time so far.
- **Unit tests call functions the way a program does:** `kernel32/tests.rs` has a
  `k32!("Name": fn(args) -> ret)` macro that looks the name up in the table and calls it through
  an `extern "win64"` pointer, and a `with_teb` helper for tests that need a Windows thread block.
- **Adding a function:** write it as `unsafe extern "win64" fn Name(...)` in the right module and
  add it to that module's `exports!` list (ntdll aliases go in its `aliases` list).

## 🔍 Field notes: interesting things found along the way

Rebuilding Windows one function at a time means meeting every odd corner of two operating
systems. These are the ones worth remembering, grouped by where they came from.

### 🍏 macOS is not Linux

- **`shm_open` refuses `O_CLOEXEC` on macOS** (it fails with `EINVAL`), though Linux accepts it.
  Found by the first Mac CI run; `section.rs` now sets close-on-exec with `fcntl` afterwards.
- **macOS will not map shared memory copy-on-write.** A copy-on-write view of a pagefile-backed
  section is now a private copy made when it is mapped. The one difference from Windows: pages
  the view has not written do not follow later writes to the section.
- **Signal stacks are a size trap.** Rust gives each thread an 8 KiB signal stack on most
  x86-64 Linux machines, and a debug build's fault handler overflows it, so threads that can
  fault get 128 KiB of their own. A test that deliberately used a small stack then failed on
  macOS for the opposite reason: macOS refuses any signal stack under 32 KiB (`MINSIGSTKSZ`).
- **The first 4 GiB of a macOS program is a wall** (`__PAGEZERO`), and Windows' shared clock
  page, `KUSER_SHARED_DATA`, sits at `0x7ffe0000`, inside it. Mac-Loader has to be linked with
  `-pagezero_size 0x1000` for the page to land there; without that, start-up goes on without it.
- **Apple left room for Windows at `gs`.** macOS keeps its own thread data at `gs`, but reserves
  two slots that sit exactly at `gs:[0x30]` and `gs:[0x58]`, where Windows code looks for its
  thread block and its TLS array. Wine uses the same trick; so does mac-loader-native.
- **Thread ids differ everywhere:** Windows' are multiples of 4, macOS's are 64-bit numbers,
  Linux's are small process ids. mac-loader-native makes Windows-style ones, and `winapi.exe` checks.
- **Rosetta's CPU features depend on the macOS version.** Rosetta runs AVX and AVX2 from macOS
  15 on, so `IsProcessorFeaturePresent` asks the CPU at run time (`is_x86_feature_detected!`)
  instead of returning a fixed list.
- **A thread can only set its own QoS class.** `pthread_set_qos_class_self_np` has no "other
  thread" form, so `SetThreadPriority` on another thread records the priority and that thread
  applies it at its next wait or sleep. Windows applies it at once; for a game that sets
  priorities on its own threads as they start, the result is the same.
- **macOS lets low-priority timers drift.** It gives the timers of low-QoS threads more slack, to
  batch wake-ups and save power. The timer service and the pool's wait threads run at
  user-interactive so the title's timers fire on time.
- **The `libc` crate lacks `qos_class_self`.** The Mac-only test declares it itself
  (`<pthread/qos.h>`), and compares classes as numbers because the crate's enum has no
  `PartialEq`.

### 🪟 Windows quirks the code had to copy

- **Time starts on 1 January 1601**, the first year of a 400-year Gregorian cycle (which keeps
  leap-year maths simple), and a Monday, which the weekday calculation relies on. A file time
  counts 100-nanosecond steps from there; 1970 is 116,444,736,000,000,000 steps later.
- **`QueryPerformanceFrequency` says 10 MHz**, as on current Windows: the counter ticks in
  100-nanosecond steps, taken from the system's monotonic clock.
- **The string copy-out rule is an off-by-one trap.** When a buffer is big enough, functions like
  `GetCurrentDirectoryW` return the length *without* the closing zero; when it is too small, they
  return the size needed *with* it. The two answers differ by one, on purpose. Helpers in
  `kernel32.rs` (`out_w`, `out_a`) do it once for everyone.
- **`TlsGetValue` clears the last error on success**, so a program can tell a stored 0 from a
  failure. Copied.
- **An overlapped read at the end of a file fails** with `ERROR_HANDLE_EOF` (38), where a plain
  read just returns 0 bytes. Copied.
- **"Are you a console?" is answered by failing.** The C runtime calls `GetConsoleMode` on its
  output; for a file or a pipe the call fails, and that is how it decides. mac-loader-native fails it
  for anything that is not a terminal.
- **Windows' language-aware sort puts `a` before `A`**, the reverse of character-code order,
  while its C locale folds only ASCII letters when ignoring case. Both copied.
- **`rand()` after `srand(1)` gives 41, then 18467** on Windows; mac-loader-native uses the same
  formula, so a seeded game sees the same "random" numbers.
- **`printf` has Windows manners:** `%p` prints 16 uppercase hex digits with no `0x`, and the NaN
  from 0/0 prints as `-nan(ind)`.
- **clang passes a hidden frame to `_setjmp`.** Building for Windows, the compiler calls
  `_setjmp(buffer, frame)`; that frame is how a Windows `longjmp` knows to unwind (running
  `__finally` blocks on the way) rather than just jump. mac-loader-native's `longjmp` does the same.
- **Half of ntdll is kernel32 under another name.** 58 of the 561 names are ntdll's `Rtl*`/`Nt*`
  (and similar) names for the same functions (`RtlEnterCriticalSection` is `EnterCriticalSection`).
- **Programs check that system DLLs start with `MZ`.** Hence the pretend modules with real-looking
  headers, made read-only after they are written.
- **A DLL with no relocation table can still move.** lld-link leaves `.reloc` out of a DLL whose
  code holds no absolute address. Windows moves such a DLL anyway unless its header sets
  `IMAGE_FILE_RELOCS_STRIPPED`; the image mapper refused at first (`extra.dll` wanted
  `plugin.dll`'s address) and now follows the same rule (`image::relocatable`).
- **`DllMain`'s "reserved" argument says how the DLL came in:** non-null for a DLL loaded through
  the program's imports, null for `LoadLibrary`. `plugin.dll` checks it.
- **`DisableThreadLibraryCalls` is called from inside `DllMain(DLL_PROCESS_ATTACH)`**, before the
  loader would register the DLL for thread notifications, so the loader keeps a per-DLL flag
  and checks it after `DllMain` returns.
- **`FILE_MAP_ALL_ACCESS` (`0xF001F`) includes `FILE_MAP_COPY` (bit 0).** The view's protection
  must test the write bit first (as Wine does), or every all-access view becomes a private copy.
- **A DLL loaded for its resources has its handle's low bits set** (`|1` for a data file, `|2`
  for `LOAD_LIBRARY_AS_IMAGE_RESOURCE`); every resource function masks them off.
- **A completion port's waiters are woken by its last `CloseHandle`** with
  `ERROR_ABANDONED_WAIT_0` (735), so the handle table counts port handles.
- **A plain wait on a completion port must not take a packet.** Only
  `GetQueuedCompletionStatus` takes one; a thread-local flag tells the wait which it is.
- **An abandoned mutex is reported once, to whoever takes it next.** The thread that takes it
  becomes its owner (recursion 1) and gets `WAIT_ABANDONED_0 + index`; the mark is then gone, so
  the next owner gets a plain `WAIT_OBJECT_0`. A mutex created owned (`CreateMutex(…, TRUE, …)`)
  counts as held from the start, and is abandoned the same way if its creator ends.

### 🧪 Testing lessons

- **The emulator was right; the test was wrong.** The first `winapi.exe` hung. It set an
  auto-reset event three times before any thread waited, and an event holds only one signal, so
  two wake-ups were lost. Real Windows would hang the same way. A semaphore, which counts, fixed
  the test.
- **Generated import libraries see only what you show them.** `build.sh` makes `kernel32.lib`
  by reading the `K ` lines in `winapi.c`, and at first it missed `ExitProcess` and `ExitThread`:
  their declarations started with `__declspec(noreturn)`. They now use a `NORETURN` macro after
  the `K`.
- **Byte-identical rebuilds.** After the build script grew a third program, `title.exe` and
  `hello.exe` came out exactly the same bytes as before, which shows the script change touched
  nothing else.
- **Stress before you trust.** The whole suite ran 30 times in a row without a failure, and
  `winapi.exe` 30 times in release and 15 in debug, because thread bugs hide in the one run in
  fifty. `everything.exe` printed the same 17 lines 20 runs in a row.
- **The last error lives in the TEB.** A new mapping test failed with "last error 0, expected
  1132" because it ran on a plain test thread: `SetLastError` writes the thread's TEB, and that
  thread had none. Any test that reads `GetLastError` must run inside `with_teb`.
- **Debug the loader with its own messages.** When `LoadLibrary("extra")` failed, turning its
  `tracing` lines into `eprintln!` for one run showed error 193 and the reason in a minute.
- **Reference counts and "already loaded".** A first version returned an already-loaded DLL
  without counting the new reference when another DLL imported it, so freeing `extra.dll`
  would have unloaded `plugin.dll` under the program. Caught while writing the fixture, before
  it ran; `own_module` now separates the never-freed modules from counted ones.
- **The Mac can be right while the test is wrong (again).** The first Mac run of this round
  failed one test: it set priorities 2, 0, -1, -2, then background mode on and off, and expected
  user-initiated at the end. macOS answered background, which is correct: ending background mode
  gives the thread back its own priority's class, and its priority was still lowest (-2). The
  five other readings matched exactly. The test now sets normal priority before background mode,
  so it checks both the override and the restore. The readings, as numbers: user-interactive
  0x21, user-initiated 0x19, utility 0x11, background 0x09.

### 🚦 GitHub and CI

- **GitHub's Apple silicon runners run out.** For the C runtime's commit (`b0497c9`) and the next
  one (`8922582`) the Mac job was never picked up ("The job was not acquired by Runner of type
  hosted even after multiple attempts" and "Due to capacity constraints, jobs targeting macOS
  arm64 runners may experience longer queue times"). The run shows red, but zero steps ran, so
  nothing failed. Re-run it from the Actions tab (or
  `gh api -X POST repos/A6thGraderFr/MacbookNeoGta6/actions/runs/<run id>/rerun-failed-jobs`).
  On the third push (`3e1e9bf`) a runner was free and the job passed: 87 of 87.
- **4 KiB pages on a 16 KiB Mac.** Apple silicon uses 16 KiB pages, and Windows code assumes
  4 KiB. The `vm` tests that protect a single 4 KiB page, and `winapi.exe`'s read-only page that
  faults into its `__except`, pass on the Mac, so the x86-64 process Rosetta runs works at 4 KiB
  granularity.

## ✅ Next steps, by value

**On a Mac, the Wine road (needs the owner's Mac):**

1. Download the latest Mac kit (Actions → Mac kit → latest run → `mac-loader-mac-kit`).
2. On the Mac (free toolkit, or CrossOver 24+ with `--crossover`):
   `Start on Mac.command --check-copies` (all PASS expected; the timing line says what Wine's own
   copy costs there), then the first run: read the `host device:` lines (adapter, barriers, mesh
   shaders, wave lanes), the once-a-minute copy line, and the memory line's
   `translations ... MB (... MB of them pages of the run's code file)`.
3. If D3DMetal lacks the enhanced-barrier interfaces: a legacy `ResourceBarrier` fallback in
   `crates/mac-loader-gpu/src/barriers.rs` (layouts map to states; buffers need state tracking).
4. Compact always-on FPS counter (was started then dropped): reuse the sampler in
   `crates/mac-loader-gpu/src/overlay/perf.rs`, which already computes 1% / 0.1% lows.
5. No-visual-cost frame ideas still open: fewer render-pass splits on Apple's tile GPU (barriers
   between draws break Metal render encoders), and dropping `MTL_HUD_ENABLED` and
   `MAC_LOADER_PERF_OVERLAY` once measuring is done.

**The native road (can be done here, without a Mac):**

1. Watch the Mac CI job for the latest commit (it waits on GitHub's scarce Mac runners; re-run
   it if it is cancelled with zero steps, which means no runner took it, not a failure). Expect
   97 of 97 (`11a5a6b` already passed 90 of 91 library tests there, the one failure being the
   test's own expectation), then `hello.exe`, `winapi.exe` and `everything.exe` printing exactly
   what they print on Linux.
2. Start moving `mac-loader-hle` off the `windows` crate: its memory (`xmem`) onto `vm` and `section`,
   its vectored handlers onto `exception::add_vectored_handler`, its threads, events and files onto
   the same code kernel32 now uses. This is what turns Mac-Loader itself into a macOS program.
3. Fill the remaining gaps in the order the game's own imports need them: C++ exceptions and
   `msvcp140`, truly asynchronous file reads, and whichever system DLLs
   (`advapi32`, `bcrypt`, …) the import list names.
4. The Metal renderer, last and largest: `mac-loader-shader` already builds for macOS, and Apple's Metal
   Shader Converter can take its DXIL.

## 🍷 The Wine road in plain words

- **No CrossOver needed any more:** the free Wine with D3DMetal is Apple's Game Porting Toolkit
  packaged for Homebrew (`brew install --cask gcenx/wine/game-porting-toolkit`, the launcher
  offers it). It turned out to be **Wine 7.7** with D3DMetal 3.0 (its recipe is Apple's original
  one, CrossOver 22.1.1 sources; only D3DMetal changes between toolkit versions), and Mac-Loader
  needed Wine 9.0. Mac-Loader now loads and maps memory on Wine 7.7 and 8.0; see "Done (no CrossOver)"
  below. Free Wine 9+/11 builds (Gcenx's `wine-stable`) exist but ship no D3DMetal.
- **Where the code is:** all work is in `main`. PRs 1, 2, 4, 5 and 6 came from
  `claude/intelligent-goodall-9g1pou`, PR 3 from `claude/adoring-pasteur-wiqe0c`; since the
  native port, commits go straight to `main` from `claude/intelligent-goodall-9g1pou`.
- **Does it build:** the whole workspace type-checks for Windows (`cargo check`). clippy finds
  nothing on lines the Mac work wrote; its findings are in upstream code. **The real Windows
  build works:** the "Mac kit" workflow builds `mac-loader.exe` in release
  (`cargo build --release -p mac-loader` on `windows-latest`) and packs the kit, and it passes on every
  push to `main`, including the native-port commits.
- **Does it run on a Mac:** unknown. It should start on the free toolkit (Wine 7.7) as well as
  CrossOver 24+. The next blocker to look for is whether D3DMetal offers the D3D12 interfaces
  Mac-Loader needs (see "Unverified assumptions").
- **Biggest speed change (PR 5):** game memory is copied inside the process under Wine instead
  of through Windows calls (`MAC_LOADER_WINE_IN_PLACE`). On CrossOver 24 (Wine 9.0) every such read
  froze the whole game (thousands a frame); on newer CrossOver it still saves a system call per
  copy, and every write-back skips a wineserver request. Run
  `Start on Mac.command --check-copies` first on the Mac: it tests this under your Wine.
- **Latest RAM change (PR 6):** translated shaders' code is no longer held in RAM for the whole
  run. It is copied into one file of the run's, mapped, so macOS can drop those pages when memory
  is short instead of swapping (`MAC_LOADER_SHADER_CODE_FILE`). How many MB that is shows in the
  once-a-minute memory line.
- **What it does for speed, with no visual change:** steadier frame pacing, precise short waits
  under Wine, the game's busy-waits rest instead of holding a fast core, write tracking skips
  pages the game rewrites every frame, asset streaming runs below the game's threads and reuses
  its buffers, the shader store is mapped from disk instead of copied.
- **What still lowers the picture (your call):** the launcher writes `texture_detail = 2` (2
  levels down) and `scaling_mode = 1/2` (half render size) into `data/7952987A/settings.ini`,
  and Mac-Loader defaults texture detail to 2 on a Mac. The 30 fps cap stays. To get the full picture
  back: launcher `--textures 0`, and set `scaling_mode` back in F10 or delete that line from
  `settings.ini`. Memory may then run out on 8 GB.
- **To try it:** Actions tab, latest "Mac kit" run, download `mac-loader-mac-kit`, follow
  `docs/macos.md`. Send back `logs/play-*.log` from the first run.

---

# 📚 Reference: the detailed log

Everything below is the working record, section by section, kept for the details: file names,
the reasoning behind each change, what was checked and how. The newest native-port section is
"Done (native port, layer 4: kernel32)".

## Done
- `crates/mac-loader-gpu/src/platform.rs`: Wine / macOS detection (`wine_get_host_version`),
  `mac_defaults()` (`MAC_LOADER_MAC_DEFAULTS`), Apple-GPU and AMD-driver decisions, unit tests.
- `host.rs`: Mac GPUs shown as AMD by D3DMetal skip AMD Windows workarounds; Mac log line;
  `unified_memory()`; enhanced-barrier bit not required on Mac (`MAC_LOADER_ENHANCED_BARRIERS`);
  Present skipped while minimized on Mac.
- `cardmem.rs`: texture drop up to 3; unified-memory budget at 3/5 of the system's on Mac.
- `mac-loader-hle/settings.rs`, `mac-loader-game/settings.rs`: "3 levels down"; Mac default 2.
- `pipeline/make.rs`: AMD leave-outs via `is_amd()`; `MAC_LOADER_KEEP_DRAWN` off on Mac.
- `mac/Start on Mac.command`, `.github/workflows/mac-kit.yml`, `docs/macos.md`, README.
- (Superseded below) The launcher once forced a 60 fps cap; the cap is 30 again, from
  `MAC_DEFAULTS`.

## Done (performance pass for the 8 GB MacBook Neo)
- `mac-loader-game/settings.rs` `MAC_DEFAULTS`: only `frame_rate = 30` (the owner wants the picture,
  effects and sound at the title's own settings; an earlier pass that lowered ~60 of them was
  taken back). Applied in `mac-loader-hle/settings.rs` `load` where the file says `default`.
- `mac-loader-gpu/watch.rs` hot pages (`MAC_LOADER_WATCH_HOT`, default 100 ms on Mac): a 64 KiB page found
  written within the window of its re-arming is not re-armed for 1 s (write watch: GetWriteWatch
  without reset + ResetWriteWatch on the other written runs; guards: the block is left open,
  never in `clean`). Unit tests in `hot_tests`. Measure: fault counts / `guards` time on the
  frame line with and without `MAC_LOADER_WATCH_HOT=0`.
- `mac-loader-hle/modules/dstorage.rs`: on Mac, workers default to cores − 2 (min 2) and run at
  below-normal priority (test `worker_tests`). `dstorage/store.rs`: on Mac the cap defaults to
  24 GB and the writer's queue to 64 MiB.
- BCPack decoder looked at: allocations per call are small next to the rANS work; not changed
  without test vectors (bit-exactness).
- `mac-loader-gpu/frame.rs`: even pacing defaults on under `mac_defaults()`.
- `mac-loader-gpu/pipeline/blobs.rs`: on macOS the blob folder is `blobs-mac-<fnv(wine version,
  darwin release)>`; `VKD3D_CONFIG` is not touched on macOS.
- Launcher: only the two lines forcing 60 fps removed (`MAC_LOADER_FRAME_RATE=60`, `frame_rate = 60`).
  An older `data/7952987A/settings.ini` with `frame_rate = 60` still wins: delete that line.

## Done (memory pass)
- `mac-loader-gpu/host.rs` `unified_probe` (Mac only, `MAC_LOADER_UMA_PROBE=0` skips): logs whether
  D3DMetal opens a heap over the process's own memory (`OpenExistingHeapFromAddress`, over a
  pagefile section `OpenExistingHeapFromFileMapping`, over a range `OpenExistingHeapFromAddress1`)
  and places a buffer in it, plus CacheCoherentUMA, tiled tier and GPU upload heaps. Nothing
  goes by it yet: it decides whether a copy-free path for title buffers on a Mac is possible.
- `mac-loader-gpu/hostmem.rs`: with the Mac defaults the per-pool memory line (and the card budget
  line) is written at info level once a minute, so a plain log says where the memory went.
- `docs/macos.md` "Why it needs so much memory".

## Done (efficiency pass: less memory, steadier frames, nothing lowered)
- `mac-loader-gpu/platform.rs` `nap`: under Wine with the Mac defaults a short wait is
  `NtDelayExecution(FALSE, ..)` (Wine: `select()` in the process, microseconds) instead of
  `std::thread::sleep` (a high-resolution waitable timer: wine server, whole ms). Used by frame
  pacing (`frame.rs` `wait`), the queue value watcher (`queue.rs`, 100 µs), the GameInput poll
  and rumble threads and the SDL input loop.
- `mac-loader-gpu/framewaits.rs` `title_sleep`: a `Sleep(0)` loop from one place (next call within
  20 µs of the last return) that has gone on for 2 ms naps 100 µs a pass (`MAC_LOADER_SPIN_EASE`,
  default `mac_defaults()`); the render thread's fence-memory spin held a fast core for the
  GPU's whole frame. Tests `spin_tests` (`spin_pass`). The `MAC_LOADER_CARD_TIMES` timing moved to
  `timed_sleep`, unchanged.
- `mac-loader-gpu/pipeline/created.rs` `stored_containers`: `created-shaders.bin` mapped read-only for
  the run (`map_read_only`); `ListedShaders::stored` makes listed shaders keep slices of it
  (`Shader::container` is a `Cow<'static, [u8]>`, `shader_stored`), and the first save scans the
  mapping instead of reading the file again. A file ending in a torn record is read into memory
  instead (a save must cut that record off, and a file with a mapping open cannot be made
  shorter). `Noted::fresh_shaders` holds `Arc<Shader>`, not a copy of each container, and
  `append` writes through a 1 MiB buffer instead of gathering every body first. Test
  `appended_records_read_back_and_a_torn_one_is_written_over`.
- `shadow.rs` `memory_line`: a `shaders kept for the run` line (containers, of them mapped bytes,
  translations; `pipeline::kept`).
- `mac-loader-hle/modules/dstorage.rs` `Scratch`: per-worker reused buffers (source read and plain-read
  bounce; zlib stage before BCPack), up to 4 MiB each (`SCRATCH_KEEP`), larger requests get
  their own. Test `scratch_tests`.

## Done (PR 5: copies of game memory inside the process under Wine)
- Found in Wine's source (`dlls/ntdll/unix/virtual.c`, `server/mach.c`): up to Wine 9.10,
  `NtReadVirtualMemory` of the own process is a `read_process_memory` wineserver request; on
  macOS the server answers it with `task_suspend` of the whole process, `mach_vm_read`,
  `task_resume`. Wine 9.20 and 10.0 read the own process locally (a `memmove` under
  `__TRY` after touching each destination page). `NtWriteVirtualMemory` is a server request
  (`mach_vm_write` on macOS) in every version. Mac-Loader read write-watched heaps and the 4 MiB
  windows through `ReadProcessMemory` (`host::read_to`), wrote what shaders wrote back with
  `ReadProcessMemory` used as a write under Wine (`host::write_mapped`), and made CPU title
  copies the same way (`host::copy_mapped`). CrossOver 24 is Wine 9.0, CrossOver 25 Wine 10.0;
  Whisky and Apple's first toolkit are Wine 7.7 (which cannot run Mac-Loader at all, see the
  compatibility check).
- `safecopy.rs` `wine`: those copies are made with a second `rep movsb` routine
  (`mac_loader_copy_wine`) whose faults (access violation, in-page error, guard page) go to its
  failure return, then the old kernel path runs unchanged. Only where each title side lies in
  one title reservation (`regions::in_title_reserved`, a new set of every `XMemVirtualAlloc`
  range: never a thread stack), and with each title side held against the runtime's remaps
  (`watch::title_memory_reading_now`; a remap under way sends the copy the old way).
  `MAC_LOADER_WINE_IN_PLACE` (default `mac_defaults()` under Wine; `1` any Wine; `0` off). Counted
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
- `mac-loader-shader` `HostShader::dxil` is now `Cow<'static, [u8]>`. `pipeline.rs` `keep_code`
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
- `MAC_LOADER_SHADER_CODE_FILE=0` (or `off`) keeps the code in memory.
- The shader cache keys on the translator's sources while `translation-manifest.txt` is stale
  (it already was on `main`); `HostShader`'s field type changed, so a cache from an older build
  is translated once more. The owner has not run the game yet: no cost there.

## Done (no CrossOver: Mac-Loader on Wine 7.7 / 8.0, the free Game Porting Toolkit build)
- **What the free toolkit is.** Gcenx's Homebrew cask `game-porting-toolkit` 3.0-3 is built
  from `apple/homebrew-apple` commit 2bc4428, whose formula is still `version "1.1"` on
  `crossover-sources-22.1.1` (Wine 7.7); its patches add no placeholder code. The cask puts
  `wine64` in `/Applications/Game Porting Toolkit.app/Contents/Resources/wine/bin`. Gcenx's
  `wine-stable` (11.0) and `wine@devel` (11.2x) are upstream Wine without D3DMetal.
- **How it was checked.** mac-loader.exe was linked here for `x86_64-pc-windows-gnu` (stand-in
  objects for the C++ allocator) and its import table (359 functions, 25 DLLs) compared with
  upstream Wine 7.7's `.spec` export lists and its API-set schema
  (`scratchpad` script, not in the repo). Six problems: `MapViewOfFile3`, `UnmapViewOfFile2`,
  `DiscardVirtualMemory`, `SetProcessInformation` absent (the loader would refuse mac-loader.exe);
  `ProcessPrng` in `bcryptprimitives.dll`, which Wine has only from 9.0 (Rust's standard
  library imports it); `RoOriginateErrorW` a stub. After the changes below every import
  resolves but that stub, which Mac-Loader no longer calls under Wine.
- **Changes.**
  - `platform::placeholder_calls` looks `MapViewOfFile3` / `UnmapViewOfFile2` up and probes
    them once; `MAC_LOADER_PLACEHOLDERS=0` turns them off (to try the other path on Windows).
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

## Done (native port, layer 1: `crates/mac-loader-native`)
The Windows platform Mac-Loader's runtime and the title's code stand on, rebuilt over POSIX, for an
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
  patching (on Windows `mac-loader-loader` rewrites them).
- `teb`: TEB/PEB at `gs` (Linux `arch_prctl`; macOS the two TSD slots reserved for Windows
  code at `gs:[0x30]`/`gs:[0x58]`, as Wine does), per-thread TLS, TLS callbacks, TLS slots,
  title threads.
- `process` and `shared`: a title started as Windows starts a process (PEB, TLS index 0,
  fault handlers, `KUSER_SHARED_DATA` at `0x7ffe0000`, `DLL_PROCESS_ATTACH`, the entry point
  on a thread with the exe's stack reserve).
- `exception`: signals become Windows exceptions dispatched on the faulting thread's stack
  (outside the handler); vectored handlers, `RtlVirtualUnwind`, `__C_specific_handler`,
  `RtlUnwindEx`, `RaiseException`, `RtlCaptureContext`/`RtlRestoreContext` (resumes without
  touching the System V red zone, so Mac-Loader's own code can be resumed by its vectored handlers).
- Test exe: `crates/mac-loader-native/tests/fixtures/title.c`, built freestanding by `build.sh`
  there (clang + lld-link, no Windows SDK), checked in as `title.exe`.
- Not done then: the title's CRT imports (now layer 2, below), `mac-loader-hle`/`mac-loader-gpu` off the
  `windows` crate, Metal. See `docs/native-macos.md`.

## Done (native port, layer 2: the title's C runtime, `crates/mac-loader-native/src/crt`)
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
- Hooks for Mac-Loader: `set_path_mapper` (title paths to host paths; by default only `\` to `/`),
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

## Done (native port, layer 3: a Windows program runs natively)
- `crates/mac-loader-native/tests/fixtures/hello.c` → `hello.exe` (built by `build.sh`, which now makes
  one import library per C runtime DLL, the functions both fixtures use; `title.exe` came out
  byte-identical). It imports only the C runtime and starts as an MSVC program does.
- `crates/mac-loader-native/examples/run.rs`: `cargo run -p mac-loader-native --example run -- <exe> [args]`
  loads a program, binds its imports with `crt::bind`, runs it and exits with its code; imports
  it cannot bind are listed and the program is not started (exit 3).
- `crates/mac-loader-native/tests/run_example.rs` (3 tests) runs the built example on `hello.exe` and
  checks every output line and the exit codes; CI runs `hello.exe` as a step on Linux and on the
  Mac, so its output is in the logs. On Linux: works, 69 tests pass, also in release.
- Next for real programs was a `kernel32`/`ntdll` layer (every MSVC program's start-up imports
  some: `GetModuleHandleW`, `QueryPerformanceCounter`, `IsProcessorFeaturePresent`, ...): done,
  see the next section.

## Done (native port, layer 4: kernel32, `crates/mac-loader-native/src/kernel32`)
The Windows API itself: 468 names (415 functions and 53 ntdll `Rtl*`/`Nt*` names for the same
ones), 7,087 lines with tests. `kernel32::bind` answers for `kernel32`, `kernelbase`, `ntdll`
and every `api-ms-win-core-*` set by name; `mac_loader_native::bind` tries the C runtime first, then
kernel32. Plain-words tour above ("kernel32 in plain words").
- **Shared state with the C runtime:** `crt/runtime.rs` now exposes `exit_process` (flush, then
  end), `command_line`, `program`, `env_get`/`env_set`/`env_all`; `crt.rs` re-exports them with
  the string helpers (`utf16_to_utf8`, `wide`, case tables) and `flush_all`/`host_path`.
- **`teb.rs`:** `thread_id()` gives Windows-style ids (from `0x100`, step 4) from a thread-local
  set by `new_thread_id()`; a thread started by `CreateThread` takes its id with
  `adopt_thread_id(id)` so the creator can return it before the thread runs.
- **`process.rs`:** the process heap comes from `kernel32::process_heap()` (so `GetProcessHeap`
  and the PEB agree), and the entry point runs through `kernel32::run_guarded`, so `ExitThread`
  and `ExitProcess` work from the main thread.
- **Locks (`sync.rs`, `park.rs`):** critical sections keep Windows' layout (`LockCount` -1 when
  free, `OwningThread`, recursion count, spin count up to 4000); SRW locks are one word (bit 0
  exclusive, readers in steps of 2); condition variables a generation counter (a wake wakes all
  and each sleeper re-checks); `InitOnce` states 0/1/2; SList with a lock per header. Waiting is
  `park::wait(addr, still_true, timeout)` on 128 address stripes with SeqCst fences, so a wake
  between the check and the sleep is never lost.
- **Objects (`object.rs`):** one `WAIT` mutex and one `CHANGED` condvar (notify_all); each object
  has `ready()` and `acquire()`, and `WaitForMultipleObjects` with `bWaitAll` takes all only when
  all are ready. Results: `WAIT_OBJECT_0 + i`, `WAIT_TIMEOUT` (0x102), `WAIT_FAILED`
  (a mutex whose owner exits is not reported as abandoned). Named objects are found by name within the process (`ERROR_ALREADY_EXISTS` on
  reuse).
- **Threads (`thread.rs`):** stacks of at least 1 MiB, rounded to 64 KiB; a new thread adopts its
  id, waits while created suspended, sets up its TEB, runs the program's TLS callbacks with
  `DLL_THREAD_ATTACH`, runs the start routine under `run_guarded` (which runs the fiber-local
  storage callbacks when it ends), then the TLS callbacks with `DLL_THREAD_DETACH`, and marks
  itself done. `call_guarded`/`leave_guarded` are naked
  System V functions that save and restore rbp, rbx, r12 to r15 and the stack pointer. FLS has
  4,080 slots with generation numbers (odd: allocated), so a slot freed and taken again does not
  run an old callback.
- **Memory (`memory.rs`):** `VirtualAlloc2` honours address requirements through
  `vm::allocate_in`; heaps put a 16-byte header with the size before each block from `malloc`;
  private heaps track their blocks so `HeapDestroy` frees them all; `LocalAlloc`/`GlobalAlloc`
  and ntdll's `RtlAllocateHeap` family are aliases.
- **Files (`file.rs`):** a handle holds an fd (closed on drop when the handle owns it), the path and delete-on-close.
  `CreateFile` dispositions 1 to 5, folders with `FILE_FLAG_BACKUP_SEMANTICS`, `O_CLOEXEC`
  always; overlapped `ReadFile`/`WriteFile` use the OVERLAPPED offset with `pread`/`pwrite` and
  complete at once (status, byte count, event); std-handle writes flush the C runtime's buffers
  first, so output from both stays in order. `FindFirstFile` matches Windows wildcards
  case-insensitively (`*.*` matches names without dots) and lists `.` and `..`. Share modes are
  accepted and not enforced.
- **System (`system.rs`):** calendar maths by Howard Hinnant's civil-date algorithms; local time
  from `tm_gmtoff`; `GetSystemInfo` says x64 with the host's processor count and 64 KiB
  allocation granularity; `GlobalMemoryStatusEx` reads the physical page count from
  `KUSER_SHARED_DATA` when it is mapped; the version is 10.0.19041; `ExitProcess` runs the
  program's TLS callbacks with `DLL_PROCESS_DETACH`, then ends through the C runtime.
  `SetUnhandledExceptionFilter` hands the program's filter to `exception`.
- **Text (`text.rs`):** `MultiByteToWideChar`/`WideCharToMultiByte` with
  `MB_ERR_INVALID_CHARS`/`WC_ERR_INVALID_CHARS` (`ERROR_NO_UNICODE_TRANSLATION`) for UTF-8,
  1252, Latin-1 and ASCII; `CompareString*` (ordinal exactly, linguistic approximately: letters
  without case first, then lower before upper); `LCMapString`; en-US for every locale query;
  `FormatMessage` with inserts, `FORMAT_MESSAGE_ALLOCATE_BUFFER`, and a table of common system
  messages (others: error 317, as Windows answers for a message it does not have).
- **Tests:** 17 in `kernel32/tests.rs`, and `tests/fixtures/winapi.c` → `winapi.exe` (10 KB, 64
  kernel32 imports) run by `tests/run_example.rs`, which checks all 13 output lines and that
  `--exit 5` ends the process with 5 through `ExitProcess`. CI runs `winapi.exe` as a step on
  Linux and on the Mac.
- **Verified (Linux):** 87 tests (83 unit, 4 integration) pass in debug and release; 30 runs of the
  whole suite in a row and 45 runs of `winapi.exe` (30 release, 15 debug) without a failure;
  clippy is clean for Linux and `x86_64-apple-darwin` (`aarch64-apple-darwin` only shows the older
  `set_image_protection` warning); the crate still checks for Windows.
- **Verified (Mac):** CI on an Apple silicon runner under Rosetta at `3e1e9bf`: 87 of 87 tests,
  single-threaded and in parallel, and both programs with the same output as on Linux.

## Done (native port, layer 5: the rest of the Windows API, DLLs, Mac tuning)

Commits `66b1ede` (the API), `7821fd7` (tuning and unit tests), `11a5a6b` (DLL fixture, image
relocation rule). Plain-words tour above ("New this round").

- **Waits** (`object.rs`): the global wait lock now holds a list of (object key, waiting thread);
  each `ThreadState` has its own `wake` condition variable and an APC queue. `changed(key, f)`
  makes a change under the lock and wakes only that key's waiters. `wait()` settles the thread's
  QoS, registers once, and on `WAIT_IO_COMPLETION` runs the APCs after dropping the lock.
  `QueueUserAPC`, `QueueUserAPC2`, `SleepEx`, the `…Ex` waits.
- **Timers** (`timer.rs`): one "Mac-Loader timers" host thread with a `BTreeMap<(Instant, id), Task>`;
  `schedule`/`cancel`; `due_instant` (negative = relative 100 ns units, positive = absolute
  FILETIME). Waitable timers re-arm by generation, so a `SetWaitableTimer` during a firing wins.
  Timer queues run callbacks on the pool and implement all three `DeleteTimerQueueTimer`
  completion modes.
- **Thread pool** (`pool.rs`): workers are Windows threads (TEB, `DLL_THREAD_ATTACH`), never exit
  once made, start at the processor count and grow by one per 10 ms of starvation (at most 512).
  Pool objects are `Arc` pointers registered in a live map (pointer → type), so a stale or wrong
  handle is refused instead of crashing. Cleanup groups, instance actions, private pools (their
  limits are accepted, not enforced), pool waits and timers, pool I/O, `TrySubmitThreadpoolCallback`,
  `QueueUserWorkItem`, `RegisterWaitForSingleObject`/`UnregisterWait(Ex)`, the `Tp*` ntdll names.
- **Completion ports** (`port.rs`) and file completion (`file.rs`): `Completion::{Port, Pool}` per
  file; a successful overlapped operation posts unless the event's low bit is set or
  `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS` is on; an operation that fails at once posts nothing.
  `ReadFileEx`/`WriteFileEx` fill the `OVERLAPPED` (not its event) and queue the routine; a read
  at the end reports `ERROR_HANDLE_EOF` to the routine.
- **Mappings** (`mapping.rs`): all the `CreateFileMapping*`, `OpenFileMapping*`, `MapViewOfFile*`
  (including `3` and `Numa2` with placeholders), `UnmapViewOfFile*`, `FlushViewOfFile`;
  `SEC_IMAGE` refused with `ERROR_NOT_SUPPORTED`; offsets must be 64 KiB multiples
  (`ERROR_MAPPED_ALIGNMENT`); an empty file without a size is `ERROR_FILE_INVALID`.
- **Resources** (`resource.rs`): data directory 2 of the mapped image, names upper-cased, ids,
  `#123`; language order as Wine's `find_entry` with en-US as the user and system language.
- **DLLs** (`module.rs`, `teb.rs`, `process.rs`, `system.rs`, `lib.rs`): `load_locked` maps a DLL
  and its imports with a per-image cache of dependencies; `attach_pending` runs TLS callbacks and
  `DllMain` in load order; `free_locked` detaches, unregisters TLS, unmaps and releases
  dependencies; `bind_dll` lets `mac_loader_native::bind` load a program's DLL at import time;
  `register_dll_tls` gives import-time DLLs TLS indices after the program's own (index 0);
  `attach_dlls` runs their `DllMain` on the main thread before the program's TLS callbacks
  (a FALSE ends the start with `STATUS_DLL_INIT_FAILED`); `detach_dlls` runs at `ExitProcess`.
  `teb::register_dll_entry` keeps the entry points told of threads (attach before the TLS
  callbacks, detach after them, last loaded first). The `run` example adds the program's folder
  to the search path.
- **C runtime:** `_beginthreadex`, `_beginthread` (its handle closes itself at thread end),
  `_endthreadex`, `_endthread`, over `kernel32::create_thread`.
- **Tuning:** `thread::host_priority`/`settle_priority`/`service_thread_priority`, SRW spinning
  (`sync::spin_until`, 1,024 rounds, not on one processor), `[profile.release.package.mac-loader-native]
  codegen-units = 1`.
- **Tests:** +8 on Linux (2 resource, priorities map, completion ports, file mappings, pool work
  and timer queues, APCs, `everything.exe`), +1 on a Mac (QoS read back). 95 on Linux, debug and
  release; clippy clean for Linux and `x86_64-apple-darwin`; Windows check clean.

## Done (native port, layer 5 follow-ups: the first Mac run, abandoned mutexes)

- **Docs** (`eded9f6`): README "Running without Wine" status section, this file's new-round
  section and field notes, `docs/native-macos.md` for the new kernel32 parts.
- **First Mac run of the round** (run `48384707515`, `11a5a6b`): cancelled twice with zero steps
  (no Apple silicon runner: "The job was not acquired by Runner of type hosted even after
  multiple attempts"), then ran on the third try: 90 of 91 library tests passed. The failure was
  `a_thread_runs_at_the_qos_its_priority_asks_for`'s expectation (left `[33, 25, 17, 9, 9, 9]`,
  expected `[…, 9, 9, 25]`); fixed in `c50fb30` (sequence now 2, 0, -1, -2, 0, background on,
  background off). The job stops at the first failing step, so the integration tests and the
  three programs did not run on the Mac that time.
- **Abandoned mutexes** (`ecdc0a8`): `Mutant.abandoned`; `ThreadState.mutexes` (weak references
  to the mutexes a thread owns: added when a wait takes a free mutex or `CreateMutex` makes one
  owned, removed by the last `ReleaseMutex`); `object::abandon_mutexes` runs from
  `ThreadState::finish` (after `DLL_THREAD_DETACH`, so a DLL can still release them) and frees,
  marks and wakes each still-owned one under `changed`. `acquire` returns whether it took an
  abandoned mutex, and `wait` returns `WAIT_ABANDONED_0` (0x80) plus the index. Lock order: the
  wait lock before a thread's mutex list. Pool waits map `WAIT_ABANDONED_0` to `WAIT_OBJECT_0`.
  Threads that are not started by `CreateThread` (the main thread, pool workers) do not abandon
  anything: the main thread ending is the process ending, and workers never end.
- **Tests:** +1 (`a_mutex_whose_owner_ends_is_abandoned`: take and leave, wait-all index 0x81,
  created owned). 96 on Linux (97 on a Mac), debug and release, 20 full library runs in a row;
  clippy clean for Linux and `x86_64-apple-darwin`; Windows check clean.

## Native macOS: what builds today (no Wine)
Checked with `cargo check --target x86_64-apple-darwin` (clang standing in for Apple's C
compiler) and `aarch64-apple-darwin`:
- Builds: `mac-loader-core`, `mac-loader-formats`, `mac-loader-pe`, `mac-loader-tracy`, `mac-loader-pipeline`, `mac-loader-shader`
  (the 47k-line shader translator) and now `mac-loader-game` (it used `tracing` without depending
  on it off Windows; fixed). On aarch64 `blake3`'s C code needs Apple's SDK headers.
- Fails: `mac-loader-loader` (5 errors: the TLS callback section is a PE section name, SEH-based
  console-instruction emulation, Windows path encoding), and `mac-loader-hle`, `mac-loader-gpu`, `mac-loader`
  (the `windows` crate itself does not build off Windows).
- What a real port needs: a Metal back end for `mac-loader-gpu` (117k lines of D3D12; Apple's Metal
  Shader Converter can turn mac-loader-shader's DXIL into Metal IR, so the translator could stay),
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
- **Wine 9.0 or newer was required (no longer: see "Done (no CrossOver)").** The title's memory (`mac-loader-hle` xmem) is reserved with
  `VirtualAlloc2` (`MEM_RESERVE_PLACEHOLDER`, address requirements) and its physical pages
  mapped with `MapViewOfFile3` (`MEM_REPLACE_PLACEHOLDER`), split and joined with
  `MEM_PRESERVE_PLACEHOLDER` / `MEM_COALESCE_PLACEHOLDERS`. Wine 9.0 and 10.0 have all of it.
  Wine 8.0 (CrossOver 23) has no placeholder support in `ntdll` and ignores extended
  parameters in `NtMapViewOfSectionEx`. Wine 7.7 (Whisky, Apple's first toolkit) ignores every
  extended parameter of `NtAllocateVirtualMemoryEx` and does not export `MapViewOfFile3` or
  `UnmapViewOfFile2` at all. Added then: the launcher stopped on a Wine before 9.0 and Mac-Loader
  printed `host problem`; both are gone now that Mac-Loader maps memory without placeholders there
  (the launcher still reads the version; Mac-Loader still probes and prints a `host note`).
- **CPU under Rosetta.** No compile-time CPU flags (`.cargo/config.toml`, workflow); the one
  AVX2 routine in Mac-Loader (`shadow.rs` `changed_runs_avx2`) is behind `is_x86_feature_detected!`.
  The title itself is built for Zen 2: Mac-Loader now prints `host problem` at start when the CPU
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
- `MAC_LOADER_GUARD_HOT`, `MAC_LOADER_WINE_NO_SPARSE`, `MAC_LOADER_LOOP_EXIT`, `MAC_LOADER_JOIN_EDGES` are documented in
  `docs/environment-variables.md` but do not exist in this fork's code.
- Deflating kept shader containers and translations in memory: dropped. zlib-rs on LLVM bitcode
  (the DXIL format) measured 1.36x at level 1 and 1.5x at level 6; macOS compresses cold
  anonymous pages itself; and every pipeline's blob name hashes its DXIL, so each start would
  inflate every translation. Mapping the stored containers (above) frees more for less.
- Texture detiling (`mac-loader-formats` `Layout::walk`): already copies precomputed runs per row, as
  fixed-size chunks where the runs allow; a GPU kernel for it would be a project of its own.

## Verified
- `cargo check --target x86_64-pc-windows-msvc --workspace --all-targets` passes (no new warnings;
  the app's build script needs `dxc`, given a stub here), also `-p mac-loader-gpu --features
  diagnostics --tests`; `cargo clippy` adds nothing in the changed code.
- `platform.rs` tests pass (run on Linux by including the file in a scratch crate); so do the
  efficiency pass's `spin_tests`, the append test and `scratch_tests` (same way).
- Launcher: `bash -n` and shellcheck (style warnings only). The Mac kit workflow (release
  build of `mac-loader.exe`, the copy check tool, SDL3, the zipped kit with the launcher) passed on
  `main` at `7c9148d`, `04bf56c` and `7be4f5f`, and on PR 6's commits; a kit is about 12 MB.
- Re-checked on `main` at `7c9148d` (8 December): `cargo check --target x86_64-pc-windows-msvc
  --workspace --all-targets` passes with only the old warnings; `cargo clippy` findings in the
  files changed since PR 3 are all on lines from upstream commits.

- PR 5: `cargo check` of the workspace and of `mac-loader-gpu --features diagnostics --tests`
  pass with only the old warnings; clippy adds nothing on the changed lines. The check tool
  builds for `x86_64-pc-windows-gnu` and checks for `-msvc`. It could not be run here: Wine
  9.0 installs in this container but aborts in its own loader (`free(): invalid pointer`)
  before any Windows code runs. Nothing of PR 5 has run under Wine yet.

- PR 6: `cargo check` of the workspace (all targets) and of `mac-loader-gpu --features diagnostics
  --tests` pass with only the old warnings; clippy adds nothing on the changed lines. A scratch
  test on Linux runs `Arena::keep`'s own code with the mapping calls replaced by memory: copies
  16-byte aligned, a chunk filled exactly, the next one opened and the old one flushed, a thing
  bigger than a chunk in a chunk of its own (64 KiB multiple), nothing kept past the cap.
  `mac-loader-shader` unit tests pass on Linux. Nothing of PR 6 has run under Wine or on a Mac,
  including the placeholder probe and the CPU line.

- No CrossOver work: `cargo check` of the workspace (all targets) and of `mac-loader-gpu` /
  `mac-loader-hle` with `diagnostics --tests` pass with only the old warnings; clippy is clean on
  the changed lines. A linked mac-loader.exe's imports all resolve against upstream Wine 7.7's
  export lists (above). The `bcryptprimitives.dll` stand-in builds and exports `ProcessPrng`.
  Launcher dry runs pass. Nothing of it has run under Wine or on a Mac.

## Unverified assumptions
- No CrossOver work: that the toolkit's CrossOver 22.1.1 Wine exports what upstream 7.7 does
  (it is a patched fork; the check used upstream's lists); that D3DMetal 3.0's `d3d12.dll`
  works with Mac-Loader the way CrossOver's does; that `FILE_MAP_WRITE` views and plain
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
- Shader clean-up passes (`MAC_LOADER_SHADER_OPT`) already default to all passes.
- The CPU fast paths in `perf_flags.rs` already default on.
- Debug checks (`MAC_LOADER_HEAP_CHECK`, `MAC_LOADER_KEPT_CHECK`, `MAC_LOADER_GPU_TIMING`, object names)
  already default off.
- Thread placement (`MAC_LOADER_CORES`) binds only when the host reports different core classes.
  macOS ignores hard affinity, so it should have no effect there; check the log line.
