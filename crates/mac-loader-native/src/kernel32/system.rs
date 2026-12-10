//! The system and the process: clocks and calendar time, system and
//! processor information, memory status, the version, the process (exit,
//! command line, environment, times), errors, the exception API over
//! [`crate::exception`], and the debugging functions.

use std::ffi::c_char;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{CURRENT_PROCESS, CURRENT_THREAD, Table, error, fail, out_a, out_w, text_a, text_w};
use crate::crt::exports;
use crate::exception::{self, Context, ExceptionPointers, VectoredHandler};
use crate::{shared, teb};

// --- clocks ----------------------------------------------------------------------

/// 1970-01-01 as a `FILETIME` (100 ns units since 1601-01-01).
pub(crate) const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

/// A host time as a `FILETIME`.
pub(crate) fn filetime_of(t: SystemTime) -> u64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => FILETIME_UNIX_EPOCH + (d.as_nanos() / 100) as u64,
        Err(e) => FILETIME_UNIX_EPOCH.saturating_sub((e.duration().as_nanos() / 100) as u64),
    }
}

fn now() -> u64 {
    filetime_of(SystemTime::now())
}

/// The monotonic clock in 100 ns units (Windows' interrupt time).
fn monotonic() -> u64 {
    // SAFETY: a timespec to fill.
    let mut t: libc::timespec = unsafe { std::mem::zeroed() };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as u64 * 10_000_000 + t.tv_nsec as u64 / 100
}

/// `QueryPerformanceFrequency`: 10 MHz, what `KUSER_SHARED_DATA` says and
/// what Windows 10 reports on most machines.
const QPC_FREQUENCY: i64 = 10_000_000;

unsafe extern "win64" fn QueryPerformanceCounter(counter: *mut i64) -> i32 {
    // SAFETY: the caller's out parameter.
    unsafe { *counter = monotonic() as i64 };
    1
}

unsafe extern "win64" fn QueryPerformanceFrequency(frequency: *mut i64) -> i32 {
    // SAFETY: the caller's out parameter.
    unsafe { *frequency = QPC_FREQUENCY };
    1
}

unsafe extern "win64" fn GetTickCount() -> u32 {
    (monotonic() / 10_000) as u32
}

unsafe extern "win64" fn GetTickCount64() -> u64 {
    monotonic() / 10_000
}

unsafe extern "win64" fn QueryUnbiasedInterruptTime(time: *mut u64) -> i32 {
    // SAFETY: the caller's out parameter.
    unsafe { *time = monotonic() };
    1
}

unsafe extern "win64" fn QueryInterruptTime(time: *mut u64) {
    // SAFETY: the caller's out parameter.
    unsafe { *time = monotonic() };
}

unsafe extern "win64" fn GetSystemTimeAsFileTime(time: *mut u64) {
    // SAFETY: the caller's FILETIME (4-byte aligned).
    unsafe { time.write_unaligned(now()) };
}

unsafe extern "win64" fn GetSystemTimeAdjustment(adjustment: *mut u32, increment: *mut u32, disabled: *mut i32) -> i32 {
    // SAFETY: the caller's out parameters. 15.625 ms, the usual tick.
    unsafe {
        *adjustment = 156_250;
        *increment = 156_250;
        *disabled = 1;
    }
    1
}

/// `SYSTEMTIME`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SystemTimeFields {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

/// Days from 1970-01-01 to a civil date (proleptic Gregorian).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day counted from 1970-01-01.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// Days between 1601-01-01 and 1970-01-01.
const DAYS_1601_TO_1970: i64 = 134_774;

pub(crate) fn system_time(ft: u64) -> SystemTimeFields {
    let ms = ft / 10_000;
    let days = (ms / 86_400_000) as i64;
    let rest = ms % 86_400_000;
    let (year, month, day) = civil_from_days(days - DAYS_1601_TO_1970);
    SystemTimeFields {
        year: year as u16,
        month: month as u16,
        // 1601-01-01 was a Monday.
        day_of_week: ((days + 1) % 7) as u16,
        day: day as u16,
        hour: (rest / 3_600_000) as u16,
        minute: (rest / 60_000 % 60) as u16,
        second: (rest / 1000 % 60) as u16,
        milliseconds: (rest % 1000) as u16,
    }
}

pub(crate) fn file_time(st: &SystemTimeFields) -> Option<u64> {
    let leap = |y: u16| (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400);
    let days_in_month = match st.month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap(st.year) => 29,
        2 => 28,
        _ => return None,
    };
    if !(1601..=30827).contains(&st.year)
        || !(1..=days_in_month).contains(&st.day)
        || st.hour > 23
        || st.minute > 59
        || st.second > 59
        || st.milliseconds > 999
    {
        return None;
    }
    let days = days_from_civil(i64::from(st.year), i64::from(st.month), i64::from(st.day)) + DAYS_1601_TO_1970;
    let ms = days as u64 * 86_400_000
        + u64::from(st.hour) * 3_600_000
        + u64::from(st.minute) * 60_000
        + u64::from(st.second) * 1000
        + u64::from(st.milliseconds);
    Some(ms * 10_000)
}

/// The host's offset from UTC now, in seconds (east positive).
fn local_offset() -> i64 {
    // SAFETY: the current time, and a tm to fill.
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff as i64
    }
}

fn shift(ft: u64, seconds: i64) -> u64 {
    (ft as i64 + seconds * 10_000_000) as u64
}

unsafe extern "win64" fn GetSystemTime(st: *mut SystemTimeFields) {
    // SAFETY: the caller's SYSTEMTIME.
    unsafe { st.write_unaligned(system_time(now())) };
}

unsafe extern "win64" fn GetLocalTime(st: *mut SystemTimeFields) {
    // SAFETY: as above.
    unsafe { st.write_unaligned(system_time(shift(now(), local_offset()))) };
}

unsafe extern "win64" fn FileTimeToSystemTime(ft: *const u64, st: *mut SystemTimeFields) -> i32 {
    // SAFETY: the caller's FILETIME and SYSTEMTIME.
    let ft = unsafe { ft.read_unaligned() };
    if ft >= 1 << 63 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    unsafe { st.write_unaligned(system_time(ft)) };
    1
}

