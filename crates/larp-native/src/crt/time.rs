//! `time.h`: the host's clock and time zone, Windows' `tm` (nine `int`s)
//! and the 64-bit names the headers' inline `time`, `localtime_s`, ...
//! call (`_time64`, `_localtime64_s`).

use std::cell::Cell;
use std::ffi::c_char;
use std::sync::OnceLock;

use super::errno::{EINVAL, ERANGE};
use super::string::{units, utf8_to_utf16, utf16_to_utf8};
use super::{Table, exports, invalid_parameter, set_errno};

/// Windows' `struct tm`.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Tm {
    pub sec: i32,
    pub min: i32,
    pub hour: i32,
    pub mday: i32,
    pub mon: i32,
    pub year: i32,
    pub wday: i32,
    pub yday: i32,
    pub isdst: i32,
}

fn from_host(t: &libc::tm) -> Tm {
    Tm {
        sec: t.tm_sec,
        min: t.tm_min,
        hour: t.tm_hour,
        mday: t.tm_mday,
        mon: t.tm_mon,
        year: t.tm_year,
        wday: t.tm_wday,
        yday: t.tm_yday,
        isdst: t.tm_isdst,
    }
}

fn to_host(t: &Tm) -> libc::tm {
    // SAFETY: a zeroed `tm` is valid; the fields are filled below.
    let mut h: libc::tm = unsafe { std::mem::zeroed() };
    h.tm_sec = t.sec;
    h.tm_min = t.min;
    h.tm_hour = t.hour;
    h.tm_mday = t.mday;
    h.tm_mon = t.mon;
    h.tm_year = t.year;
    h.tm_wday = t.wday;
    h.tm_yday = t.yday;
    h.tm_isdst = t.isdst;
    h
}

/// Windows refuses times before 1970 and after 3000-12-31 23:59:59 UTC.
const MAX_TIME64: i64 = 32_535_215_999;

fn now() -> std::time::Duration {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default()
}

unsafe extern "win64" fn _time64(out: *mut i64) -> i64 {
    let t = now().as_secs() as i64;
    if !out.is_null() {
        // SAFETY: the title's out parameter.
        unsafe { *out = t };
    }
    t
}

unsafe extern "win64" fn _time32(out: *mut i32) -> i32 {
    let t = now().as_secs() as i32;
    if !out.is_null() {
        // SAFETY: the title's out parameter.
        unsafe { *out = t };
    }
    t
}

fn broken_down(t: i64, local: bool) -> Option<Tm> {
    if !(0..=MAX_TIME64).contains(&t) {
        return None;
    }
    let time = t as libc::time_t;
    // SAFETY: a zeroed `tm` the host fills.
    let mut out: libc::tm = unsafe { std::mem::zeroed() };
    let ok = if local {
        // SAFETY: as above.
        unsafe { !libc::localtime_r(&time, &mut out).is_null() }
    } else {
        // SAFETY: as above.
        unsafe { !libc::gmtime_r(&time, &mut out).is_null() }
    };
    ok.then(|| from_host(&out))
}

