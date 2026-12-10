use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// The fixture: `tests/fixtures/title.c`, built by `build.sh` there.
pub(crate) const TITLE: &[u8] = include_bytes!("../../tests/fixtures/title.exe");

static NOTES: AtomicUsize = AtomicUsize::new(0);

extern "win64" fn host_add(a: i32, b: i32) -> i32 {
    a + b
}

extern "win64" fn host_note(text: *const u8) {
    // SAFETY: the title passes its NUL-terminated message.
    let text = unsafe { std::ffi::CStr::from_ptr(text.cast()) };
    assert_eq!(text.to_str().unwrap(), "hello from the title");
    NOTES.fetch_add(1, Ordering::Relaxed);
}

extern "win64" fn unimplemented() -> usize {
    panic!("the title called an import the test did not give it");
}

/// Binds the fixture's imports: host.dll's to the functions above, the C
/// runtime's to mac-loader-native's.
pub(crate) fn bind(dll: &str, symbol: &ImportSymbol) -> usize {
    if crate::crt::is_crt_dll(dll) {
        return crate::crt::bind(dll, symbol).unwrap_or_else(|| panic!("the C runtime has no {symbol}"));
    }
    assert!(dll.eq_ignore_ascii_case("host.dll"));
    match symbol.to_string().as_str() {
        "host_add" => host_add as *const () as usize,
        "host_note" => host_note as *const () as usize,
        "host_raise" => crate::exception::raise_exception as *const () as usize,
        _ => unimplemented as *const () as usize,
    }
}

fn export(image: &Image, name: &str) -> usize {
    match image.export(name) {
        Some(Export::Address(at)) => at,
        other => panic!("{name}: {other:?}"),
    }
}

#[test]
fn maps_binds_and_runs_the_title() {
    let image = Image::map(TITLE, Placement::Anywhere, &mut bind).unwrap();
    assert_ne!(image.base() as u64, image.info().image_base, "mapped away from its base: relocated");
    assert_eq!(image.base() % vm::GRANULARITY, 0);

    // SAFETY: the fixture's exports have these signatures.
    unsafe {
        let add: extern "win64" fn(i32, i32) -> i32 = std::mem::transmute(export(&image, "title_add"));
        // host_add(2, 3) + *counter_ptr (5): the import and a relocated pointer.
        assert_eq!(add(2, 3), 10);

        let bump: extern "win64" fn() -> i32 = std::mem::transmute(export(&image, "title_bump"));
        assert_eq!(bump(), 6);
        assert_eq!(add(0, 0), 6);

        let message: extern "win64" fn() -> *const u8 = std::mem::transmute(export(&image, "title_message"));
        let before = NOTES.load(Ordering::Relaxed);
        let text = std::ffi::CStr::from_ptr(message().cast());
        assert_eq!(text.to_str().unwrap(), "hello from the title");
        assert!(NOTES.load(Ordering::Relaxed) > before);

        // The entry point: title_add(1, 2) with counter at 6.
        let entry: extern "win64" fn() -> i32 = std::mem::transmute(image.entry().unwrap());
        assert_eq!(entry(), 9);
    }
    // SAFETY: nothing of it runs again.
    unsafe { image.unmap() };
}