unsafe extern "win64" fn SystemTimeToFileTime(st: *const SystemTimeFields, ft: *mut u64) -> i32 {
    // SAFETY: as above.
    let fields = unsafe { st.read_unaligned() };
    match file_time(&fields) {
        Some(t) => {
            unsafe { ft.write_unaligned(t) };
            1
        }
        None => fail(error::INVALID_PARAMETER, 0),
    }
}

unsafe extern "win64" fn FileTimeToLocalFileTime(ft: *const u64, local: *mut u64) -> i32 {
    // SAFETY: the caller's FILETIMEs.
    unsafe { local.write_unaligned(shift(ft.read_unaligned(), local_offset())) };
    1
}

unsafe extern "win64" fn LocalFileTimeToFileTime(local: *const u64, ft: *mut u64) -> i32 {
    // SAFETY: as above.
    unsafe { ft.write_unaligned(shift(local.read_unaligned(), -local_offset())) };
    1
}

/// `TIME_ZONE_INFORMATION`'s bias (minutes, UTC = local + bias) of a zone
/// given, or the host's.
unsafe fn bias_seconds(zone: *const i32) -> i64 {
    // SAFETY: the caller's zone, if any.
    if zone.is_null() { -local_offset() } else { i64::from(unsafe { *zone }) * 60 }
}

unsafe extern "win64" fn SystemTimeToTzSpecificLocalTime(
    zone: *const i32,
    utc: *const SystemTimeFields,
    local: *mut SystemTimeFields,
) -> i32 {
    // SAFETY: the caller's structures.
    let fields = unsafe { utc.read_unaligned() };
    let Some(ft) = file_time(&fields) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    unsafe { local.write_unaligned(system_time(shift(ft, -bias_seconds(zone)))) };
    1
}

unsafe extern "win64" fn TzSpecificLocalTimeToSystemTime(
    zone: *const i32,
    local: *const SystemTimeFields,
    utc: *mut SystemTimeFields,
) -> i32 {
    // SAFETY: as above.
    let fields = unsafe { local.read_unaligned() };
    let Some(ft) = file_time(&fields) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    unsafe { utc.write_unaligned(system_time(shift(ft, bias_seconds(zone)))) };
    1
}

/// `GetTimeZoneInformation` (172 bytes): the host's current offset as the
/// bias, no daylight rules (`TIME_ZONE_ID_UNKNOWN`).
unsafe extern "win64" fn GetTimeZoneInformation(info: *mut u8) -> u32 {
    // SAFETY: the caller's structure.
    unsafe {
        std::ptr::write_bytes(info, 0, 172);
        info.cast::<i32>().write_unaligned((-local_offset() / 60) as i32);
        let name: Vec<u16> = "Local Time".encode_utf16().collect();
        std::ptr::copy_nonoverlapping(name.as_ptr().cast::<u8>(), info.add(4), name.len() * 2);
        std::ptr::copy_nonoverlapping(name.as_ptr().cast::<u8>(), info.add(88), name.len() * 2);
    }
    0
}

unsafe extern "win64" fn CompareFileTime(a: *const u64, b: *const u64) -> i32 {
    // SAFETY: the caller's FILETIMEs.
    let (a, b) = unsafe { (a.read_unaligned(), b.read_unaligned()) };
    a.cmp(&b) as i32
}

// --- system information --------------------------------------------------------------

/// How many processors the title is told of (the PEB's count).
pub(crate) fn processors() -> u32 {
    let peb = teb::peb();
    if peb != 0 {
        // SAFETY: the process's PEB.
        let n = unsafe { *((peb + teb::offsets::PEB_NUMBER_OF_PROCESSORS) as *const u32) };
        if n > 0 {
            return n;
        }
    }
    std::thread::available_parallelism().map_or(8, |n| n.get() as u32)
}

/// The process's affinity mask: every processor.
pub(crate) fn process_affinity() -> usize {
    match processors() {
        n @ 0..64 => (1usize << n) - 1,
        _ => usize::MAX,
    }
}

/// `SYSTEM_INFO`.
#[repr(C)]
struct SystemInfo {
    architecture: u16,
    reserved: u16,
    page_size: u32,
    minimum_address: usize,
    maximum_address: usize,
    active_processor_mask: usize,
    number_of_processors: u32,
    processor_type: u32,
    allocation_granularity: u32,
    processor_level: u16,
    processor_revision: u16,
}

const _: () = assert!(std::mem::size_of::<SystemInfo>() == 48);

unsafe extern "win64" fn GetSystemInfo(info: *mut SystemInfo) {
    // SAFETY: the caller's structure.
    unsafe {
        info.write(SystemInfo {
            architecture: 9, // PROCESSOR_ARCHITECTURE_AMD64
            reserved: 0,
            page_size: crate::vm::PAGE as u32,
            minimum_address: 0x1_0000,
            maximum_address: crate::vm::USER_LIMIT - 0xffff,
            active_processor_mask: process_affinity(),
            number_of_processors: processors(),
            processor_type: 8664, // PROCESSOR_AMD_X8664
            allocation_granularity: crate::vm::GRANULARITY as u32,
            // Zen 2: family 0x17, model 0x31 (what the consoles report).
            processor_level: 0x17,
            processor_revision: 0x3100,
        });
    }
}

/// The machine's memory: what `KUSER_SHARED_DATA` was told when mapped,
/// else the host's.
fn physical_memory() -> u64 {
    // SAFETY: a query of the host.
    let host = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) as u64 * libc::sysconf(libc::_SC_PAGESIZE) as u64 };
    if crate::vm::query(shared::ADDRESS).is_some_and(|q| q.state == crate::vm::MEM_COMMIT) {
        // SAFETY: the mapped shared page.
        let pages =
            unsafe { ((shared::ADDRESS + shared::offsets::NUMBER_OF_PHYSICAL_PAGES) as *const u32).read_volatile() };
        if pages > 0 {
            return u64::from(pages) * crate::vm::PAGE as u64;
        }
    }
    host
}

