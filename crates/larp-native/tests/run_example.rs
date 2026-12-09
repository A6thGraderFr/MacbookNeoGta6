//! The `run` example runs a Windows program natively, as a user would run
//! it: `hello.exe` (tests/fixtures/hello.c) in a process of its own, its
//! output and exit code checked. (`cargo test` builds the examples first.)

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
