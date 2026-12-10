//! The C runtime, called the way a title calls it: through the addresses
//! [`super::resolve`] gives, with the Windows x64 convention.

use std::ffi::{CStr, c_char, c_void};

use mac_loader_pe::ImportSymbol;

use super::errno::{EINVAL, ERANGE, STRUNCATE};

/// A C runtime function by name, as the given `extern "win64"` type.
macro_rules! crt {
    ($name:literal: $($ty:tt)*) => {{
        let at = super::resolve($name).unwrap_or_else(|| panic!("the C runtime has no {}", $name));
        // SAFETY: the type is the function's own signature.
        #[allow(unused_unsafe)]
        unsafe { std::mem::transmute::<usize, unsafe extern "win64" $($ty)*>(at) }
    }};
}

fn c(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn text(buf: &[u8]) -> String {
    CStr::from_bytes_until_nul(buf).expect("a NUL").to_string_lossy().into_owned()
}

fn wide_text(buf: &[u16]) -> String {
    let n = buf.iter().position(|&u| u == 0).expect("a NUL");
    String::from_utf16_lossy(&buf[..n])
}

fn errno() -> i32 {
    let f = crt!("_errno": fn() -> *mut i32);
    // SAFETY: this thread's errno.
    unsafe { *f() }
}

fn clear_errno() {
    let f = crt!("_set_errno": fn(i32) -> i32);
    // SAFETY: plain call.
    unsafe { f(0) };
}

/// `sprintf` with `options`, into a buffer of `count` bytes; the result and
/// the text before the first NUL (or all of it).
fn sprintf_with(options: u64, count: usize, fmt: &str, args: &[u64]) -> (i32, String) {
    let f = crt!("__stdio_common_vsprintf": fn(u64, *mut u8, usize, *const u8, usize, *const u64) -> i32);
    let mut buf = vec![0xaa_u8; count.max(1)];
    let fmt = c(fmt);
    // SAFETY: a buffer of `count` bytes and an argument slot per conversion.
    let r = unsafe { f(options, buf.as_mut_ptr(), count, fmt.as_ptr(), 0, args.as_ptr()) };
    let end = buf.iter().position(|&b| b == 0 || b == 0xaa).unwrap_or(buf.len());
    (r, String::from_utf8_lossy(&buf[..end]).into_owned())
}

/// `snprintf` (the C99 one) into a big buffer.
fn sprintf(fmt: &str, args: &[u64]) -> String {
    let (r, s) = sprintf_with(2, 512, fmt, args);
    assert_eq!(r as usize, s.len(), "{fmt:?}");
    s
}

fn d(x: f64) -> u64 {
    x.to_bits()
}

fn p<T>(x: *const T) -> u64 {
    x as u64
}

#[test]
fn the_crt_dlls_bind_to_this_module() {
    let name = |n: &str| ImportSymbol::Name { hint: 0, name: n.to_string() };
    for dll in ["ucrtbase.dll", "api-ms-win-crt-stdio-l1-1-0.dll", "API-MS-WIN-CRT-RUNTIME-L1-1-0.DLL", "VCRUNTIME140.dll"] {
        assert!(super::bind(dll, &name("memcpy")).is_some(), "{dll}");
    }
    assert!(super::bind("kernel32.dll", &name("memcpy")).is_none());
    assert!(super::bind("ucrtbase.dll", &ImportSymbol::Ordinal(1)).is_none());
    assert!(super::bind("ucrtbase.dll", &name("_CxxThrowException")).is_none());
    let names = super::names();
    for wanted in [
        "__stdio_common_vsprintf",
        "_initterm_e",
        "_configure_narrow_argv",
        "malloc",
        "_aligned_malloc",
        "strtod",
        "fopen",
        "_findfirst64",
        "qsort",
        "_controlfp_s",
        "__C_specific_handler",
        "_setjmp",
        "longjmp",
        "__std_type_info_name",
        "sqrt",
        "_localtime64_s",
    ] {
        assert!(names.binary_search(&wanted).is_ok(), "{wanted} is missing");
    }
    // The `_l` variants are the same functions (Windows x64 callees can
    // ignore a trailing argument).
    assert_eq!(super::resolve("_strtod_l"), super::resolve("strtod"));
    assert!(names.len() > 700, "{} functions", names.len());
}

#[test]
fn printf_formats_integers_the_windows_way() {
    assert_eq!(sprintf("%d %i %u", &[-5_i64 as u64, 7, 4_000_000_000]), "-5 7 4000000000");
    assert_eq!(sprintf("%I64d %lld", &[i64::MIN as u64, 1 << 40]), "-9223372036854775808 1099511627776");
    // `long` is 32 bits on Windows.
    assert_eq!(sprintf("%ld %lu", &[0x1_ffff_ffff, 0x1_ffff_ffff]), "-1 4294967295");
    assert_eq!(sprintf("%hd %hhu", &[0x1_8000, 0x1ff]), "-32768 255");
    assert_eq!(sprintf("%x %X %#x %#o %o", &[255, 255, 255, 8, 0]), "ff FF 0xff 010 0");
    assert_eq!(sprintf("%05d|%-5d|%+d|% d|%5.3d", &[-42_i64 as u64, 7, 5, 5, 7]), "-0042|7    |+5| 5|  007");
    assert_eq!(sprintf("%*d|%-*d|%.*d", &[4, 1, 3, 2, 3, 9]), "   1|2  |009");
    assert_eq!(sprintf("%.0d|%zu|%Iu|%I32d|%jd", &[0, 1 << 33, 3, 0x1_0000_0004, 5]), "|8589934592|3|4|5");
    // Windows' %p: sixteen uppercase digits, no 0x.
    assert_eq!(sprintf("%p", &[0x1234_abcd]), "000000001234ABCD");
    assert_eq!(sprintf("%c%c%%", &[u64::from(b'o'), u64::from(b'k')]), "ok%");
}

#[test]
fn printf_formats_strings_narrow_and_wide() {
    let (ab, abc, wide) = (c("ab"), c("abc"), w("wïde"));
    assert_eq!(sprintf("%5s|%-5s|%.2s", &[p(ab.as_ptr()), p(ab.as_ptr()), p(abc.as_ptr())]), "   ab|ab   |ab");
    assert_eq!(sprintf("%ls|%S|%ws", &[p(wide.as_ptr()), p(wide.as_ptr()), p(wide.as_ptr())]), "wïde|wïde|wïde");
    assert_eq!(sprintf("%s|%.3s", &[0, 0]), "(null)|(nu");
    assert_eq!(sprintf("%lc%C", &[0xe9, 0x263a]), "é☺");

    let f = crt!("__stdio_common_vswprintf": fn(u64, *mut u16, usize, *const u16, usize, *const u64) -> i32);
    let mut buf = [0u16; 64];
    let fmt = w("%s+%hs+%S");
    let args = [p(wide.as_ptr()), p(ab.as_ptr()), p(abc.as_ptr())];
    // The default (`_CRT_INTERNAL_PRINTF_LEGACY_WIDE_SPECIFIERS`): `%s` in a
    // wide format is a wide string.
    // SAFETY: a buffer of 64 units and the arguments the format reads.
    let r = unsafe { f(4 | 2, buf.as_mut_ptr(), buf.len(), fmt.as_ptr(), 0, args.as_ptr()) };
    assert_eq!((r, wide_text(&buf)), (11, "wïde+ab+abc".to_string()));
    // ISO: `%s` is narrow, `%S` wide.
    let fmt = w("%s+%S");
    let args = [p(ab.as_ptr()), p(wide.as_ptr())];
    // SAFETY: as above.
    let r = unsafe { f(2, buf.as_mut_ptr(), buf.len(), fmt.as_ptr(), 0, args.as_ptr()) };
    assert_eq!((r, wide_text(&buf)), (7, "ab+wïde".to_string()));
}

#[test]
fn printf_formats_floating_point() {
    assert_eq!(sprintf("%.2f|%f|%.0f|%#.0f", &[d(1.23456), d(-0.5), d(2.5), d(2.0)]), "1.23|-0.500000|2|2.");
    assert_eq!(sprintf("%e|%.2E|%g|%g|%g", &[d(12345.678), d(0.000_123), d(0.0001), d(1e-5), d(123_456_789.0)]), "1.234568e+04|1.23E-04|0.0001|1e-05|1.23457e+08");
    assert_eq!(sprintf("%g|%#g|%G", &[d(100.0), d(1.5), d(1e100)]), "100|1.50000|1E+100");
    assert_eq!(sprintf("%8.3f|%-8.2f|%+08.2f", &[d(1.5), d(1.5), d(1.5)]), "   1.500|1.50    |+0001.50");
    assert_eq!(sprintf("%*.*f", &[8, 3, d(1.5)]), "   1.500");
    assert_eq!(sprintf("%.20f", &[d(0.1)]), "0.10000000000000000555");
    assert_eq!(sprintf("%f", &[d(1e20)]), "100000000000000000000.000000");
    // `%a`: thirteen hex digits unless a precision says otherwise.
    assert_eq!(sprintf("%a|%A|%.1a|%a", &[d(1.0), d(-0.5), d(1.96875), d(0.0)]), "0x1.0000000000000p+0|-0X1.0000000000000P-1|0x2.0p+0|0x0.0000000000000p+0");
    // Infinities and NaNs, as the UCRT spells them.
    let quiet_negative = f64::from_bits(0xfff8_0000_0000_0000); // what 0.0/0.0 makes on x86
    assert_eq!(sprintf("%f|%F|%e|%f|%f|%5.1f", &[d(f64::INFINITY), d(f64::NEG_INFINITY), d(f64::NAN), d(quiet_negative), d(f64::from_bits(0x7ff0_0000_0000_0001)), d(f64::INFINITY)]), "inf|-INF|nan|-nan(ind)|nan(snan)|  inf");
    // `_set_output_format(_TWO_DIGIT_EXPONENT)`'s opposite, the legacy three.
    assert_eq!(sprintf_with(0x10 | 2, 64, "%e|%g", &[d(1.0), d(1e-10)]).1, "1.000000e+000|1e-010");
}

#[test]
fn printf_follows_each_functions_buffer_rules() {
    let args: [u64; 0] = [];
    // C99 snprintf: as much as fits, NUL-terminated, the full length back.
    assert_eq!(sprintf_with(2, 5, "hello world", &args), (11, "hell".to_string()));
    // `_snprintf`: no NUL when it does not fit, and -1.
    assert_eq!(sprintf_with(0, 5, "hello world", &args), (-1, "hello".to_string()));
    assert_eq!(sprintf_with(0, 5, "hello", &args), (5, "hello".to_string()));
    // `_vsnprintf` with legacy NUL termination.
    assert_eq!(sprintf_with(1, 5, "hello world", &args), (-1, "hell".to_string()));
    // Counting only.
    let f = crt!("__stdio_common_vsprintf": fn(u64, *mut u8, usize, *const u8, usize, *const u64) -> i32);
    let fmt = c("%d apples");
    let n = [12_u64];
    // SAFETY: no buffer, count 0: it only counts.
    assert_eq!(unsafe { f(2, std::ptr::null_mut(), 0, fmt.as_ptr(), 0, n.as_ptr()) }, 9);
    // SAFETY: as above.
    assert_eq!(unsafe { f(0, std::ptr::null_mut(), 0, fmt.as_ptr(), 0, n.as_ptr()) }, 9);
    // `%n` is refused, as the UCRT does by default.
    assert_eq!(sprintf_with(2, 16, "a%n", &[0]).0, -1);

    // sprintf_s: fits, or the buffer is emptied with ERANGE.
    let s = crt!("__stdio_common_vsprintf_s": fn(u64, *mut u8, usize, *const u8, usize, *const u64) -> i32);
    let mut buf = [0x55u8; 6];
    let fmt = c("hello world");
    clear_errno();
    // SAFETY: a buffer of 6 bytes.
    assert_eq!(unsafe { s(0, buf.as_mut_ptr(), buf.len(), fmt.as_ptr(), 0, args.as_ptr()) }, -1);
    assert_eq!((buf[0], errno()), (0, ERANGE));
    let fmt = c("hello");
    // SAFETY: as above.
    assert_eq!(unsafe { s(0, buf.as_mut_ptr(), buf.len(), fmt.as_ptr(), 0, args.as_ptr()) }, 5);
    assert_eq!(text(&buf), "hello");

    // _snprintf_s with _TRUNCATE: as much as fits, -1.
    let ns = crt!("__stdio_common_vsnprintf_s": fn(u64, *mut u8, usize, usize, *const u8, usize, *const u64) -> i32);
    let fmt = c("hello world");
    // SAFETY: as above.
    assert_eq!(unsafe { ns(0, buf.as_mut_ptr(), buf.len(), usize::MAX, fmt.as_ptr(), 0, args.as_ptr()) }, -1);
    assert_eq!(text(&buf), "hello");
    // SAFETY: as above; at most 3.
    assert_eq!(unsafe { ns(0, buf.as_mut_ptr(), buf.len(), 3, fmt.as_ptr(), 0, args.as_ptr()) }, -1);
    assert_eq!(text(&buf), "hel");
}

#[test]
fn scanf_reads_fields_into_the_titles_pointers() {
    let f = crt!("__stdio_common_vsscanf": fn(u64, *const u8, usize, *const u8, usize, *const u64) -> i32);
    let scan = |input: &str, fmt: &str, args: &[u64]| {
        let (input, fmt) = (c(input), c(fmt));
        // SAFETY: the pointers in `args` match the format.
        unsafe { f(0, input.as_ptr(), usize::MAX, fmt.as_ptr(), 0, args.as_ptr()) }
    };
    let (mut i, mut x, mut n) = (0i32, 0u32, 0i32);
    let mut big = 0i64;
    let mut v = 0f64;
    let mut fl = 0f32;
    let mut word = [0u8; 16];
    assert_eq!(scan("  42 word 2.5 1.25", "%d %s %lf %f", &[p(&raw mut i), p(word.as_mut_ptr()), p(&raw mut v), p(&raw mut fl)]), 4);
    assert_eq!((i, text(&word).as_str(), v, fl), (42, "word", 2.5, 1.25));
    assert_eq!(scan("ff,-9000000000;", "%x,%I64d;%n", &[p(&raw mut x), p(&raw mut big), p(&raw mut n)]), 2);
    assert_eq!((x, big, n), (255, -9_000_000_000, 15));
    assert_eq!(scan("abc123def", "%[a-z]%*d%2c", &[p(word.as_mut_ptr()), p(i.to_le_bytes().as_ptr())]), 2);
    assert_eq!(text(&word), "abc");
    assert_eq!(scan("0x1A 017 99", "%i %i %i", &[p(&raw mut i), p(&raw mut x), p(&raw mut n)]), 3);
    assert_eq!((i, x, n), (26, 15, 99));
    // Out of input before the first field: EOF. A mismatch: what was read.
    assert_eq!(scan("   ", "%d", &[p(&raw mut i)]), -1);
    assert_eq!(scan("7 x", "%d %d", &[p(&raw mut i), p(&raw mut n)]), 1);

    // sscanf_s: `%s` takes a size, and a field too long for it fails.
    let mut small = [0u8; 4];
    let (input, fmt) = (c("toolong"), c("%s"));
    let args = [p(small.as_mut_ptr()), 4];
    // SAFETY: a 4-byte buffer and its size.
    assert_eq!(unsafe { f(1, input.as_ptr(), usize::MAX, fmt.as_ptr(), 0, args.as_ptr()) }, 0);
    assert_eq!(small[0], 0);

    let wf = crt!("__stdio_common_vswscanf": fn(u64, *const u16, usize, *const u16, usize, *const u64) -> i32);
    let mut wword = [0u16; 16];
    let (input, fmt) = (w("héllo 12"), w("%s %d"));
    let args = [p(wword.as_mut_ptr()), p(&raw mut i)];
    // SAFETY: as above (wide `%s` is wide by the legacy rule).
    assert_eq!(unsafe { wf(2, input.as_ptr(), usize::MAX, fmt.as_ptr(), 0, args.as_ptr()) }, 2);
    assert_eq!((wide_text(&wword).as_str(), i), ("héllo", 12));
}

#[test]
fn numbers_parse_with_windows_ranges_and_errno() {
    let strtol = crt!("strtol": fn(*const u8, *mut *const u8, i32) -> i32);
    let strtoul = crt!("strtoul": fn(*const u8, *mut *const u8, i32) -> u32);
    let strtoll = crt!("strtoll": fn(*const u8, *mut *const u8, i32) -> i64);
    let strtod = crt!("strtod": fn(*const u8, *mut *const u8) -> f64);
    let atoi = crt!("atoi": fn(*const u8) -> i32);
    let mut end = std::ptr::null();
    let s = c("  -0x1fz");
    // SAFETY: NUL-terminated input and an out pointer.
    unsafe {
        assert_eq!(strtol(s.as_ptr(), &mut end, 0), -31);
        assert_eq!(end.offset_from(s.as_ptr()), 7);
        clear_errno();
        let s = c("99999999999");
        assert_eq!(strtol(s.as_ptr(), &mut end, 10), i32::MAX);
        assert_eq!(errno(), ERANGE);
        assert_eq!(strtoll(s.as_ptr(), &mut end, 10), 99_999_999_999);
        let s = c("-1");
        assert_eq!(strtoul(s.as_ptr(), &mut end, 10), u32::MAX);
        let s = c("0777");
        assert_eq!(strtol(s.as_ptr(), &mut end, 0), 0o777);
        let s = c("zz");
        assert_eq!(strtol(s.as_ptr(), &mut end, 36), 35 * 36 + 35);
        let s = c("nope");
        assert_eq!(strtol(s.as_ptr(), &mut end, 10), 0);
        assert_eq!(end, s.as_ptr());
        assert_eq!(atoi(c(" 12abc").as_ptr()), 12);

        let s = c("2.5e3x");
        assert_eq!(strtod(s.as_ptr(), &mut end), 2500.0);
        assert_eq!(*end, b'x');
        clear_errno();
        assert_eq!(strtod(c("1e400").as_ptr(), &mut end), f64::INFINITY);
        assert_eq!(errno(), ERANGE);
        assert_eq!(strtod(c("0x1.8p3").as_ptr(), &mut end), 12.0);
        assert_eq!(strtod(c("-Infinity").as_ptr(), &mut end), f64::NEG_INFINITY);
        let s = c("nan(123)rest");
        assert!(strtod(s.as_ptr(), &mut end).is_nan());
        assert_eq!(*end, b'r');
        let s = c(".");
        assert_eq!(strtod(s.as_ptr(), &mut end), 0.0);
        assert_eq!(end, s.as_ptr());
    }

    let itoa_s = crt!("_itoa_s": fn(i32, *mut u8, usize, i32) -> i32);
    let ui64toa_s = crt!("_ui64toa_s": fn(u64, *mut u8, usize, i32) -> i32);
    let mut buf = [0u8; 70];
    // SAFETY: buffers of the sizes given.
    unsafe {
        assert_eq!(itoa_s(-255, buf.as_mut_ptr(), buf.len(), 16), 0);
        assert_eq!(text(&buf), "ffffff01"); // only base 10 is signed
        assert_eq!(itoa_s(-255, buf.as_mut_ptr(), buf.len(), 10), 0);
        assert_eq!(text(&buf), "-255");
        assert_eq!(ui64toa_s(u64::MAX, buf.as_mut_ptr(), buf.len(), 2), 0);
        assert_eq!(text(&buf), "1".repeat(64));
        assert_eq!(itoa_s(12345, buf.as_mut_ptr(), 3, 10), ERANGE);
        assert_eq!(buf[0], 0);
    }
}

#[test]
fn string_functions_keep_the_secure_rules() {
    let strcpy_s = crt!("strcpy_s": fn(*mut u8, usize, *const u8) -> i32);
    let strncpy_s = crt!("strncpy_s": fn(*mut u8, usize, *const u8, usize) -> i32);
    let strcat_s = crt!("strcat_s": fn(*mut u8, usize, *const u8) -> i32);
    let strtok_s = crt!("strtok_s": fn(*mut u8, *const u8, *mut *mut u8) -> *mut u8);
    let stricmp = crt!("_stricmp": fn(*const u8, *const u8) -> i32);
    let strstr = crt!("strstr": fn(*const u8, *const u8) -> *const u8);
    let strdup = crt!("_strdup": fn(*const u8) -> *mut u8);
    let free = crt!("free": fn(*mut c_void));
    let mut buf = [0x55u8; 8];
    // SAFETY: an 8-byte buffer and NUL-terminated sources.
    unsafe {
        assert_eq!(strcpy_s(buf.as_mut_ptr(), buf.len(), c("mac!").as_ptr()), 0);
        assert_eq!(strcat_s(buf.as_mut_ptr(), buf.len(), c("!!!").as_ptr()), 0);
        assert_eq!(text(&buf), "mac!!!!");
        assert_eq!(strcat_s(buf.as_mut_ptr(), buf.len(), c("x").as_ptr()), ERANGE);
        assert_eq!(buf[0], 0);
        assert_eq!(strcpy_s(buf.as_mut_ptr(), buf.len(), c("far too long").as_ptr()), ERANGE);
        assert_eq!(buf[0], 0);
        assert_eq!(strncpy_s(buf.as_mut_ptr(), buf.len(), c("far too long").as_ptr(), usize::MAX), STRUNCATE);
        assert_eq!(text(&buf), "far too");
        assert_eq!(strncpy_s(buf.as_mut_ptr(), buf.len(), c("abcdef").as_ptr(), 2), 0);
        assert_eq!(text(&buf), "ab");
        assert_eq!(strcpy_s(std::ptr::null_mut(), 4, c("a").as_ptr()), EINVAL);

        let mut line = c("a, b,,c");
        let delims = c(", ");
        let mut context = std::ptr::null_mut();
        let mut tokens = Vec::new();
        let mut t = strtok_s(line.as_mut_ptr(), delims.as_ptr(), &mut context);
        while !t.is_null() {
            tokens.push(CStr::from_ptr(t.cast()).to_str().unwrap().to_string());
            t = strtok_s(std::ptr::null_mut(), delims.as_ptr(), &mut context);
        }
        assert_eq!(tokens, ["a", "b", "c"]);

        assert_eq!(stricmp(c("HeLLo").as_ptr(), c("hello").as_ptr()), 0);
        assert!(stricmp(c("apple").as_ptr(), c("BANANA").as_ptr()) < 0);
        let hay = c("needle in a haystack");
        assert_eq!(strstr(hay.as_ptr(), c("hay").as_ptr()).offset_from(hay.as_ptr()), 12);
        assert!(strstr(hay.as_ptr(), c("pin").as_ptr()).is_null());
        let dup = strdup(c("copy").as_ptr());
        assert_eq!(CStr::from_ptr(dup.cast()).to_str(), Ok("copy"));
        free(dup.cast());
    }

    let wcslen = crt!("wcslen": fn(*const u16) -> usize);
    let wcsicmp = crt!("_wcsicmp": fn(*const u16, *const u16) -> i32);
    let towupper = crt!("towupper": fn(u16) -> u16);
    // SAFETY: NUL-terminated wide strings.
    unsafe {
        assert_eq!(wcslen(w("wïde😀").as_ptr()), 6);
        assert_eq!(wcsicmp(w("ÉCOLE").as_ptr(), w("École").as_ptr()), 0);
        // The C locale folds ASCII only, as Windows' does.
        assert_ne!(wcsicmp(w("É").as_ptr(), w("é").as_ptr()), 0);
        assert_eq!(towupper(u16::from(b'q')), u16::from(b'Q'));
    }
    let isalpha = crt!("isalpha": fn(i32) -> i32);
    let isspace = crt!("isspace": fn(i32) -> i32);
    let isxdigit = crt!("isxdigit": fn(i32) -> i32);
    // SAFETY: plain calls.
    unsafe {
        assert!(isalpha(i32::from(b'z')) != 0 && isalpha(i32::from(b'1')) == 0);
        assert!(isspace(i32::from(b'\t')) != 0 && isspace(i32::from(b'x')) == 0);
        assert!(isxdigit(i32::from(b'F')) != 0 && isxdigit(i32::from(b'g')) == 0);
        assert_eq!(isalpha(-1), 0); // EOF
    }
}

#[test]
fn multibyte_strings_are_utf8() {
    let mbstowcs = crt!("mbstowcs": fn(*mut u16, *const u8, usize) -> usize);
    let wcstombs = crt!("wcstombs": fn(*mut u8, *const u16, usize) -> usize);
    let mbtowc = crt!("mbtowc": fn(*mut u16, *const u8, usize) -> i32);
    let codepage = crt!("___lc_codepage_func": fn() -> u32);
    let s = c("héllo😀");
    let mut wide = [0u16; 16];
    let mut back = [0u8; 16];
    // SAFETY: buffers of the sizes given; NUL-terminated sources.
    unsafe {
        assert_eq!(codepage(), 65001);
        assert_eq!(mbstowcs(std::ptr::null_mut(), s.as_ptr(), 0), 7);
        assert_eq!(mbstowcs(wide.as_mut_ptr(), s.as_ptr(), wide.len()), 7);
        assert_eq!(wide_text(&wide), "héllo😀");
        assert_eq!(wcstombs(back.as_mut_ptr(), wide.as_ptr(), back.len()), 10);
        assert_eq!(text(&back), "héllo😀");
        let mut one = 0u16;
        assert_eq!(mbtowc(&mut one, c("é").as_ptr(), 4), 2);
        assert_eq!(one, 0xe9);
        assert_eq!(mbtowc(&mut one, [0xff_u8, 0].as_ptr(), 2), -1);
    }
}

#[test]
fn aligned_allocations_keep_their_alignment_and_contents() {
    let aligned_malloc = crt!("_aligned_malloc": fn(usize, usize) -> *mut u8);
    let aligned_realloc = crt!("_aligned_realloc": fn(*mut u8, usize, usize) -> *mut u8);
    let aligned_msize = crt!("_aligned_msize": fn(*mut u8, usize, usize) -> usize);
    let aligned_free = crt!("_aligned_free": fn(*mut u8));
    let malloc = crt!("malloc": fn(usize) -> *mut u8);
    let realloc = crt!("realloc": fn(*mut u8, usize) -> *mut u8);
    let msize = crt!("_msize": fn(*mut u8) -> usize);
    let calloc = crt!("calloc": fn(usize, usize) -> *mut u8);
    let free = crt!("free": fn(*mut u8));
    // SAFETY: the allocations are used inside their sizes and freed once.
    unsafe {
        for align in [16, 64, 4096] {
            let a = aligned_malloc(100, align);
            assert_eq!(a as usize % align, 0);
            assert_eq!(aligned_msize(a, align, 0), 100);
            for i in 0..100 {
                *a.add(i) = i as u8;
            }
            let b = aligned_realloc(a, 10_000, align);
            assert_eq!(b as usize % align, 0);
            assert!((0..100).all(|i| *b.add(i) == i as u8));
            aligned_free(b);
        }
        aligned_free(std::ptr::null_mut());
        assert!(aligned_malloc(8, 3).is_null()); // not a power of two
        let m = malloc(10);
        assert!(msize(m) >= 10);
        let m = realloc(m, 1000);
        assert!(!m.is_null());
        free(m);
        let z = calloc(16, 16);
        assert!((0..256).all(|i| *z.add(i) == 0));
        free(z);
        clear_errno();
        assert!(calloc(usize::MAX, 16).is_null());
        assert_eq!(errno(), super::errno::ENOMEM);
    }
}

/// A fresh directory for one test.
fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mac-loader-crt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn files_read_in_text_mode_stat_and_list() {
    let dir = scratch("files");
    let path = dir.join("notes.txt");
    let cpath = c(path.to_str().unwrap());
    let fopen = crt!("fopen": fn(*const u8, *const u8) -> *mut c_void);
    let fwrite = crt!("fwrite": fn(*const u8, usize, usize, *mut c_void) -> usize);
    let fgets = crt!("fgets": fn(*mut u8, i32, *mut c_void) -> *mut u8);
    let fread = crt!("fread": fn(*mut u8, usize, usize, *mut c_void) -> usize);
    let fseek = crt!("fseek": fn(*mut c_void, i32, i32) -> i32);
    let ftell = crt!("ftell": fn(*mut c_void) -> i32);
    let feof = crt!("feof": fn(*mut c_void) -> i32);
    let fclose = crt!("fclose": fn(*mut c_void) -> i32);
    let stat64 = crt!("_stat64": fn(*const u8, *mut [u8; 56]) -> i32);
    // SAFETY: streams the C runtime opened, buffers of the sizes given.
    unsafe {
        let f = fopen(cpath.as_ptr(), c("wb").as_ptr());
        assert!(!f.is_null());
        let body = b"one\r\ntwo\nthree";
        assert_eq!(fwrite(body.as_ptr(), 1, body.len(), f), body.len());
        assert_eq!(fclose(f), 0);

        // Text mode: "\r\n" reads as "\n".
        let f = fopen(cpath.as_ptr(), c("r").as_ptr());
        let mut line = [0u8; 32];
        assert!(!fgets(line.as_mut_ptr(), 32, f).is_null());
        assert_eq!(text(&line), "one\n");
        assert!(!fgets(line.as_mut_ptr(), 32, f).is_null());
        assert_eq!(text(&line), "two\n");
        assert!(!fgets(line.as_mut_ptr(), 32, f).is_null());
        assert_eq!(text(&line), "three");
        assert!(fgets(line.as_mut_ptr(), 32, f).is_null());
        assert_ne!(feof(f), 0);
        fclose(f);

        // Binary mode: as it is.
        let f = fopen(cpath.as_ptr(), c("rb").as_ptr());
        let mut all = [0u8; 32];
        assert_eq!(fread(all.as_mut_ptr(), 1, 32, f), body.len());
        assert_eq!(&all[..body.len()], body);
        assert_eq!(fseek(f, 0, 2), 0);
        assert_eq!(ftell(f), body.len() as i32);
        fclose(f);

        let mut st = [0u8; 56];
        assert_eq!(stat64(cpath.as_ptr(), &mut st), 0);
        let mode = u16::from_le_bytes([st[6], st[7]]);
        let size = i64::from_le_bytes(st[24..32].try_into().unwrap());
        assert_eq!((mode & 0xf000, size), (0x8000, body.len() as i64));
        let mut st_dir = [0u8; 56];
        assert_eq!(stat64(c(dir.to_str().unwrap()).as_ptr(), &mut st_dir), 0);
        assert_eq!(u16::from_le_bytes([st_dir[6], st_dir[7]]) & 0xf000, 0x4000);
        clear_errno();
        assert_eq!(stat64(c(dir.join("missing").to_str().unwrap()).as_ptr(), &mut st), -1);
        assert_eq!(errno(), super::errno::ENOENT);
        assert!(fopen(c(dir.join("missing").to_str().unwrap()).as_ptr(), c("r").as_ptr()).is_null());
    }

    // _findfirst64 over the directory, Windows wildcards.
    std::fs::write(dir.join("other.bin"), b"x").unwrap();
    let findfirst = crt!("_findfirst64": fn(*const u8, *mut [u8; 304]) -> isize);
    let findnext = crt!("_findnext64": fn(isize, *mut [u8; 304]) -> i32);
    let findclose = crt!("_findclose": fn(isize) -> i32);
    let name_of = |data: &[u8; 304]| text(&data[40..]);
    let pattern = c(dir.join("*.TXT").to_str().unwrap());
    let mut data = [0u8; 304];
    // SAFETY: a `_finddata64_t` (304 bytes) and the handle it gives.
    unsafe {
        let h = findfirst(pattern.as_ptr(), &mut data);
        assert!(h >= 0);
        assert_eq!(name_of(&data), "notes.txt");
        assert_eq!(i64::from_le_bytes(data[32..40].try_into().unwrap()), 14);
        assert_eq!(findnext(h, &mut data), -1);
        assert_eq!(findclose(h), 0);

        let all = c(dir.join("*.*").to_str().unwrap());
        let h = findfirst(all.as_ptr(), &mut data);
        let mut names = vec![name_of(&data)];
        while findnext(h, &mut data) == 0 {
            names.push(name_of(&data));
        }
        findclose(h);
        names.sort();
        assert_eq!(names, [".", "..", "notes.txt", "other.bin"]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn paths_split_join_and_resolve() {
    let splitpath_s = crt!("_splitpath_s": fn(*const u8, *mut u8, usize, *mut u8, usize, *mut u8, usize, *mut u8, usize) -> i32);
    let makepath_s = crt!("_makepath_s": fn(*mut u8, usize, *const u8, *const u8, *const u8, *const u8) -> i32);
    let (mut drive, mut dir, mut name, mut ext) = ([0u8; 8], [0u8; 64], [0u8; 64], [0u8; 16]);
    let mut out = [0u8; 128];
    // SAFETY: buffers of the sizes given.
    unsafe {
        let path = c("D:\\games\\title\\data.pak");
        assert_eq!(splitpath_s(path.as_ptr(), drive.as_mut_ptr(), 8, dir.as_mut_ptr(), 64, name.as_mut_ptr(), 64, ext.as_mut_ptr(), 16), 0);
        assert_eq!((text(&drive), text(&dir), text(&name), text(&ext)), ("D:".into(), "\\games\\title\\".into(), "data".into(), ".pak".into()));
        assert_eq!(makepath_s(out.as_mut_ptr(), 128, c("C").as_ptr(), c("saves").as_ptr(), c("slot1").as_ptr(), c("sav").as_ptr()), 0);
        assert_eq!(text(&out), "C:saves\\slot1.sav");
    }
}

#[test]
fn time_converts_between_its_forms() {
    let mkgmtime = crt!("_mkgmtime64": fn(*mut [i32; 9]) -> i64);
    let gmtime_s = crt!("_gmtime64_s": fn(*mut [i32; 9], *const i64) -> i32);
    let strftime = crt!("strftime": fn(*mut u8, usize, *const u8, *const [i32; 9]) -> usize);
    let asctime_s = crt!("asctime_s": fn(*mut u8, usize, *const [i32; 9]) -> i32);
    let time64 = crt!("_time64": fn(*mut i64) -> i64);
    // tm: sec, min, hour, mday, mon, year, wday, yday, isdst.
    let mut tm = [0, 0, 0, 1, 0, 100, 0, 0, 0];
    let mut buf = [0u8; 64];
    // SAFETY: `tm`s and buffers of the sizes given.
    unsafe {
        assert_eq!(mkgmtime(&mut tm), 946_684_800);
        assert_eq!(tm[6], 6); // a Saturday
        let t = 1_700_000_000_i64;
        assert_eq!(gmtime_s(&mut tm, &t), 0);
        assert_eq!(tm, [20, 13, 22, 14, 10, 123, 2, 317, 0]);
        let n = strftime(buf.as_mut_ptr(), buf.len(), c("%Y-%m-%d %H:%M:%S %a %b %j").as_ptr(), &tm);
        assert_eq!(text(&buf[..=n]), "2023-11-14 22:13:20 Tue Nov 318");
        assert_eq!(asctime_s(buf.as_mut_ptr(), 26, &tm), 0);
        assert_eq!(text(&buf), "Tue Nov 14 22:13:20 2023\n");
        assert_eq!(strftime(buf.as_mut_ptr(), 4, c("%Y-%m").as_ptr(), &tm), 0);
        let now = time64(std::ptr::null_mut());
        assert!(now > 1_700_000_000);
        clear_errno();
        let bad = -1_i64;
        assert_eq!(gmtime_s(&mut tm, &bad), EINVAL);
    }
}

unsafe extern "win64" fn compare_ints(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: elements of the array being sorted.
    let (a, b) = unsafe { (*a.cast::<i32>(), *b.cast::<i32>()) };
    a.cmp(&b) as i32
}

unsafe extern "win64" fn compare_keys_by_context(context: *mut c_void, a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: the context is a counter; the elements are (key, payload) pairs.
    unsafe {
        *context.cast::<u32>() += 1;
        (*a.cast::<i32>()).cmp(&*b.cast::<i32>()) as i32
    }
}

#[test]
fn sorting_and_searching_call_the_titles_comparators() {
    let qsort = crt!("qsort": fn(*mut c_void, usize, usize, unsafe extern "win64" fn(*const c_void, *const c_void) -> i32));
    let qsort_s = crt!("qsort_s": fn(*mut c_void, usize, usize, unsafe extern "win64" fn(*mut c_void, *const c_void, *const c_void) -> i32, *mut c_void));
    let bsearch = crt!("bsearch": fn(*const c_void, *const c_void, usize, usize, unsafe extern "win64" fn(*const c_void, *const c_void) -> i32) -> *mut c_void);
    let mut v: Vec<i32> = (0..1000).map(|i| (i * 7919) % 1000 - 500).collect();
    // SAFETY: an array of `v.len()` i32s and a comparator for them.
    unsafe {
        qsort(v.as_mut_ptr().cast(), v.len(), 4, compare_ints);
        assert!(v.windows(2).all(|w| w[0] <= w[1]));
        let key = 123;
        let found = bsearch((&raw const key).cast(), v.as_ptr().cast(), v.len(), 4, compare_ints);
        assert_eq!(*found.cast::<i32>(), 123);
        let key = 5000;
        assert!(bsearch((&raw const key).cast(), v.as_ptr().cast(), v.len(), 4, compare_ints).is_null());

        // Stable, with a context.
        let mut pairs: Vec<[i32; 2]> = vec![[2, 0], [1, 1], [2, 2], [1, 3], [0, 4]];
        let mut calls = 0u32;
        qsort_s(pairs.as_mut_ptr().cast(), pairs.len(), 8, compare_keys_by_context, (&raw mut calls).cast());
        assert_eq!(pairs, [[0, 4], [1, 1], [1, 3], [2, 0], [2, 2]]);
        assert!(calls > 0);
    }
}

#[test]
fn rand_is_windows_own_generator() {
    let srand = crt!("srand": fn(u32));
    let rand = crt!("rand": fn() -> i32);
    let rand_s = crt!("rand_s": fn(*mut u32) -> i32);
    // SAFETY: plain calls.
    unsafe {
        srand(1);
        let first: Vec<i32> = (0..5).map(|_| rand()).collect();
        assert_eq!(first, [41, 18467, 6334, 26500, 19169]);
        let mut r = 0;
        assert_eq!(rand_s(&mut r), 0);
    }
}

#[test]
fn the_environment_ignores_case_and_takes_changes() {
    let putenv = crt!("_putenv": fn(*const u8) -> i32);
    let getenv = crt!("getenv": fn(*const u8) -> *const c_char);
    let wgetenv = crt!("_wgetenv": fn(*const u16) -> *const u16);
    let getenv_s = crt!("getenv_s": fn(*mut usize, *mut u8, usize, *const u8) -> i32);
    let mut buf = [0u8; 4];
    let mut needed = 0usize;
    // SAFETY: NUL-terminated names, a buffer of 4.
    unsafe {
        assert_eq!(putenv(c("MAC_LOADER_CRT_TEST=yes").as_ptr()), 0);
        assert_eq!(CStr::from_ptr(getenv(c("mac_loader_crt_test").as_ptr())).to_str(), Ok("yes"));
        let wide = wgetenv(w("Mac_Loader_Crt_Test").as_ptr());
        assert_eq!(wide_text(std::slice::from_raw_parts(wide, 4)), "yes");
        assert_eq!(getenv_s(&mut needed, buf.as_mut_ptr(), 4, c("MAC_LOADER_CRT_TEST").as_ptr()), 0);
        assert_eq!((needed, text(&buf).as_str()), (4, "yes"));
        assert_eq!(putenv(c("MAC_LOADER_CRT_TEST=").as_ptr()), 0);
        assert!(getenv(c("MAC_LOADER_CRT_TEST").as_ptr()).is_null());
        assert_eq!(putenv(c("no equals sign").as_ptr()), -1);
    }
}

#[test]
fn startup_runs_initializers_and_argv_is_there() {
    static RAN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    unsafe extern "win64" fn first() {
        RAN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    unsafe extern "win64" fn fails() -> i32 {
        7
    }
    unsafe extern "win64" fn never() -> i32 {
        RAN.fetch_add(100, std::sync::atomic::Ordering::SeqCst);
        0
    }
    let initterm = crt!("_initterm": fn(*const usize, *const usize));
    let initterm_e = crt!("_initterm_e": fn(*const usize, *const usize) -> i32);
    let argc = crt!("__p___argc": fn() -> *const i32);
    let argv = crt!("__p___argv": fn() -> *const *const *const c_char);
    let table = [0, first as *const () as usize, 0, first as *const () as usize];
    let table_e = [fails as *const () as usize, never as *const () as usize];
    // SAFETY: tables of initializers; argv as the C runtime keeps it.
    unsafe {
        initterm(table.as_ptr(), table.as_ptr().add(table.len()));
        assert_eq!(RAN.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(initterm_e(table_e.as_ptr(), table_e.as_ptr().add(2)), 7);
        assert_eq!(RAN.load(std::sync::atomic::Ordering::SeqCst), 2);
        let n = *argc();
        assert!(n >= 1);
        let args = *argv();
        assert!(!(*args).is_null());
        assert!((*args.add(n as usize)).is_null());
    }
}

#[test]
fn onexit_tables_run_last_first() {
    static ORDER: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
    unsafe extern "win64" fn one() {
        ORDER.lock().unwrap().push(1);
    }
    unsafe extern "win64" fn two() {
        ORDER.lock().unwrap().push(2);
    }
    let init = crt!("_initialize_onexit_table": fn(*mut [usize; 3]) -> i32);
    let register = crt!("_register_onexit_function": fn(*mut [usize; 3], usize) -> i32);
    let execute = crt!("_execute_onexit_table": fn(*mut [usize; 3]) -> i32);
    let mut table = [0usize; 3];
    // SAFETY: an `_onexit_table_t`, functions to register.
    unsafe {
        assert_eq!(init(&mut table), 0);
        for _ in 0..40 {
            assert_eq!(register(&mut table, one as *const () as usize), 0);
        }
        assert_eq!(register(&mut table, two as *const () as usize), 0);
        assert_eq!(execute(&mut table), 0);
    }
    let order = ORDER.lock().unwrap();
    assert_eq!(order.len(), 41);
    assert_eq!(order[0], 2);
    assert_eq!(table, [0; 3]);
}

#[test]
fn the_floating_point_control_word_maps_onto_mxcsr() {
    let controlfp_s = crt!("_controlfp_s": fn(*mut u32, u32, u32) -> i32);
    let fegetround = crt!("fegetround": fn() -> i32);
    let fesetround = crt!("fesetround": fn(i32) -> i32);
    let feraiseexcept = crt!("feraiseexcept": fn(i32) -> i32);
    let fetestexcept = crt!("fetestexcept": fn(i32) -> i32);
    let clearfp = crt!("_clearfp": fn() -> u32);
    let statusfp = crt!("_statusfp": fn() -> u32);
    let third = || std::hint::black_box(1.0_f64) / std::hint::black_box(3.0_f64);
    let mut current = 0;
    // SAFETY: changes only this thread's MXCSR, and puts it back.
    unsafe {
        assert_eq!(controlfp_s(&mut current, 0, 0), 0);
        let saved = current;
        assert_eq!(saved & 0x8_001f, 0x8_001f, "everything masked by default");
        assert_eq!(saved & 0x300, 0, "rounding to nearest");

        // The rounding mode reaches the hardware: 1/3 rounds down, then up.
        assert_eq!(controlfp_s(&mut current, 0x100, 0x300), 0); // _RC_DOWN
        assert_eq!(fegetround(), 0x100);
        let down = third();
        assert_eq!(fesetround(0x200), 0); // FE_UPWARD
        assert_eq!(controlfp_s(&mut current, 0, 0), 0);
        assert_eq!(current & 0x300, 0x200);
        let up = third();
        assert!(down < up, "{down:e} < {up:e}");
        assert_eq!(fesetround(0x123), 1, "not a rounding mode");
        assert_eq!(controlfp_s(&mut current, saved, 0x300), 0);
        assert_eq!(fegetround(), 0);

        // Status flags, in the control word's own bits.
        clearfp();
        assert_eq!(feraiseexcept(0x08 | 0x01), 0); // FE_DIVBYZERO | FE_INEXACT
        assert_eq!(fetestexcept(0x1f), 0x09);
        assert_eq!(statusfp() & 0x1f, 0x09); // _SW_ZERODIVIDE | _SW_INEXACT
        assert_eq!(clearfp() & 0x1f, 0x09);
        assert_eq!(statusfp() & 0x1f, 0);
    }
}

#[test]
fn math_has_the_windows_only_functions() {
    let dclass = crt!("_dclass": fn(f64) -> i16);
    let fpclass = crt!("_fpclass": fn(f64) -> i32);
    let lround = crt!("lround": fn(f64) -> i32);
    let llround = crt!("llround": fn(f64) -> i64);
    let sqrt = crt!("sqrt": fn(f64) -> f64);
    let pow = crt!("pow": fn(f64, f64) -> f64);
    let sinf = crt!("sinf": fn(f32) -> f32);
    let div = crt!("div": fn(i32, i32) -> u64);
    // SAFETY: plain calls.
    unsafe {
        assert_eq!(dclass(1.0), -1);
        assert_eq!(dclass(0.0), 0);
        assert_eq!(dclass(f64::INFINITY), 1);
        assert_eq!(dclass(f64::NAN), 2);
        assert_eq!(dclass(1e-310), -2);
        assert_eq!(fpclass(-0.0), 0x20); // _FPCLASS_NZ
        assert_eq!(fpclass(f64::NEG_INFINITY), 0x4); // _FPCLASS_NINF
        assert_eq!((lround(2.5), lround(-2.5), llround(1e15)), (3, -3, 1_000_000_000_000_000));
        assert_eq!(sqrt(2.0), 2f64.sqrt());
        assert_eq!(pow(2.0, 10.0), 1024.0);
        assert!((sinf(1.0) - 1f32.sin()).abs() < 1e-6);
        // div_t comes back in rax: quot in the low half.
        let r = div(-7, 2);
        assert_eq!(((r & 0xffff_ffff) as i32, (r >> 32) as i32), (-3, -1));
    }
}

#[test]
fn errno_and_messages_are_windows_own() {
    let strerror = crt!("strerror": fn(i32) -> *const c_char);
    let strerror_s = crt!("strerror_s": fn(*mut u8, usize, i32) -> i32);
    let get_errno = crt!("_get_errno": fn(*mut i32) -> i32);
    let mut buf = [0u8; 8];
    let mut e = 0;
    // SAFETY: plain calls; a buffer of 8.
    unsafe {
        assert_eq!(CStr::from_ptr(strerror(2)).to_str(), Ok("No such file or directory"));
        assert_eq!(CStr::from_ptr(strerror(34)).to_str(), Ok("Result too large"));
        assert_eq!(CStr::from_ptr(strerror(1000)).to_str(), Ok("Unknown error"));
        assert_eq!(strerror_s(buf.as_mut_ptr(), buf.len(), 2), 0);
        assert_eq!(text(&buf), "No such");
        clear_errno();
        let strtol = crt!("strtol": fn(*const u8, *mut *const u8, i32) -> i32);
        strtol(c("-99999999999").as_ptr(), std::ptr::null_mut(), 10);
        assert_eq!(get_errno(&mut e), 0);
        assert_eq!(e, ERANGE);
    }
    // Each thread has its own.
    std::thread::spawn(|| assert_eq!(errno(), 0)).join().unwrap();
}

#[test]
fn type_info_names_come_out_readable() {
    #[repr(C)]
    struct TypeInfoData {
        undecorated: usize,
        decorated: [u8; 40],
    }
    let name = crt!("__std_type_info_name": fn(*mut TypeInfoData, *mut c_void) -> *const c_char);
    let compare = crt!("__std_type_info_compare": fn(*const TypeInfoData, *const TypeInfoData) -> i32);
    let hash = crt!("__std_type_info_hash": fn(*const TypeInfoData) -> usize);
    let make = |s: &str| {
        let mut d = TypeInfoData { undecorated: 0, decorated: [0; 40] };
        d.decorated[..s.len()].copy_from_slice(s.as_bytes());
        d
    };
    let mut a = make(".?AVEngine@render@@");
    let mut b = make(".?AUPoint@@");
    let a2 = make(".?AVEngine@render@@");
    // SAFETY: type_info data as the compiler lays it out.
    unsafe {
        assert_eq!(CStr::from_ptr(name(&mut a, std::ptr::null_mut())).to_str(), Ok("class render::Engine"));
        assert_eq!(CStr::from_ptr(name(&mut b, std::ptr::null_mut())).to_str(), Ok("struct Point"));
        assert_ne!(a.undecorated, 0, "kept for the next call");
        assert_eq!(compare(&a, &a2), 0);
        assert_ne!(compare(&a, &b), 0);
        assert_eq!(hash(&a), hash(&a2));
    }
}

/// The fixture title, mapped with its C runtime imports bound here.
fn title() -> crate::image::Image {
    use crate::image::tests::{TITLE, bind};
    crate::image::Image::map(TITLE, crate::image::Placement::Anywhere, &mut bind).unwrap()
}

fn title_export(image: &crate::image::Image, name: &str) -> usize {
    match image.export(name) {
        Some(crate::image::Export::Address(at)) => at,
        other => panic!("{name}: {other:?}"),
    }
}

#[test]
fn the_titles_own_code_calls_the_crt() {
    let image = title();
    // SAFETY: the fixture's exports have these signatures.
    unsafe {
        let format: unsafe extern "win64" fn(*mut u8, usize) -> i32 = std::mem::transmute(title_export(&image, "title_format"));
        let mut out = [0u8; 64];
        let expected = "crt 42 2.500 deadbeefcafe wide 1.2e+04";
        assert_eq!(format(out.as_mut_ptr(), out.len()), expected.len() as i32);
        assert_eq!(text(&out), expected);
        // C99 truncation through the title's own variadic wrapper.
        assert_eq!(format(out.as_mut_ptr(), 8), expected.len() as i32);
        assert_eq!(text(&out), "crt 42 ");

        let sort: unsafe extern "win64" fn(*mut i32, usize) = std::mem::transmute(title_export(&image, "title_sort"));
        let mut v = [5, -1, 3, 3, 0, 9, -7];
        sort(v.as_mut_ptr(), v.len());
        assert_eq!(v, [-7, -1, 0, 3, 3, 5, 9]);

        let strings: unsafe extern "win64" fn(*const u8) -> i32 = std::mem::transmute(title_export(&image, "title_strings"));
        // 9 long, the copy matches, strcpy_s into 4 bytes refused with ERANGE.
        assert_eq!(strings(c("too long!").as_ptr()), 9 * 1000 + 100 + ERANGE);
    }
}

#[test]
fn longjmp_unwinds_through_the_titles_finally_blocks() {
    let image = title();
    // SAFETY: the fixture's export has this signature.
    unsafe {
        let jump: unsafe extern "win64" fn() -> i32 = std::mem::transmute(title_export(&image, "title_jump"));
        // longjmp(buffer, 7) from three frames down, each with a __finally.
        assert_eq!(jump(), 703);
        assert_eq!(jump(), 703, "and again: nothing left behind");
    }
}