fn available_memory(total: u64) -> u64 {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: a query of the host.
        let free = unsafe { libc::sysconf(libc::_SC_AVPHYS_PAGES) as u64 * libc::sysconf(libc::_SC_PAGESIZE) as u64 };
        free.min(total)
    }
    #[cfg(not(target_os = "linux"))]
    {
        // macOS keeps most memory in caches it gives back: call half free.
        total / 2
    }
}

/// `MEMORYSTATUSEX`.
#[repr(C)]
struct MemoryStatus {
    length: u32,
    memory_load: u32,
    total_physical: u64,
    available_physical: u64,
    total_page_file: u64,
    available_page_file: u64,
    total_virtual: u64,
    available_virtual: u64,
    available_extended_virtual: u64,
}

const _: () = assert!(std::mem::size_of::<MemoryStatus>() == 64);

unsafe extern "win64" fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32 {
    // SAFETY: the caller's structure; its length is checked.
    if unsafe { (*status).length } as usize != std::mem::size_of::<MemoryStatus>() {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let total = physical_memory();
    let available = available_memory(total);
    let user_space = (crate::vm::USER_LIMIT + 1 - 0x1_0000) as u64;
    // SAFETY: as above.
    unsafe {
        status.write(MemoryStatus {
            length: 64,
            memory_load: (100 - available * 100 / total.max(1)) as u32,
            total_physical: total,
            available_physical: available,
            total_page_file: total * 2,
            available_page_file: available + total,
            total_virtual: user_space,
            available_virtual: user_space,
            available_extended_virtual: 0,
        });
    }
    1
}

unsafe extern "win64" fn GetPhysicallyInstalledSystemMemory(kilobytes: *mut u64) -> i32 {
    // SAFETY: the caller's out parameter.
    unsafe { *kilobytes = physical_memory() / 1024 };
    1
}

/// `IsProcessorFeaturePresent`: what this CPU (Rosetta's, on a Mac) has.
unsafe extern "win64" fn IsProcessorFeaturePresent(feature: u32) -> i32 {
    let present = match feature {
        2 | 3 | 6 | 8 | 9 | 10 | 12 | 23 => true, // cmpxchg8b, MMX, SSE, rdtsc, PAE, SSE2, NX, fastfail
        13 => std::is_x86_feature_detected!("sse3"),
        14 => std::is_x86_feature_detected!("cmpxchg16b"),
        17 => std::is_x86_feature_detected!("xsave"),
        28 => std::is_x86_feature_detected!("rdrand"),
        32 => rdtscp(),
        36 => std::is_x86_feature_detected!("ssse3"),
        37 => std::is_x86_feature_detected!("sse4.1"),
        38 => std::is_x86_feature_detected!("sse4.2"),
        39 => std::is_x86_feature_detected!("avx"),
        40 => std::is_x86_feature_detected!("avx2"),
        41 => std::is_x86_feature_detected!("avx512f"),
        _ => false,
    };
    i32::from(present)
}

/// Whether the CPU has `rdtscp` (CPUID 0x80000001, EDX bit 27).
fn rdtscp() -> bool {
    use std::arch::x86_64::__cpuid;
    // The extended leaf is checked before it is read.
    __cpuid(0x8000_0000).eax >= 0x8000_0001 && __cpuid(0x8000_0001).edx & (1 << 27) != 0
}

/// `SYSTEM_LOGICAL_PROCESSOR_INFORMATION` records: one core per processor
/// (no SMT: Apple's cores have none), one package, one NUMA node.
unsafe extern "win64" fn GetLogicalProcessorInformation(buf: *mut u8, length: *mut u32) -> i32 {
    let n = processors() as usize;
    let records = n + 2;
    let needed = (records * 32) as u32;
    // SAFETY: the caller's in/out length and buffer.
    unsafe {
        if buf.is_null() || *length < needed {
            *length = needed;
            return fail(error::INSUFFICIENT_BUFFER, 0);
        }
        std::ptr::write_bytes(buf, 0, needed as usize);
        let put = |i: usize, mask: usize, relationship: u32| {
            let at = buf.add(i * 32);
            at.cast::<usize>().write_unaligned(mask);
            at.add(8).cast::<u32>().write_unaligned(relationship);
        };
        for core in 0..n.min(64) {
            put(core, 1 << core, 0); // RelationProcessorCore
        }
        put(n, process_affinity(), 3); // RelationProcessorPackage
        put(n + 1, process_affinity(), 1); // RelationNumaNode (node 0)
        *length = needed;
    }
    1
}

/// `GetLogicalProcessorInformationEx`: the same machine in the variable
/// records (48 bytes each for cores, packages and nodes).
unsafe extern "win64" fn GetLogicalProcessorInformationEx(relationship: u32, buf: *mut u8, length: *mut u32) -> i32 {
    let n = processors().min(64) as usize;
    let mut records: Vec<(u32, usize)> = Vec::new();
    let all = relationship == 0xffff;
    if all || relationship == 0 {
        records.extend((0..n).map(|core| (0, 1usize << core)));
    }
    if all || relationship == 3 {
        records.push((3, process_affinity()));
    }
    if all || relationship == 1 {
        records.push((1, process_affinity()));
    }
    if all || relationship == 4 {
        // RelationGroup: one group of every processor.
        records.push((4, process_affinity()));
    }
    let needed = (records.len() * 48) as u32;
    // SAFETY: the caller's in/out length and buffer.
    unsafe {
        if buf.is_null() || *length < needed {
            *length = needed;
            return fail(error::INSUFFICIENT_BUFFER, 0);
        }
        std::ptr::write_bytes(buf, 0, needed as usize);
        for (i, &(kind, mask)) in records.iter().enumerate() {
            let at = buf.add(i * 48);
            at.cast::<u32>().write_unaligned(kind);
            at.add(4).cast::<u32>().write_unaligned(48);
            if kind == 4 {
                // GROUP_RELATIONSHIP: max and active group counts, then the
                // group: max and active processors, reserved, its mask.
                at.add(8).cast::<u16>().write_unaligned(1);
                at.add(10).cast::<u16>().write_unaligned(1);
                at.add(32).write(n as u8);
                at.add(33).write(n as u8);
                at.add(40).cast::<usize>().write_unaligned(mask);
            } else {
                // PROCESSOR / NUMA_NODE_RELATIONSHIP: one GROUP_AFFINITY.
                at.add(30).cast::<u16>().write_unaligned(1);
                at.add(32).cast::<usize>().write_unaligned(mask);
            }
        }
        *length = needed;
    }
    1
}

unsafe extern "win64" fn GetActiveProcessorCount(_group: u16) -> u32 {
    processors()
}

unsafe extern "win64" fn GetActiveProcessorGroupCount() -> u16 {
    1
}

unsafe extern "win64" fn GetNumaHighestNodeNumber(node: *mut u32) -> i32 {
    // SAFETY: the caller's out parameter.
    unsafe { *node = 0 };
    1
}

// --- the version ------------------------------------------------------------------

const MAJOR: u32 = 10;
const MINOR: u32 = 0;
const BUILD: u32 = 19041;

/// Fills `OSVERSIONINFO(EX)W` or `A` (by `wide`): Windows 10, 2004.
unsafe fn write_version(info: *mut u8, wide: bool) -> bool {
    // SAFETY: the caller's structure, its size given first.
    unsafe {
        let size = info.cast::<u32>().read_unaligned() as usize;
        let (base, ex) = if wide { (276, 284) } else { (148, 156) };
        if size != base && size != ex {
            return false;
        }
        std::ptr::write_bytes(info.add(4), 0, size - 4);
        for (i, v) in [MAJOR, MINOR, BUILD, 2].into_iter().enumerate() {
            info.add(4 + i * 4).cast::<u32>().write_unaligned(v);
        }
        if size == ex {
            // VER_NT_WORKSTATION, after the service pack and suite words.
            info.add(base + 6).write(1);
        }
    }
    true
}

unsafe extern "win64" fn GetVersionExW(info: *mut u8) -> i32 {
    // SAFETY: the caller's structure.
    if unsafe { write_version(info, true) } { 1 } else { fail(error::INSUFFICIENT_BUFFER, 0) }
}

unsafe extern "win64" fn GetVersionExA(info: *mut u8) -> i32 {
    // SAFETY: as above.
    if unsafe { write_version(info, false) } { 1 } else { fail(error::INSUFFICIENT_BUFFER, 0) }
}

unsafe extern "win64" fn RtlGetVersion(info: *mut u8) -> u32 {
    // SAFETY: as above.
    if unsafe { write_version(info, true) } { 0 } else { 0xC000_000D }
}

unsafe extern "win64" fn GetVersion() -> u32 {
    BUILD << 16 | MINOR << 8 | MAJOR
}

unsafe extern "win64" fn VerSetConditionMask(mask: u64, type_mask: u32, condition: u8) -> u64 {
    let mut mask = mask;
    for bit in 0..8 {
        if type_mask & (1 << bit) != 0 {
            mask |= u64::from(condition & 7) << (bit * 3);
        }
    }
    mask
}

/// `VerifyVersionInfo`: every check of a version up to Windows 10 holds.
unsafe extern "win64" fn VerifyVersionInfoW(info: *const u8, type_mask: u32, _conditions: u64) -> i32 {
    // SAFETY: the caller's OSVERSIONINFOEXW.
    let (major, minor) =
        unsafe { (info.add(4).cast::<u32>().read_unaligned(), info.add(8).cast::<u32>().read_unaligned()) };
    let asks_major = type_mask & 0x2 != 0;
    let asks_minor = type_mask & 0x1 != 0;
    let newer = (asks_major && major > MAJOR) || (asks_major && asks_minor && major == MAJOR && minor > MINOR);
    // ERROR_OLD_WIN_VERSION.
    if newer { fail(1150, 0) } else { 1 }
}

unsafe extern "win64" fn GetComputerNameW(buf: *mut u16, size: *mut u32) -> i32 {
    // SAFETY: the caller's in/out size.
    let len = unsafe { *size };
    let n = out_w("MAC-LOADER", buf, len);
    unsafe { *size = n };
    if n >= len { fail(error::MORE_DATA, 0) } else { 1 }
}

unsafe extern "win64" fn GetComputerNameA(buf: *mut c_char, size: *mut u32) -> i32 {
    // SAFETY: as above.
    let len = unsafe { *size };
    let n = out_a("MAC-LOADER", buf, len);
    unsafe { *size = n };
    if n >= len { fail(error::MORE_DATA, 0) } else { 1 }
}

unsafe extern "win64" fn GetSystemDirectoryW(buf: *mut u16, len: u32) -> u32 {
    out_w("C:\\Windows\\System32", buf, len)
}

unsafe extern "win64" fn GetSystemDirectoryA(buf: *mut c_char, len: u32) -> u32 {
    out_a("C:\\Windows\\System32", buf, len)
}

unsafe extern "win64" fn GetWindowsDirectoryW(buf: *mut u16, len: u32) -> u32 {
    out_w("C:\\Windows", buf, len)
}

unsafe extern "win64" fn GetWindowsDirectoryA(buf: *mut c_char, len: u32) -> u32 {
    out_a("C:\\Windows", buf, len)
}

// --- the process ------------------------------------------------------------------

unsafe extern "win64" fn GetCurrentProcess() -> usize {
    CURRENT_PROCESS
}

unsafe extern "win64" fn GetCurrentProcessId() -> u32 {
    std::process::id()
}

unsafe extern "win64" fn GetProcessId(_process: usize) -> u32 {
    std::process::id()
}

/// `ExitProcess`: the images' `DLL_PROCESS_DETACH` (TLS callbacks, then the DLLs'
/// `DllMain`, last loaded first), then the C runtime's
/// streams flushed, then the end (other threads are not stopped first).
unsafe extern "win64" fn ExitProcess(code: u32) -> ! {
    if teb::current() != 0 {
        // SAFETY: the calling thread has its TEB; the images are mapped.
        unsafe { teb::run_tls_callbacks(teb::DLL_PROCESS_DETACH) };
        super::detach_dlls();
    }
    crate::crt::exit_process(code as i32)
}

unsafe extern "win64" fn TerminateProcess(process: usize, code: u32) -> i32 {
    if process != CURRENT_PROCESS {
        return fail(error::ACCESS_DENIED, 0);
    }
    crate::crt::exit_process(code as i32)
}

unsafe extern "win64" fn GetExitCodeProcess(_process: usize, code: *mut u32) -> i32 {
    // SAFETY: the caller's out parameter.
    unsafe { *code = super::thread::STILL_ACTIVE };
    1
}

unsafe extern "win64" fn FatalAppExitW(_action: u32, message: *const u16) -> ! {
    // SAFETY: the title's string.
    eprintln!("mac-loader-native: FatalAppExit: {}", unsafe { text_w(message) }.unwrap_or_default());
    std::process::abort()
}

unsafe extern "win64" fn FatalAppExitA(_action: u32, message: *const c_char) -> ! {
    // SAFETY: as above.
    eprintln!("mac-loader-native: FatalAppExit: {}", unsafe { text_a(message) }.unwrap_or_default());
    std::process::abort()
}

unsafe extern "win64" fn RaiseFailFastException(
    record: *const exception::ExceptionRecord,
    _context: usize,
    _flags: u32,
) -> ! {
    // SAFETY: the title's record, if any.
    let code = if record.is_null() { 0 } else { unsafe { (*record).code } };
    eprintln!("mac-loader-native: fail-fast exception {code:#x}");
    std::process::abort()
}

/// `STARTUPINFOW`/`A` (104 bytes): its size, and nothing asked for.
unsafe extern "win64" fn GetStartupInfoW(info: *mut u8) {
    // SAFETY: the caller's structure.
    unsafe {
        std::ptr::write_bytes(info, 0, 104);
        info.cast::<u32>().write_unaligned(104);
    }
}

unsafe extern "win64" fn GetCommandLineW() -> *const u16 {
    crate::crt::command_line().1
}

unsafe extern "win64" fn GetCommandLineA() -> *const c_char {
    crate::crt::command_line().0
}

unsafe extern "win64" fn IsWow64Process(_process: usize, wow64: *mut i32) -> i32 {
    // SAFETY: the caller's out parameter.
    unsafe { *wow64 = 0 };
    1
}

unsafe extern "win64" fn IsWow64Process2(_process: usize, process_machine: *mut u16, native_machine: *mut u16) -> i32 {
    // SAFETY: the caller's out parameters: not WOW64, on x86-64.
    unsafe {
        *process_machine = 0;
        if !native_machine.is_null() {
            *native_machine = 0x8664;
        }
    }
    1
}

unsafe extern "win64" fn GetProcessAffinityMask(_process: usize, process: *mut usize, system: *mut usize) -> i32 {
    // SAFETY: the caller's out parameters.
    unsafe {
        *process = process_affinity();
        *system = process_affinity();
    }
    1
}

unsafe extern "win64" fn SetProcessAffinityMask(_process: usize, mask: usize) -> i32 {
    if mask & process_affinity() == 0 { fail(error::INVALID_PARAMETER, 0) } else { 1 }
}

unsafe extern "win64" fn GetPriorityClass(_process: usize) -> u32 {
    0x20 // NORMAL_PRIORITY_CLASS
}

unsafe extern "win64" fn SetPriorityClass(_process: usize, _class: u32) -> i32 {
    1
}

unsafe extern "win64" fn SetProcessPriorityBoost(_process: usize, _disable: i32) -> i32 {
    1
}

unsafe extern "win64" fn SetProcessWorkingSetSize(_process: usize, _minimum: usize, _maximum: usize) -> i32 {
    1
}

unsafe extern "win64" fn SetProcessWorkingSetSizeEx(
    _process: usize,
    _minimum: usize,
    _maximum: usize,
    _flags: u32,
) -> i32 {
    1
}

fn timeval_filetime(t: libc::timeval) -> u64 {
    t.tv_sec as u64 * 10_000_000 + t.tv_usec as u64 * 10
}

/// When the process started, as a `FILETIME`: when this layer first saw it.
fn start_time() -> u64 {
    static START: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *START.get_or_init(now)
}

unsafe extern "win64" fn GetProcessTimes(
    _process: usize,
    created: *mut u64,
    exited: *mut u64,
    kernel: *mut u64,
    user: *mut u64,
) -> i32 {
    // SAFETY: a structure to fill, and the caller's FILETIMEs.
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        created.write_unaligned(start_time());
        exited.write_unaligned(0);
        kernel.write_unaligned(timeval_filetime(usage.ru_stime));
        user.write_unaligned(timeval_filetime(usage.ru_utime));
    }
    1
}