extern "win64" fn six(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> u64 {
    // Arguments five and six come on the stack, above the shadow space.
    a + b + c + d + e + f
}

#[test]
fn title_code_calls_host_functions_with_its_convention() {
    let image = Image::map(TITLE, Placement::Anywhere, &mut bind).unwrap();
    // SAFETY: the export has this signature.
    unsafe {
        let call: extern "win64" fn(extern "win64" fn(u64, u64, u64, u64, u64, u64) -> u64, u64) -> u64 =
            std::mem::transmute(export(&image, "title_call"));
        assert_eq!(call(six, 10), (10 + 11 + 12 + 13 + 14 + 15) * 2);
        image.unmap();
    }
}

#[test]
fn sections_get_their_protections() {
    let image = Image::map(TITLE, Placement::Anywhere, &mut bind).unwrap();
    let base = image.base();
    assert_eq!(vm::query(base).unwrap().protect, vm::PAGE_READONLY);
    for s in &image.info().sections {
        let info = vm::query(base + s.rva as usize).unwrap();
        assert_eq!(info.kind, vm::MEM_IMAGE);
        assert_eq!(info.allocation_base, base);
        assert_eq!(info.protect, section_protection(s.characteristics), "{}", s.name);
    }
    let text = image.info().sections.iter().find(|s| s.name == ".text").unwrap();
    assert_eq!(section_protection(text.characteristics), vm::PAGE_EXECUTE_READ);
    // SAFETY: nothing of it runs again.
    unsafe { image.unmap() };
}

#[test]
fn relocation_follows_the_base() {
    // Two copies at once: at least one is away from the preferred base,
    // and each runs with its own data.
    let a = Image::map(TITLE, Placement::Anywhere, &mut bind).unwrap();
    let b = Image::map(TITLE, Placement::Anywhere, &mut bind).unwrap();
    assert_ne!(a.base(), b.base());
    // SAFETY: the exports have these signatures.
    unsafe {
        let bump_a: extern "win64" fn() -> i32 = std::mem::transmute(export(&a, "title_bump"));
        let bump_b: extern "win64" fn() -> i32 = std::mem::transmute(export(&b, "title_bump"));
        assert_eq!(bump_a(), 6);
        assert_eq!(bump_a(), 7);
        assert_eq!(bump_b(), 6);
        // The image base in the mapped headers is where it is.
        let opt = layout::optional_header_offset(TITLE).unwrap();
        assert_eq!(((a.base() + opt + layout::OPT_IMAGE_BASE) as *const u64).read_unaligned(), a.base() as u64);
        a.unmap();
        b.unmap();
    }
}

#[test]
fn fixed_placement_is_exact() {
    let at = crate::vm::tests::region(3);
    let image = Image::map(TITLE, Placement::At(at), &mut bind).unwrap();
    assert_eq!(image.base(), at);
    assert!(Image::map(TITLE, Placement::At(at), &mut bind).is_err());
    // SAFETY: the export has this signature; nothing runs after unmap.
    unsafe {
        let add: extern "win64" fn(i32, i32) -> i32 = std::mem::transmute(export(&image, "title_add"));
        assert_eq!(add(1, 1), 7);
        image.unmap();
    }
}

#[test]
fn tls_template_and_callbacks() {
    let image = Image::map(TITLE, Placement::Anywhere, &mut bind).unwrap();
    let tls = image.tls().unwrap();
    assert!(tls.start >= image.base() && tls.end <= image.base() + image.size());
    assert!(tls.index_slot >= image.base() && tls.index_slot < image.base() + image.size());
    assert_eq!(tls.callbacks.len(), 1);
    // SAFETY: the template is in the image; the counter is its first int
    // after _tls_start's 16-byte aligned slot.
    let template = unsafe { std::slice::from_raw_parts(tls.start as *const u8, tls.end - tls.start) };
    assert!(template.windows(4).any(|w| w == 0x1234u32.to_le_bytes()));

    // SAFETY: a TLS callback's signature; the export's too.
    unsafe {
        type Callback = extern "win64" fn(usize, u32, usize);
        let callback: Callback = std::mem::transmute(tls.callbacks[0]);
        callback(image.base(), crate::image::tests::DLL_PROCESS_ATTACH, 0);
        callback(image.base(), 2, 0);
        let reasons: extern "win64" fn() -> u32 = std::mem::transmute(export(&image, "title_callback_reasons"));
        assert_eq!(reasons(), 23);
        image.unmap();
    }
}

pub(crate) const DLL_PROCESS_ATTACH: u32 = 1;

#[test]
fn function_table_lookup() {
    let image = Image::map(TITLE, Placement::Anywhere, &mut bind).unwrap();
    assert!(!image.functions().is_empty());
    let fault = export(&image, "title_fault");
    let (base, f) = lookup_function(fault + 4).unwrap();
    assert_eq!(base, image.base());
    assert_eq!(f.begin as usize, fault - base);
    assert_eq!(image_base_of(fault), Some(image.base()));
    // title_bump is a leaf: no entry.
    let bump = export(&image, "title_bump");
    assert_eq!(lookup_function(bump), None);
    assert_eq!(lookup_function(0x10), None);
    // SAFETY: nothing of it runs again.
    unsafe { image.unmap() };
    assert_eq!(lookup_function(fault), None);
}

#[test]
fn not_an_image() {
    assert!(matches!(Image::map(b"MZ", Placement::Anywhere, &mut bind), Err(ImageError::Pe(_))));
}