unsafe fn to_tm_s(out: *mut Tm, t: *const i64, local: bool, name: &str) -> i32 {
    if out.is_null() {
        invalid_parameter(name);
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's struct and time.
    unsafe {
        out.write_unaligned(Tm { sec: -1, min: -1, hour: -1, mday: -1, mon: -1, year: -1, wday: -1, yday: -1, isdst: -1 });
        if t.is_null() {
            invalid_parameter(name);
            set_errno(EINVAL);
            return EINVAL;
        }
        match broken_down(*t, local) {
            Some(tm) => {
                out.write_unaligned(tm);
                0
            }
            None => {
                invalid_parameter(name);
                set_errno(EINVAL);
                EINVAL
            }
        }
    }
}

thread_local! {
    static STATIC_TM: Cell<Tm> = const { Cell::new(Tm { sec: 0, min: 0, hour: 0, mday: 0, mon: 0, year: 0, wday: 0, yday: 0, isdst: 0 }) };
}

unsafe fn to_tm_static(t: *const i64, local: bool) -> *mut Tm {
    if t.is_null() {
        set_errno(EINVAL);
        return std::ptr::null_mut();
    }
    // SAFETY: the title's time.
    match broken_down(unsafe { *t }, local) {
        Some(tm) => STATIC_TM.with(|c| {
            c.set(tm);
            c.as_ptr()
        }),
        None => {
            set_errno(EINVAL);
            std::ptr::null_mut()
        }
    }
}

unsafe extern "win64" fn _localtime64_s(out: *mut Tm, t: *const i64) -> i32 {
    // SAFETY: as `to_tm_s`.
    unsafe { to_tm_s(out, t, true, "_localtime64_s") }
}

unsafe extern "win64" fn _gmtime64_s(out: *mut Tm, t: *const i64) -> i32 {
    // SAFETY: as `to_tm_s`.
    unsafe { to_tm_s(out, t, false, "_gmtime64_s") }
}

unsafe extern "win64" fn _localtime64(t: *const i64) -> *mut Tm {
    // SAFETY: as `to_tm_static`.
    unsafe { to_tm_static(t, true) }
}

unsafe extern "win64" fn _gmtime64(t: *const i64) -> *mut Tm {
    // SAFETY: as `to_tm_static`.
    unsafe { to_tm_static(t, false) }
}

unsafe extern "win64" fn _localtime32_s(out: *mut Tm, t: *const i32) -> i32 {
    // SAFETY: the title's time.
    let wide = if t.is_null() { None } else { Some(i64::from(unsafe { *t })) };
    // SAFETY: as `to_tm_s`.
    unsafe { to_tm_s(out, wide.as_ref().map_or(std::ptr::null(), |w| w), true, "_localtime32_s") }
}

unsafe extern "win64" fn _gmtime32_s(out: *mut Tm, t: *const i32) -> i32 {
    // SAFETY: the title's time.
    let wide = if t.is_null() { None } else { Some(i64::from(unsafe { *t })) };
    // SAFETY: as `to_tm_s`.
    unsafe { to_tm_s(out, wide.as_ref().map_or(std::ptr::null(), |w| w), false, "_gmtime32_s") }
}

unsafe fn make_time(tm: *mut Tm, local: bool) -> i64 {
    if tm.is_null() {
        invalid_parameter("_mktime64");
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the title's struct, normalized in place as C says.
    unsafe {
        let mut h = to_host(&tm.read_unaligned());
        let t = if local { libc::mktime(&mut h) } else { libc::timegm(&mut h) };
        let t = t as i64;
        if !(0..=MAX_TIME64).contains(&t) {
            set_errno(EINVAL);
            return -1;
        }
        tm.write_unaligned(from_host(&h));
        t
    }
}

unsafe extern "win64" fn _mktime64(tm: *mut Tm) -> i64 {
    // SAFETY: as `make_time`.
    unsafe { make_time(tm, true) }
}

unsafe extern "win64" fn _mkgmtime64(tm: *mut Tm) -> i64 {
    // SAFETY: as `make_time`.
    unsafe { make_time(tm, false) }
}

unsafe extern "win64" fn _mktime32(tm: *mut Tm) -> i32 {
    // SAFETY: as `make_time`.
    let t = unsafe { make_time(tm, true) };
    if t > i64::from(i32::MAX) { -1 } else { t as i32 }
}

unsafe extern "win64" fn _mkgmtime32(tm: *mut Tm) -> i32 {
    // SAFETY: as `make_time`.
    let t = unsafe { make_time(tm, false) };
    if t > i64::from(i32::MAX) { -1 } else { t as i32 }
}

unsafe extern "win64" fn _difftime64(a: i64, b: i64) -> f64 {
    (a - b) as f64
}

unsafe extern "win64" fn _difftime32(a: i32, b: i32) -> f64 {
    f64::from(a) - f64::from(b)
}

fn start() -> std::time::Instant {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    *START.get_or_init(std::time::Instant::now)
}

/// `clock`: milliseconds since the process started (`CLOCKS_PER_SEC` is
/// 1000; Windows counts wall time, not CPU time).
unsafe extern "win64" fn clock() -> i32 {
    start().elapsed().as_millis().min(i32::MAX as u128) as i32
}

/// `struct _timespec64`.
#[repr(C)]
struct Timespec64 {
    sec: i64,
    nsec: i32,
}

unsafe extern "win64" fn _timespec64_get(ts: *mut Timespec64, base: i32) -> i32 {
    if ts.is_null() || base != 1 {
        invalid_parameter("timespec_get");
        set_errno(EINVAL);
        return 0;
    }
    let d = now();
    // SAFETY: the title's struct.
    unsafe { ts.write_unaligned(Timespec64 { sec: d.as_secs() as i64, nsec: d.subsec_nanos() as i32 }) };
    base
}

/// `struct __timeb64`.
#[repr(C)]
struct Timeb64 {
    time: i64,
    millitm: u16,
    timezone: i16,
    dstflag: i16,
}

unsafe extern "win64" fn _ftime64_s(out: *mut Timeb64) -> i32 {
    if out.is_null() {
        invalid_parameter("_ftime64_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    let d = now();
    let zone = zone();
    let dst = broken_down(d.as_secs() as i64, true).is_some_and(|t| t.isdst > 0);
    // SAFETY: the title's struct.
    unsafe {
        out.write_unaligned(Timeb64 {
            time: d.as_secs() as i64,
            millitm: d.subsec_millis() as u16,
            timezone: (zone.timezone / 60) as i16,
            dstflag: i16::from(dst),
        })
    };
    0
}

unsafe extern "win64" fn _ftime64(out: *mut Timeb64) {
    // SAFETY: as `_ftime64_s`.
    unsafe { _ftime64_s(out) };
}

// --- the time zone ----------------------------------------------------------

/// The host's zone, as Windows' globals describe it.
struct Zone {
    /// Seconds west of UTC in standard time (`_timezone`).
    timezone: i32,
    daylight: i32,
    dstbias: i32,
    names: [CString2; 2],
}

/// A zone name, narrow and wide, NUL-terminated.
struct CString2 {
    narrow: Vec<u8>,
}

fn zone() -> &'static Zone {
    static ZONE: OnceLock<Zone> = OnceLock::new();
    ZONE.get_or_init(|| {
        let year_start = {
            let t = now().as_secs() as i64;
            t - t % 31_556_952
        };
        let offset_at = |t: i64| -> (i64, Vec<u8>) {
            let time = t as libc::time_t;
            // SAFETY: a zeroed `tm` the host fills.
            let mut tm: libc::tm = unsafe { std::mem::zeroed() };
            // SAFETY: as above.
            unsafe { libc::localtime_r(&time, &mut tm) };
            let name = if tm.tm_zone.is_null() {
                Vec::new()
            } else {
                // SAFETY: the host's zone name.
                unsafe { std::ffi::CStr::from_ptr(tm.tm_zone) }.to_bytes().to_vec()
            };
            (tm.tm_gmtoff as i64, name)
        };
        let (january, jan_name) = offset_at(year_start + 15 * 86_400);
        let (july, jul_name) = offset_at(year_start + 196 * 86_400);
        let (standard, std_name, dst_name) =
            if january <= july { (january, jan_name, jul_name) } else { (july, jul_name, jan_name) };
        let daylight = i32::from(january != july);
        let with_nul = |mut v: Vec<u8>| {
            v.push(0);
            v
        };
        Zone {
            timezone: -standard as i32,
            daylight,
            dstbias: if daylight != 0 { -3600 } else { 0 },
            names: [CString2 { narrow: with_nul(std_name) }, CString2 { narrow: with_nul(dst_name) }],
        }
    })
}

static mut TIMEZONE: i32 = 0;
static mut DAYLIGHT: i32 = 0;
static mut DSTBIAS: i32 = 0;
static mut TZNAME: [*const c_char; 2] = [std::ptr::null(); 2];

fn publish_zone() {
    let z = zone();
    // SAFETY: plain stores to the globals the title reads; every writer
    // stores the same values.
    unsafe {
        TIMEZONE = z.timezone;
        DAYLIGHT = z.daylight;
        DSTBIAS = z.dstbias;
        TZNAME = [z.names[0].narrow.as_ptr().cast(), z.names[1].narrow.as_ptr().cast()];
    }
}

unsafe extern "win64" fn _tzset() {
    publish_zone();
}

unsafe extern "win64" fn __timezone() -> *mut i32 {
    publish_zone();
    &raw mut TIMEZONE
}

unsafe extern "win64" fn __daylight() -> *mut i32 {
    publish_zone();
    &raw mut DAYLIGHT
}

unsafe extern "win64" fn __dstbias() -> *mut i32 {
    publish_zone();
    &raw mut DSTBIAS
}

unsafe extern "win64" fn __tzname() -> *mut [*const c_char; 2] {
    publish_zone();
    &raw mut TZNAME
}

unsafe extern "win64" fn _get_timezone(out: *mut i32) -> i32 {
    if out.is_null() {
        return EINVAL;
    }
    // SAFETY: the title's out parameter.
    unsafe { *out = zone().timezone };
    0
}

unsafe extern "win64" fn _get_daylight(out: *mut i32) -> i32 {
    if out.is_null() {
        return EINVAL;
    }
    // SAFETY: the title's out parameter.
    unsafe { *out = zone().daylight };
    0
}

unsafe extern "win64" fn _get_dstbias(out: *mut i32) -> i32 {
    if out.is_null() {
        return EINVAL;
    }
    // SAFETY: the title's out parameter.
    unsafe { *out = zone().dstbias };
    0
}

unsafe extern "win64" fn _get_tzname(written: *mut usize, buf: *mut c_char, size: usize, index: i32) -> i32 {
    let Some(name) = usize::try_from(index).ok().and_then(|i| zone().names.get(i)) else {
        set_errno(EINVAL);
        return EINVAL;
    };
    let n = &name.narrow;
    // SAFETY: the title's out parameter and buffer.
    unsafe {
        if !written.is_null() {
            *written = n.len();
        }
        if buf.is_null() {
            return 0;
        }
        if n.len() > size {
            return ERANGE;
        }
        std::ptr::copy_nonoverlapping(n.as_ptr(), buf.cast::<u8>(), n.len());
    }
    0
}

// --- formatting -------------------------------------------------------------

/// `strftime` by the host's, with Windows' `#` flag (no leading zeros)
/// dropped.
fn format_time(format: &[u8], tm: &Tm) -> Option<Vec<u8>> {
    let mut fmt = Vec::with_capacity(format.len() + 1);
    let mut i = 0;
    while i < format.len() {
        fmt.push(format[i]);
        if format[i] == b'%' && format.get(i + 1) == Some(&b'#') {
            i += 1;
        }
        i += 1;
    }
    fmt.push(0);
    let h = to_host(tm);
    let mut cap = 256;
    loop {
        let mut out = vec![0u8; cap];
        // SAFETY: a buffer of `cap` bytes; a NUL-terminated format.
        let n = unsafe { libc::strftime(out.as_mut_ptr().cast(), cap, fmt.as_ptr().cast(), &h) };
        if n > 0 || fmt.len() == 1 {
            out.truncate(n);
            return Some(out);
        }
        if cap > 1 << 16 {
            return Some(Vec::new());
        }
        cap *= 8;
    }
}

unsafe extern "win64" fn strftime(buf: *mut c_char, max: usize, fmt: *const c_char, tm: *const Tm) -> usize {
    if buf.is_null() || fmt.is_null() || tm.is_null() || max == 0 {
        invalid_parameter("strftime");
        set_errno(EINVAL);
        return 0;
    }
    // SAFETY: the title's format, struct and buffer.
    unsafe {
        let Some(out) = format_time(units(fmt.cast::<u8>()), &tm.read_unaligned()) else { return 0 };
        if out.len() >= max {
            *buf = 0;
            set_errno(ERANGE);
            return 0;
        }
        std::ptr::copy_nonoverlapping(out.as_ptr(), buf.cast::<u8>(), out.len());
        *buf.add(out.len()) = 0;
        out.len()
    }
}

unsafe extern "win64" fn wcsftime(buf: *mut u16, max: usize, fmt: *const u16, tm: *const Tm) -> usize {
    if buf.is_null() || fmt.is_null() || tm.is_null() || max == 0 {
        invalid_parameter("wcsftime");
        set_errno(EINVAL);
        return 0;
    }
    // SAFETY: the title's format, struct and buffer.
    unsafe {
        let narrow_fmt = utf16_to_utf8(units(fmt));
        let Some(out) = format_time(&narrow_fmt, &tm.read_unaligned()) else { return 0 };
        let out = utf8_to_utf16(&out).unwrap_or_default();
        if out.len() >= max {
            *buf = 0;
            set_errno(ERANGE);
            return 0;
        }
        std::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
        *buf.add(out.len()) = 0;
        out.len()
    }
}

/// `asctime`'s text: `Wed Jan 02 02:03:55 1980\n`.
fn asctime_text(tm: &Tm) -> Option<String> {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let day = DAYS.get(usize::try_from(tm.wday).ok()?)?;
    let month = MONTHS.get(usize::try_from(tm.mon).ok()?)?;
    Some(format!("{day} {month} {:02} {:02}:{:02}:{:02} {}\n", tm.mday, tm.hour, tm.min, tm.sec, 1900 + tm.year))
}

unsafe extern "win64" fn asctime_s(buf: *mut c_char, size: usize, tm: *const Tm) -> i32 {
    if buf.is_null() || tm.is_null() || size < 26 {
        invalid_parameter("asctime_s");
        set_errno(EINVAL);
        return EINVAL;
    }
    // SAFETY: the title's struct and buffer of `size >= 26` bytes.
    unsafe {
        let Some(text) = asctime_text(&tm.read_unaligned()) else {
            *buf = 0;
            set_errno(EINVAL);
            return EINVAL;
        };
        std::ptr::copy_nonoverlapping(text.as_ptr(), buf.cast::<u8>(), text.len());
        *buf.add(text.len()) = 0;
    }
    0
}

thread_local! {
    static ASCTIME: Cell<[u8; 26]> = const { Cell::new([0; 26]) };
}

unsafe extern "win64" fn asctime(tm: *const Tm) -> *mut c_char {
    let mut buf = [0u8; 26];
    // SAFETY: a buffer of 26 bytes.
    if unsafe { asctime_s(buf.as_mut_ptr().cast(), 26, tm) } != 0 {
        return std::ptr::null_mut();
    }
    ASCTIME.with(|c| {
        c.set(buf);
        c.as_ptr().cast()
    })
}

unsafe extern "win64" fn _ctime64_s(buf: *mut c_char, size: usize, t: *const i64) -> i32 {
    let mut tm = Tm::default();
    // SAFETY: the title's time; our struct.
    let e = unsafe { to_tm_s(&mut tm, t, true, "_ctime64_s") };
    if e != 0 {
        return e;
    }
    // SAFETY: the title's buffer.
    unsafe { asctime_s(buf, size, &tm) }
}

unsafe extern "win64" fn _ctime64(t: *const i64) -> *mut c_char {
    // SAFETY: the title's time.
    let tm = unsafe { to_tm_static(t, true) };
    if tm.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: our struct.
    unsafe { asctime(tm) }
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: _time64, _time32, _localtime64_s, _gmtime64_s, _localtime64, _gmtime64, _localtime32_s, _gmtime32_s,
        _mktime64, _mkgmtime64, _mktime32, _mkgmtime32, _difftime64, _difftime32, clock, _timespec64_get, _ftime64_s,
        _ftime64, _tzset, __timezone, __daylight, __dstbias, __tzname, _get_timezone, _get_daylight, _get_dstbias,
        _get_tzname, strftime, wcsftime, asctime_s, asctime, _ctime64_s, _ctime64);
    let aliases: &[(&'static str, &'static str)] = &[
        ("_strftime_l", "strftime"),
        ("_wcsftime_l", "wcsftime"),
        ("_Strftime", "strftime"),
    ];
    for &(alias, name) in aliases {
        let at = t[name];
        t.insert(alias, at);
    }
    start();
}