unsafe extern "win64" fn GetThreadTimes(
    thread: usize,
    created: *mut u64,
    exited: *mut u64,
    kernel: *mut u64,
    user: *mut u64,
) -> i32 {
    // The calling thread's CPU time; another's is not known here.
    let cpu = if thread == CURRENT_THREAD {
        // SAFETY: a timespec to fill.
        let mut t: libc::timespec = unsafe { std::mem::zeroed() };
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
        t.tv_sec as u64 * 10_000_000 + t.tv_nsec as u64 / 100
    } else {
        0
    };
    // SAFETY: the caller's FILETIMEs.
    unsafe {
        created.write_unaligned(start_time());
        exited.write_unaligned(0);
        kernel.write_unaligned(0);
        user.write_unaligned(cpu);
    }
    1
}

unsafe extern "win64" fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> i32 {
    // SAFETY: the caller's FILETIMEs, if any.
    unsafe {
        for t in [idle, kernel, user] {
            if !t.is_null() {
                t.write_unaligned(0);
            }
        }
    }
    1
}

/// `PROCESS_MEMORY_COUNTERS` (72 bytes): the working set, as the host
/// counts the process's resident memory.
unsafe extern "win64" fn K32GetProcessMemoryInfo(_process: usize, counters: *mut u8, size: u32) -> i32 {
    if size < 72 {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    // SAFETY: a structure to fill, and the caller's counters.
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        // Linux counts in KiB, macOS in bytes.
        let peak = if cfg!(target_os = "macos") { usage.ru_maxrss as usize } else { usage.ru_maxrss as usize * 1024 };
        std::ptr::write_bytes(counters, 0, size as usize);
        counters.cast::<u32>().write_unaligned(size);
        counters.add(4).cast::<u32>().write_unaligned(usage.ru_majflt as u32 + usage.ru_minflt as u32);
        counters.add(8).cast::<usize>().write_unaligned(peak);
        counters.add(16).cast::<usize>().write_unaligned(peak);
        // PagefileUsage and its peak: the private bytes.
        counters.add(56).cast::<usize>().write_unaligned(peak);
        counters.add(64).cast::<usize>().write_unaligned(peak);
    }
    1
}

