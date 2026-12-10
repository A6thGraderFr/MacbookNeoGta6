//! Runs a Windows x64 console program natively, without Wine: maps it with
//! mac-loader-native's loader, binds its imports to mac-loader-native's C runtime and
//! Windows API (`kernel32`), starts it as Windows starts a process, and
//! exits with its exit code.
//!
//! ```text
//! cargo run -p mac-loader-native --example run -- crates/mac-loader-native/tests/fixtures/hello.exe [arguments...]
//! ```
//!
//! On a Mac, build it for Intel (Rosetta runs it, and the program's code):
//!
//! ```text
//! cargo run -p mac-loader-native --target x86_64-apple-darwin --example run -- crates/mac-loader-native/tests/fixtures/hello.exe
//! ```
//!
//! DLLs of the program's own (not Windows') are loaded from its folder,
//! their `DllMain` run before its code. A program that imports a function
//! nothing provides (a system DLL mac-loader-native lacks, say `user32.dll`'s)
//! is refused before any of it runs, with the list of what is missing.

#[cfg(all(unix, target_arch = "x86_64"))]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;

    use mac_loader_native::{bind, crt, process};
    use mac_loader_pe::ImportSymbol;

    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: run <program.exe> [arguments...]");
        return ExitCode::from(2);
    };
    let rest: Vec<String> = args.collect();
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("run: cannot read {path}: {e}");
            return ExitCode::from(2);
        }
    };

    let name = std::path::Path::new(&path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned());
    // The program's own DLLs are looked for beside it, as on Windows.
    if let Some(dir) = std::path::Path::new(&path).parent() {
        mac_loader_native::kernel32::add_dll_directory(if dir.as_os_str().is_empty() { std::path::Path::new(".") } else { dir });
    }
    crt::set_command_line(&name, &rest.iter().map(String::as_str).collect::<Vec<_>>());

    let mut missing = Vec::new();
    let mut bind = |dll: &str, symbol: &ImportSymbol| {
        bind(dll, symbol).unwrap_or_else(|| {
            missing.push(format!("{dll}!{symbol}"));
            unbound as *const () as usize
        })
    };
    let title = match process::load(&bytes, process::Options::default(), &mut bind) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("run: cannot load {path}: {e}");
            return ExitCode::from(3);
        }
    };
    if !missing.is_empty() {
        eprintln!("run: {path} imports {} function(s) mac-loader-native does not provide yet:", missing.len());
        for m in &missing {
            eprintln!("    {m}");
        }
        return ExitCode::from(3);
    }

    // SAFETY: every import is bound to mac-loader-native's functions.
    let code = match unsafe { title.run() }.map(std::thread::JoinHandle::join) {
        Ok(Ok(code)) => code,
        Ok(Err(_)) => {
            eprintln!("run: the program's thread panicked");
            return ExitCode::from(4);
        }
        Err(e) => {
            eprintln!("run: cannot start {path}: {e}");
            return ExitCode::from(4);
        }
    };
    // A program normally ends through `exit`; one whose entry point
    // returns ends the same way: its `atexit` functions, then stdio flushed.
    let exit = crt::resolve("exit").expect("the C runtime has exit");
    // SAFETY: the C runtime's `exit`.
    let exit: unsafe extern "win64" fn(i32) -> ! = unsafe { std::mem::transmute(exit) };
    // SAFETY: as above.
    unsafe { exit(code as i32) }
}

/// What an import mac-loader-native does not provide is bound to (the load is
/// refused before any of the program runs, so this is never reached).
#[cfg(all(unix, target_arch = "x86_64"))]
extern "win64" fn unbound() -> ! {
    eprintln!("run: the program called a function mac-loader-native does not provide");
    std::process::abort()
}

#[cfg(not(all(unix, target_arch = "x86_64")))]
fn main() {
    eprintln!("run: mac-loader-native runs Windows programs on x86-64 macOS and Linux only");
}
