//! The `run` example runs a Windows program natively, as a user would run
//! it: `hello.exe` (tests/fixtures/hello.c, the C runtime), `winapi.exe`
//! (tests/fixtures/winapi.c, the Windows API) and `everything.exe` (its own
//! DLLs, resources, timers, completion ports, the thread pool), each in a
//! process of its own, their output and exit codes checked. (`cargo test` builds the examples
//! first.)

#![cfg(all(unix, target_arch = "x86_64"))]

use std::path::PathBuf;
use std::process::{Command, Output};

/// The built `run` example: `target/<profile>/examples/run`, next to this
/// test's `target/<profile>/deps/`.
fn example() -> PathBuf {
    let me = std::env::current_exe().unwrap();
    let profile = me.parent().and_then(|deps| deps.parent()).unwrap();
    let run = profile.join("examples").join("run");
    assert!(run.exists(), "{} is not built: run `cargo test -p mac-loader-native` (it builds the examples)", run.display());
    run
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn run(program: &str, args: &[&str]) -> Output {
    Command::new(example()).arg(fixture(program)).args(args).output().unwrap()
}

#[test]
fn a_windows_program_runs_natively_from_start_to_exit() {
    let out = run("hello.exe", &["one", "two words"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines[0], "Hello from a Windows x64 program, running natively: no Wine, no Windows.");
    assert_eq!(lines[1], "argv (3): [hello.exe] [one] [two words]");
    assert_eq!(lines[2], "qsort with the program's own comparator: 1 3 7 19 42 64 88");
    assert_eq!(lines[3], "malloc + strcpy_s + strcat_s: \"the heap and the secure string functions\" (40 characters)");
    assert_eq!(lines[4], "printf: -9000000000 | 0xdeadbeef | 1.4142135624 | 6.022141e+23 | wide text |  99.5%");
    assert_eq!(lines[5], "rand after srand(1): 41 18467 (the numbers Windows gives)");
    assert!(lines[6].starts_with("time: 20") && lines[6].ends_with(" UTC"), "{}", lines[6]);
    assert!(lines[7].starts_with("getenv(\"HOME\"): "), "{}", lines[7]);
    // Its own __except caught a real segfault, as a Windows access violation.
    assert_eq!(lines[8], "SEH: __except caught the null-pointer write (exception code 0xc0000005)");
    // exit() ran its atexit function, then flushed stdout.
    assert_eq!(lines[9], "atexit: goodbye from the Windows side");
    assert_eq!(lines.len(), 10);
}

#[test]
fn the_programs_exit_code_is_the_processes() {
    assert_eq!(run("hello.exe", &["--exit", "7"]).status.code(), Some(7));
    assert_eq!(run("hello.exe", &["--exit", "0"]).status.code(), Some(0));
    // Through ExitProcess, from the program's own thread.
    assert_eq!(run("winapi.exe", &["--exit", "5"]).status.code(), Some(5));
}

#[test]
fn a_program_using_the_windows_api_runs_natively() {
    let out = run("winapi.exe", &[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let expected = [
        "winapi.exe: the Windows API, natively (kernel32 without Windows)",
        "thread id is a multiple of 4: yes",
        // Odd threads ended through ExitThread, from inside their function.
        "threads: 4 x 10000 increments under a critical section = 40000; exit codes 100 101 102 103",
        "SRW lock + condition variable: consumed 100 items, sum 5050",
        "events and semaphores: a wait before the signal timed out (WAIT_TIMEOUT); 3 threads got through; \
         InitOnce ran 1 time(s)",
        "TLS: this thread 111, the other 222; FLS callback at its exit got 333",
        // The program's own __except caught the write to a page it made
        // read-only, as an access violation.
        "VirtualAlloc: reserved 1 MiB, committed 64 KiB, byte 42; read-only page faulted into __except (0xc0000005), \
         region 0x1000 bytes",
        "heaps: zeroed yes, HeapSize 100 then 1000 after HeapReAlloc; a private heap of 1000 blocks destroyed: yes",
        "files: wrote 10 bytes, read \"file\" at offset 6, size 10; FindFirstFile found it: yes; deleted (error 2)",
        "modules: GetModuleHandle(NULL) is the image: yes; kernel32 starts with MZ: yes; GetProcAddress works: yes; \
         LoadLibrary(d3d12.dll) fails with 126",
        "text: \"h\u{e9}llo\" is 6 UTF-16 units and 7 UTF-8 bytes (NULs counted); ABC vs abc ignoring case: equal",
        "system: page 4096, granularity 65536, QPC 10000000 Hz; Sleep(30) took 30 ms or more: yes; \
         environment: set by the program",
        "ExitProcess(0)",
    ];
    let lines: Vec<&str> = stdout.lines().collect();
    for (i, want) in expected.iter().enumerate() {
        assert_eq!(
            lines.get(i).copied(),
            Some(*want),
            "line {i}; stdout:\n{stdout}"
        );
    }
    assert_eq!(lines.len(), expected.len(), "stdout:\n{stdout}");
}

#[test]
fn imports_mac_loader_native_lacks_are_listed_not_run() {
    // title.exe imports the tests' host.dll as well as the C runtime.
    let out = run("title.exe", &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(3), "{stderr}");
    assert!(stderr.contains("imports 3 function(s) mac-loader-native does not provide yet"), "{stderr}");
    assert!(stderr.contains("host.dll!host_add"), "{stderr}");
    assert!(out.stdout.is_empty());
}

#[test]
fn a_program_with_its_own_dlls_runs_natively() {
    let out = run("everything.exe", &[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let expected = [
        "everything.exe: the rest of the Windows API, natively (DLLs, resources, timers, ports, the pool)",
        // plugin.dll, which the program imports, was loaded from beside it
        // and started before the program, and hears of threads.
        "plugin.dll (imported): version 3; DllMain told of the process 1 time(s), as an import: yes",
        "plugin.dll heard of a thread starting and ending: 1 and 1",
        "extra.dll (LoadLibrary): extra_twice(21) = 42; GetModuleHandle(\"EXTRA.DLL\") finds it: yes; \
         its file name ends in extra.dll: yes; GetProcAddress(not_there) fails with 127",
        "FreeLibrary(extra.dll): its DllMain heard of it: yes; GetModuleHandle then fails with 126; \
         plugin.dll, which it shared, stays: yes",
        "refuse.dll's DllMain says no: LoadLibrary fails with 1114; a DLL that is not there fails with 126",
        "resources: GREETING \"Hello from a resource\" (21 bytes); in German \"Hallo aus einer Ressource\"; \
         in French: none (1815); #101 of type \"text\": \"an integer id, a custom type\"",
        "plugin.dll loaded for its resources: handle's low bits 2; PLUGINDATA \"data inside plugin.dll\"",
        "waitable timer: its routine ran in an alertable SleepEx (WAIT_IO_COMPLETION, argument 7); \
         periodic, signaled 3 times",
        "QueueUserAPC to a thread waiting alertably: ran on that thread: yes; its wait returned WAIT_IO_COMPLETION",
        "completion port: 100 packets from 4 threads, keys summing to 4950; an overlapped write and read came \
         back as packets: key 7 and 7, 10 and 4 bytes (\"6789\"), their OVERLAPPEDs: yes; empty: FALSE with 258",
        "ReadFileEx: its routine ran in SleepEx (WAIT_IO_COMPLETION) with error 0 and 4 bytes (\"2345\")",
        "thread pool: 100 work callbacks, numbered as they ran, sum to 5050; a wait callback saw WAIT_OBJECT_0, \
         a timed-out one WAIT_TIMEOUT; RegisterWaitForSingleObject's callback was told it timed out: yes",
        "file mappings: two views of one named mapping share memory: yes; a view of the file reads \
         \"0123456789\"; a view at offset 0x1000 fails with 1132",
        "_beginthreadex: ended through _endthreadex(77), exit code 77; _beginthread's thread ran: yes",
        "priorities: HIGHEST set, then GetThreadPriority 2; background mode on and off: yes; for another \
         thread: 87; priority 99: 87",
        "ExitProcess(0)",
    ];
    assert_eq!(stdout.lines().collect::<Vec<_>>(), expected, "stderr:\n{stderr}");
}