unsafe extern "win64" fn QueryFullProcessImageNameW(
    _process: usize,
    _flags: u32,
    buf: *mut u16,
    size: *mut u32,
) -> i32 {
    // SAFETY: the caller's in/out size.
    let len = unsafe { *size };
    let n = out_w(&crate::crt::program(), buf, len);
    if n >= len {
        return fail(error::INSUFFICIENT_BUFFER, 0);
    }
    unsafe { *size = n };
    1
}

static ERROR_MODE: AtomicUsize = AtomicUsize::new(0);

unsafe extern "win64" fn SetErrorMode(mode: u32) -> u32 {
    ERROR_MODE.swap(mode as usize, Ordering::Relaxed) as u32
}

unsafe extern "win64" fn GetErrorMode() -> u32 {
    ERROR_MODE.load(Ordering::Relaxed) as u32
}

unsafe extern "win64" fn SetThreadErrorMode(mode: u32, old: *mut u32) -> i32 {
    let before = ERROR_MODE.swap(mode as usize, Ordering::Relaxed) as u32;
    if !old.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *old = before };
    }
    1
}

// --- the environment ----------------------------------------------------------------

fn get_variable(name: Option<String>) -> Option<String> {
    let Some(value) = name.and_then(|n| crate::crt::env_get(&n)) else {
        return fail(error::ENVVAR_NOT_FOUND, None);
    };
    super::set_error(error::SUCCESS);
    Some(value)
}

