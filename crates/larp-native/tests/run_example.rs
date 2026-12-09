//! The `run` example runs a Windows program natively, as a user would run
//! it: `hello.exe` (tests/fixtures/hello.c, the C runtime) and `winapi.exe`
//! (tests/fixtures/winapi.c, the Windows API) each in a process of its own,
//! their output and exit codes checked. (`cargo test` builds the examples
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
    assert!(run.exists(), "{} is not built: run `cargo test -p larp-native` (it builds the examples)", run.display());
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
fn imports_larp_native_lacks_are_listed_not_run() {
    // title.exe imports the tests' host.dll as well as the C runtime.
    let out = run("title.exe", &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(3), "{stderr}");
    assert!(stderr.contains("imports 3 function(s) larp-native does not provide yet"), "{stderr}");
    assert!(stderr.contains("host.dll!host_add"), "{stderr}");
    assert!(out.stdout.is_empty());
}
