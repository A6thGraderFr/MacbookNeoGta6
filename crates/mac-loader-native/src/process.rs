//! Brings a title up on the native layers, the way Windows starts a
//! process: map the executable, make the PEB, give its static TLS index 0,
//! take faults as exceptions, map `KUSER_SHARED_DATA`, then run its TLS
//! callbacks (`DLL_PROCESS_ATTACH`) and its entry point on a thread with
//! the stack its headers ask for.
//!
//! What the title's imports are bound to is the caller's: Mac-Loader's runtime
//! decides that, as it does on Windows.

use mac_loader_pe::ImportSymbol;

use crate::exception::signal;
use crate::image::{Image, ImageError, Placement};
use crate::{shared, teb};

/// How to start the title.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub placement: Placement,
    /// What the PEB and `KUSER_SHARED_DATA` report.
    pub processors: u32,
    pub physical_pages: u32,
    /// Map `KUSER_SHARED_DATA` at `0x7ffe0000`.
    pub shared_data: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            placement: Placement::Preferred,
            processors: std::thread::available_parallelism().map_or(8, |n| n.get() as u32),
            // 8 GiB of 4 KiB pages: the Mac this is for.
            physical_pages: 2 * 1024 * 1024,
            shared_data: true,
        }
    }
}

/// A title mapped and ready to run.
#[derive(Debug)]
pub struct Title {
    image: Image,
    /// Its static TLS index, if it has static TLS.
    pub tls_index: Option<u32>,
    /// Where `KUSER_SHARED_DATA` is, if it could be mapped.
    pub shared_data: Option<usize>,
}

/// Maps the title in `bytes` and binds its imports through `bind`; sets up
/// the process around it. Nothing of the title runs yet.
pub fn load(bytes: &[u8], options: Options, bind: &mut dyn FnMut(&str, &ImportSymbol) -> usize) -> Result<Title, ImageError> {
    signal::install().map_err(|_| ImageError::Malformed("cannot install the signal handlers"))?;
    let image = Image::map(bytes, options.placement, bind)?;
    let heap = crate::kernel32::process_heap();
    teb::init_process(teb::ProcessInfo { image_base: image.base(), processors: options.processors, heap })?;
    let tls_index = image.tls().map(|tls| teb::register_tls(image.base(), &tls));
    // The DLLs its imports loaded take the indices after its own.
    crate::kernel32::register_dll_tls();
    let shared_data = if options.shared_data {
        shared::map(shared::Machine { processors: options.processors, physical_pages: options.physical_pages })
            .inspect_err(|e| tracing::warn!("KUSER_SHARED_DATA not mapped at {:#x}: {e}", shared::ADDRESS))
            .ok()
    } else {
        None
    };
    Ok(Title { image, tls_index, shared_data })
}

impl Title {
    /// The mapped executable.
    pub fn image(&self) -> &Image {
        &self.image
    }

    /// Starts the title: a thread with the stack its headers reserve, its
    /// TEB, the TLS callbacks with `DLL_PROCESS_ATTACH`, then the entry
    /// point. The handle's result is the entry point's return value, or
    /// the code it gave `ExitThread` (a title normally ends the process
    /// itself, through `ExitProcess`).
    ///
    /// # Safety
    /// The title's imports must be bound to working functions: this runs
    /// its code.
    pub unsafe fn run(&self) -> std::io::Result<std::thread::JoinHandle<u32>> {
        let entry = self.image.entry().ok_or_else(|| std::io::Error::other("the image has no entry point"))?;
        let stack = usize::try_from(self.image.info().stack_reserve).unwrap_or(0).max(1 << 20);
        std::thread::Builder::new().name("title main".into()).stack_size(stack.next_multiple_of(crate::vm::GRANULARITY)).spawn(
            move || {
                // SAFETY: the TEB lives as long as this closure, which runs
                // all of the thread's title code; the entry point is the
                // image's (the caller's promise).
                unsafe {
                    let thread = teb::attach().expect("no memory for the title's main TEB");
                    // The DLLs it imports start first; one that fails its
                    // DllMain ends the process (STATUS_DLL_INIT_FAILED).
                    if !crate::kernel32::attach_dlls() {
                        drop(thread);
                        return 0xC000_0142;
                    }
                    teb::run_tls_callbacks(teb::DLL_PROCESS_ATTACH);
                    // The entry point takes no argument; the guarded call
                    // passes it one it ignores.
                    let code = crate::kernel32::run_guarded(entry, 0);
                    drop(thread);
                    code
                }
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Export;
    use crate::image::tests::{TITLE, bind};

    #[test]
    fn a_title_starts_like_a_windows_process() {
        let _serial = crate::teb::tests::TLS_CALLBACKS.lock().unwrap_or_else(|e| e.into_inner());
        let options = Options { placement: Placement::Anywhere, ..Options::default() };
        let title = load(TITLE, options, &mut bind).unwrap();
        assert!(title.tls_index.is_some());
        // SAFETY: the fixture's imports are bound to the tests' functions.
        let code = unsafe { title.run() }.unwrap().join().unwrap();
        // entry() is title_add(1, 2): host_add(1, 2) + the counter (5).
        assert_eq!(code, 8);
        // The main thread got DLL_PROCESS_ATTACH (1 + 1), not a thread attach.
        let Some(Export::Address(reasons)) = title.image().export("title_callback_reasons") else { panic!() };
        // SAFETY: the export's signature.
        let reasons: extern "win64" fn() -> u32 = unsafe { std::mem::transmute(reasons) };
        assert_eq!(reasons(), 2);

        let Some(page) = title.shared_data else { return }; // taken in this process: nothing to check
        assert_eq!(page, shared::ADDRESS);
        // SAFETY: the mapped page.
        let major = unsafe { ((page + shared::offsets::NT_MAJOR_VERSION) as *const u32).read_volatile() };
        assert_eq!(major, 10);
        let before = shared::read_time(shared::offsets::INTERRUPT_TIME);
        std::thread::sleep(std::time::Duration::from_millis(20));
        let after = shared::read_time(shared::offsets::INTERRUPT_TIME);
        assert!(after > before, "the clock runs: {before} -> {after}");
        assert_eq!(crate::vm::query(page).unwrap().protect, crate::vm::PAGE_READONLY);
        // SAFETY: nothing of the title runs again.
        unsafe { title.image.unmap() };
    }
}