unsafe extern "win64" fn GetEnvironmentVariableW(name: *const u16, buf: *mut u16, len: u32) -> u32 {
    // SAFETY: the title's string.
    get_variable(unsafe { text_w(name) }).map_or(0, |v| out_w(&v, buf, len))
}

unsafe extern "win64" fn GetEnvironmentVariableA(name: *const c_char, buf: *mut c_char, len: u32) -> u32 {
    // SAFETY: as above.
    get_variable(unsafe { text_a(name) }).map_or(0, |v| out_a(&v, buf, len))
}

fn set_variable(name: Option<String>, value: Option<String>) -> i32 {
    match name {
        Some(n) if !n.is_empty() && !n.contains('=') => i32::from(crate::crt::env_set(&n, value.as_deref())),
        _ => fail(error::INVALID_PARAMETER, 0),
    }
}

unsafe extern "win64" fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32 {
    // SAFETY: the title's strings.
    unsafe { set_variable(text_w(name), text_w(value)) }
}

unsafe extern "win64" fn SetEnvironmentVariableA(name: *const c_char, value: *const c_char) -> i32 {
    // SAFETY: as above.
    unsafe { set_variable(text_a(name), text_a(value)) }
}

/// The environment block: `NAME=value` strings, each ended by a NUL, and a
/// NUL after the last (freed by `FreeEnvironmentStrings`).
unsafe extern "win64" fn GetEnvironmentStringsW() -> *mut u16 {
    let mut block: Vec<u16> = Vec::new();
    for v in crate::crt::env_all() {
        block.extend(v.encode_utf16());
        block.push(0);
    }
    block.push(0);
    let p = super::memory::allocate(block.len() * 2, false).cast::<u16>();
    if !p.is_null() {
        // SAFETY: a fresh block of the size.
        unsafe { std::ptr::copy_nonoverlapping(block.as_ptr(), p, block.len()) };
    }
    p
}

unsafe extern "win64" fn GetEnvironmentStrings() -> *mut c_char {
    let mut block: Vec<u8> = Vec::new();
    for v in crate::crt::env_all() {
        block.extend(v.as_bytes());
        block.push(0);
    }
    block.push(0);
    let p = super::memory::allocate(block.len(), false).cast::<c_char>();
    if !p.is_null() {
        // SAFETY: as above.
        unsafe { std::ptr::copy_nonoverlapping(block.as_ptr().cast(), p, block.len()) };
    }
    p
}

unsafe extern "win64" fn FreeEnvironmentStringsW(block: *mut std::ffi::c_void) -> i32 {
    super::memory::release(block);
    1
}

/// `%NAME%` replaced by its value (left as it is when there is none).
fn expand(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => match crate::crt::env_get(&after[..end]) {
                Some(value) if end > 0 => {
                    out.push_str(&value);
                    rest = &after[end + 1..];
                }
                _ => {
                    out.push('%');
                    rest = after;
                }
            },
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out + rest
}

unsafe extern "win64" fn ExpandEnvironmentStringsW(source: *const u16, buf: *mut u16, len: u32) -> u32 {
    // SAFETY: the title's string.
    let Some(text) = (unsafe { text_w(source) }) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    let expanded = expand(&text);
    // The count includes the NUL whether it fit or not.
    let needed = expanded.encode_utf16().count() as u32 + 1;
    if needed <= len {
        out_w(&expanded, buf, len);
    }
    needed
}

unsafe extern "win64" fn ExpandEnvironmentStringsA(source: *const c_char, buf: *mut c_char, len: u32) -> u32 {
    // SAFETY: as above.
    let Some(text) = (unsafe { text_a(source) }) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    let expanded = expand(&text);
    let needed = expanded.len() as u32 + 1;
    if needed <= len {
        out_a(&expanded, buf, len);
    }
    needed
}

// --- errors -----------------------------------------------------------------------

unsafe extern "win64" fn GetLastError() -> u32 {
    teb::last_error()
}

unsafe extern "win64" fn SetLastError(code: u32) {
    teb::set_last_error(code);
}

