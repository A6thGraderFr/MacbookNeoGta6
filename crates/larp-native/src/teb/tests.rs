use super::*;
use crate::image::tests::{TITLE, bind};
use crate::image::{Export, Image, Placement};

/// Held by the tests that register TLS and run TLS callbacks: threads
/// call every registered image's callbacks, so two such tests at once
/// would count each other's.
pub(crate) static TLS_CALLBACKS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn export(image: &Image, name: &str) -> usize {
    match image.export(name) {
        Some(Export::Address(at)) => at,
        other => panic!("{name}: {other:?}"),
    }
}

/// The fixture's static TLS: its `gs:[0x58]` code reads each thread's own
/// block.
#[test]
fn title_threads_get_their_own_tls() {
    let _serial = TLS_CALLBACKS.lock().unwrap_or_else(|e| e.into_inner());
    let image = Image::map(TITLE, Placement::Anywhere, &mut bind).unwrap();
    let peb = init_process(ProcessInfo { image_base: image.base(), processors: 6, heap: 0 }).unwrap();
    assert_eq!(get::<usize>(peb + offsets::PEB_IMAGE_BASE), image.base());
    let tls = image.tls().unwrap();
    // Index 0 unless another test registered first (the list is the
    // process'); the fixture reads its `_tls_index`, so any index works.
    let index = register_tls(image.base(), &tls);
    // SAFETY: the image's `_tls_index`.
    assert_eq!(unsafe { (tls.index_slot as *const u32).read() }, index);

    let bump = export(&image, "title_tls_bump");
    let zeros = export(&image, "title_tls_zeros");
    let reasons = export(&image, "title_callback_reasons");

    // Two title threads: each starts from the template (0x1234) and
    // returns its own first bump. A start routine that takes no argument
    // ignores the one it is given, as on Windows.
    // One after the other, so the callbacks' order is known.
    // SAFETY: the fixture's exports, run on title threads.
    unsafe {
        assert_eq!(spawn(0, bump, 0).unwrap().join().unwrap(), 0x1235);
        assert_eq!(spawn(64 << 10, bump, 0).unwrap().join().unwrap(), 0x1235);
    }

    // SAFETY: the TEB is dropped before the thread ends; the exports have
    // these signatures.
    unsafe {
        let reasons: extern "win64" fn() -> u32 = std::mem::transmute(reasons);
        // Each thread: attach (2 + 1), then detach (3 + 1).
        assert_eq!(reasons(), 3434);

        let teb = attach().unwrap();
        assert_eq!(current(), teb.address());
        let (base, limit) = stack_bounds();
        assert!(base > limit);
        assert_eq!(get::<usize>(teb.address() + offsets::STACK_BASE), base);
        assert_eq!(get::<usize>(teb.address() + offsets::SELF), teb.address());
        assert_eq!(get::<usize>(teb.address() + offsets::PEB), peb);

        let bump: extern "win64" fn() -> i32 = std::mem::transmute(bump);
        let zeros: extern "win64" fn() -> i32 = std::mem::transmute(zeros);
        assert_eq!(bump(), 0x1235);
        assert_eq!(bump(), 0x1236);
        assert_eq!(zeros(), 0);

        // What the title's code reads through gs is this TEB.
        let mut through_gs: usize;
        std::arch::asm!("mov {}, qword ptr gs:[0x30]", out(reg) through_gs, options(nostack, readonly));
        assert_eq!(through_gs, teb.address());
        std::arch::asm!("mov {}, qword ptr gs:[0x58]", out(reg) through_gs, options(nostack, readonly));
        assert_eq!(through_gs, teb.tls_array());
        drop(teb);
        assert_eq!(current(), 0);
        image.unmap();
    }
}

#[test]
fn tls_slots_and_last_error() {
    std::thread::spawn(|| {
        assert_eq!(last_error(), 0);
        set_last_error(5); // no TEB: ignored
        assert_eq!(last_error(), 0);
        let slot = tls_alloc().unwrap();
        assert!(!tls_set(slot, 1), "no TEB, no slot");

        // SAFETY: the TEB is dropped before the thread ends.
        let teb = unsafe { attach() }.unwrap();
        set_last_error(87);
        assert_eq!(last_error(), 87);
        assert_eq!(get::<u32>(teb.address() + offsets::LAST_ERROR), 87);

        assert_eq!(tls_get(slot), 0);
        assert!(tls_set(slot, 0xfeed));
        assert_eq!(tls_get(slot), 0xfeed);

        // Past the TEB's 64 slots: the expansion array.
        let more: Vec<u32> = (0..80).map(|_| tls_alloc().unwrap()).collect();
        let high = *more.iter().max().unwrap();
        assert!(high as usize >= TLS_MINIMUM_AVAILABLE);
        assert_eq!(tls_get(high), 0);
        assert!(tls_set(high, 77));
        assert_eq!(tls_get(high), 77);

        // Another thread sees its own values.
        std::thread::spawn(move || {
            // SAFETY: as above.
            let _teb = unsafe { attach() }.unwrap();
            assert_eq!(tls_get(slot), 0);
            assert_eq!(tls_get(high), 0);
            assert_eq!(last_error(), 0);
        })
        .join()
        .unwrap();

        for s in more {
            assert!(tls_free(s));
        }
        assert!(tls_free(slot));
        assert!(!tls_free(slot));
        assert_eq!(tls_get(slot), 0);
        drop(teb);
    })
    .join()
    .unwrap();
}