/// `RtlNtStatusToDosError` for the statuses this crate gives.
unsafe extern "win64" fn RtlNtStatusToDosError(status: u32) -> u32 {
    match status {
        0 => error::SUCCESS,
        0xC000_0005 => error::NOACCESS,
        0xC000_0008 => error::INVALID_HANDLE,
        0xC000_000D => error::INVALID_PARAMETER,
        0xC000_0011 => error::HANDLE_EOF,
        0xC000_0017 => error::NOT_ENOUGH_MEMORY,
        0xC000_0018 | 0xC000_002D | 0xC000_009F | 0xC000_00A0 => error::INVALID_ADDRESS,
        0xC000_0022 => error::ACCESS_DENIED,
        0xC000_0034 => error::FILE_NOT_FOUND,
        0xC000_003A => error::PATH_NOT_FOUND,
        0xC000_0102 => error::TIMEOUT,
        0xC000_00BB => error::NOT_SUPPORTED,
        _ => 317, // ERROR_MR_MID_NOT_FOUND
    }
}

// --- exceptions -----------------------------------------------------------------------

type TitleHandler = unsafe extern "win64" fn(*mut ExceptionPointers) -> i32;

unsafe extern "win64" fn AddVectoredExceptionHandler(first: u32, handler: TitleHandler) -> usize {
    exception::add_vectored_handler(first != 0, VectoredHandler::Title(handler))
}

unsafe extern "win64" fn RemoveVectoredExceptionHandler(handle: usize) -> u32 {
    u32::from(exception::remove_vectored_handler(handle))
}

/// Continue handlers run after a handler continued an exception, for
/// logging; they are taken and not called.
static CONTINUE_HANDLERS: AtomicUsize = AtomicUsize::new(0x7000);

unsafe extern "win64" fn AddVectoredContinueHandler(_first: u32, _handler: usize) -> usize {
    CONTINUE_HANDLERS.fetch_add(0x10, Ordering::Relaxed)
}

unsafe extern "win64" fn RemoveVectoredContinueHandler(_handle: usize) -> u32 {
    1
}

/// The title's top-level filter (`SetUnhandledExceptionFilter`).
static TITLE_FILTER: AtomicUsize = AtomicUsize::new(0);

fn title_filter(pointers: &mut ExceptionPointers) -> i32 {
    match TITLE_FILTER.load(Ordering::Acquire) {
        0 => exception::EXCEPTION_CONTINUE_SEARCH,
        // SAFETY: the title's filter.
        f => unsafe { std::mem::transmute::<usize, TitleHandler>(f)(pointers) },
    }
}

unsafe extern "win64" fn SetUnhandledExceptionFilter(filter: usize) -> usize {
    let before = TITLE_FILTER.swap(filter, Ordering::AcqRel);
    exception::set_unhandled_filter(if filter == 0 { None } else { Some(title_filter) });
    before
}

/// `UnhandledExceptionFilter`: asks the title's top-level filter.
unsafe extern "win64" fn UnhandledExceptionFilter(pointers: *mut ExceptionPointers) -> i32 {
    // SAFETY: the caller's pointers.
    title_filter(unsafe { &mut *pointers })
}

unsafe extern "win64" fn RtlRestoreContext(context: *const Context, _record: usize) -> ! {
    // SAFETY: the title's context.
    unsafe { exception::restore_context(context) }
}

unsafe extern "win64" fn RtlLookupFunctionEntry(pc: u64, base: *mut u64, _history: usize) -> usize {
    match crate::image::lookup_function_entry(pc as usize) {
        Some((image, entry)) => {
            // SAFETY: the caller's out parameter.
            unsafe { *base = image as u64 };
            entry as usize
        }
        None => 0,
    }
}

unsafe extern "win64" fn RtlVirtualUnwind(
    handler_type: u32,
    base: u64,
    pc: u64,
    function: *const crate::image::RuntimeFunction,
    context: *mut Context,
    handler_data: *mut u64,
    establisher: *mut u64,
    _pointers: usize,
) -> u64 {
    // SAFETY: the title's function entry and context.
    let unwound = unsafe { exception::virtual_unwind(handler_type, base, pc, &*function, &mut *context) };
    // SAFETY: the caller's out parameters.
    unsafe {
        *handler_data = unwound.handler_data;
        *establisher = unwound.frame;
    }
    unwound.handler.unwrap_or(0)
}

unsafe extern "win64" fn RtlPcToFileHeader(pc: usize, base: *mut usize) -> usize {
    let image = crate::image::image_base_of(pc).unwrap_or(0);
    // SAFETY: the caller's out parameter.
    unsafe { *base = image };
    image
}

/// Function tables of code the title generates are taken and not used:
/// an exception in such code cannot be unwound through it.
unsafe extern "win64" fn RtlAddFunctionTable(_table: usize, _count: u32, _base: u64) -> u8 {
    1
}

unsafe extern "win64" fn RtlDeleteFunctionTable(_table: usize) -> u8 {
    1
}

unsafe extern "win64" fn RtlInstallFunctionTableCallback(
    _id: u64,
    _base: u64,
    _length: u32,
    _callback: usize,
    _context: usize,
    _dll: usize,
) -> u8 {
    1
}

unsafe extern "win64" fn RtlCaptureStackBackTrace(_skip: u32, _count: u32, _frames: *mut usize, hash: *mut u32) -> u16 {
    if !hash.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *hash = 0 };
    }
    0
}

unsafe extern "win64" fn EncodePointer(p: usize) -> usize {
    p ^ cookie()
}

unsafe extern "win64" fn DecodePointer(p: usize) -> usize {
    p ^ cookie()
}

/// A per-process value pointers are encoded with.
fn cookie() -> usize {
    static COOKIE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *COOKIE.get_or_init(|| (std::process::id() as usize).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
}

unsafe extern "win64" fn IsDebuggerPresent() -> i32 {
    0
}

unsafe extern "win64" fn CheckRemoteDebuggerPresent(_process: usize, present: *mut i32) -> i32 {
    // SAFETY: the caller's out parameter.
    unsafe { *present = 0 };
    1
}

/// `OutputDebugString`: to the log, where a debugger would show it.
unsafe extern "win64" fn OutputDebugStringA(text: *const c_char) {
    // SAFETY: the title's string.
    if let Some(text) = unsafe { text_a(text) } {
        tracing::info!(target: "title", "{}", text.trim_end());
    }
}

unsafe extern "win64" fn OutputDebugStringW(text: *const u16) {
    // SAFETY: as above.
    if let Some(text) = unsafe { text_w(text) } {
        tracing::info!(target: "title", "{}", text.trim_end());
    }
}

unsafe extern "win64" fn DebugBreak() {
    // SAFETY: a breakpoint exception, for the title's handlers.
    unsafe { exception::raise_exception(exception::STATUS_BREAKPOINT, 0, 0, std::ptr::null()) };
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: QueryPerformanceCounter, QueryPerformanceFrequency, GetTickCount, GetTickCount64,
        QueryUnbiasedInterruptTime, QueryInterruptTime, GetSystemTimeAsFileTime, GetSystemTimeAdjustment, GetSystemTime,
        GetLocalTime, FileTimeToSystemTime, SystemTimeToFileTime, FileTimeToLocalFileTime, LocalFileTimeToFileTime,
        SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime, GetTimeZoneInformation, CompareFileTime,
        GetSystemInfo, GlobalMemoryStatusEx, GetPhysicallyInstalledSystemMemory, IsProcessorFeaturePresent,
        GetLogicalProcessorInformation, GetLogicalProcessorInformationEx, GetActiveProcessorCount,
        GetActiveProcessorGroupCount, GetNumaHighestNodeNumber, GetVersionExW, GetVersionExA, RtlGetVersion, GetVersion,
        VerSetConditionMask, VerifyVersionInfoW, GetComputerNameW, GetComputerNameA, GetSystemDirectoryW,
        GetSystemDirectoryA, GetWindowsDirectoryW, GetWindowsDirectoryA, GetCurrentProcess, GetCurrentProcessId,
        GetProcessId, ExitProcess, TerminateProcess, GetExitCodeProcess, FatalAppExitW, FatalAppExitA,
        RaiseFailFastException, GetStartupInfoW, GetCommandLineW, GetCommandLineA, IsWow64Process, IsWow64Process2,
        GetProcessAffinityMask, SetProcessAffinityMask, GetPriorityClass, SetPriorityClass, SetProcessPriorityBoost,
        SetProcessWorkingSetSize, SetProcessWorkingSetSizeEx, GetProcessTimes, GetThreadTimes, GetSystemTimes,
        K32GetProcessMemoryInfo, QueryFullProcessImageNameW, SetErrorMode, GetErrorMode, SetThreadErrorMode,
        GetEnvironmentVariableW, GetEnvironmentVariableA, SetEnvironmentVariableW, SetEnvironmentVariableA,
        GetEnvironmentStringsW, GetEnvironmentStrings, FreeEnvironmentStringsW, ExpandEnvironmentStringsW,
        ExpandEnvironmentStringsA, GetLastError, SetLastError, RtlNtStatusToDosError, AddVectoredExceptionHandler,
        RemoveVectoredExceptionHandler, AddVectoredContinueHandler, RemoveVectoredContinueHandler,
        SetUnhandledExceptionFilter, UnhandledExceptionFilter, RtlRestoreContext, RtlLookupFunctionEntry,
        RtlVirtualUnwind, RtlPcToFileHeader, RtlAddFunctionTable, RtlDeleteFunctionTable,
        RtlInstallFunctionTableCallback, RtlCaptureStackBackTrace, EncodePointer, DecodePointer, IsDebuggerPresent,
        CheckRemoteDebuggerPresent, OutputDebugStringA, OutputDebugStringW, DebugBreak);
    // The exception API that captures its caller's registers is bound to
    // the functions themselves, which must be called by the title directly.
    t.insert("RaiseException", exception::raise_exception as *const () as usize);
    t.insert("RtlCaptureContext", exception::capture_context as *const () as usize);
    t.insert("RtlUnwindEx", exception::rtl_unwind_ex as *const () as usize);
    t.insert("RtlUnwind", exception::rtl_unwind as *const () as usize);
    t.insert("__C_specific_handler", exception::c_specific_handler as *const () as usize);
    let same: &[(&'static str, &str)] = &[
        ("GetSystemTimePreciseAsFileTime", "GetSystemTimeAsFileTime"),
        ("QueryInterruptTimePrecise", "QueryInterruptTime"),
        ("QueryUnbiasedInterruptTimePrecise", "QueryInterruptTime"),
        ("GetNativeSystemInfo", "GetSystemInfo"),
        ("GetMaximumProcessorCount", "GetActiveProcessorCount"),
        ("GetMaximumProcessorGroupCount", "GetActiveProcessorGroupCount"),
        ("GetStartupInfoA", "GetStartupInfoW"),
        ("FreeEnvironmentStringsA", "FreeEnvironmentStringsW"),
        ("GetEnvironmentStringsA", "GetEnvironmentStrings"),
        ("RestoreLastError", "SetLastError"),
        ("RtlGetLastWin32Error", "GetLastError"),
        ("RtlSetLastWin32Error", "SetLastError"),
        ("RtlAddVectoredExceptionHandler", "AddVectoredExceptionHandler"),
        ("RtlRemoveVectoredExceptionHandler", "RemoveVectoredExceptionHandler"),
        ("CaptureStackBackTrace", "RtlCaptureStackBackTrace"),
        ("EncodeSystemPointer", "EncodePointer"),
        ("DecodeSystemPointer", "DecodePointer"),
        ("RtlEncodePointer", "EncodePointer"),
        ("RtlDecodePointer", "DecodePointer"),
        ("GetProcessMemoryInfo", "K32GetProcessMemoryInfo"),
        ("RtlQueryPerformanceCounter", "QueryPerformanceCounter"),
        ("RtlQueryPerformanceFrequency", "QueryPerformanceFrequency"),
    ];
    for &(alias, name) in same {
        let at = t[name];
        t.insert(alias, at);
    }
}
