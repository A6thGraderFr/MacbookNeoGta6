//! `KUSER_SHARED_DATA`: the page Windows maps read-only at `0x7ffe0000` in
//! every process, from which code reads the time, the tick count and the
//! OS version without a system call (`GetTickCount` and
//! `QueryInterruptTime` compile to reads of it; so do some CRT and engine
//! timers).
//!
//! [`map`] makes it a one-page section with two views, as Windows does:
//! read-only at `0x7ffe0000` for the title, writable elsewhere for a
//! thread that refreshes the clocks every millisecond (finer than Windows'
//! 15.6 ms tick, so nothing reading it waits longer than on Windows).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::section::Section;
use crate::vm::{PAGE_READONLY, PAGE_READWRITE, VmError};

/// Where Windows puts it.
pub const ADDRESS: usize = 0x7ffe_0000;
const SIZE: usize = 0x1000;

/// Field offsets.
pub mod offsets {
    pub const TICK_COUNT_MULTIPLIER: usize = 0x004;
    pub const INTERRUPT_TIME: usize = 0x008;
    pub const SYSTEM_TIME: usize = 0x014;
    pub const TIME_ZONE_BIAS: usize = 0x020;
    pub const IMAGE_NUMBER_LOW: usize = 0x02c;
    pub const IMAGE_NUMBER_HIGH: usize = 0x02e;
    pub const NT_SYSTEM_ROOT: usize = 0x030;
    pub const NT_BUILD_NUMBER: usize = 0x260;
    pub const NT_PRODUCT_TYPE: usize = 0x264;
    pub const PRODUCT_TYPE_IS_VALID: usize = 0x268;
    pub const NT_MAJOR_VERSION: usize = 0x26c;
    pub const NT_MINOR_VERSION: usize = 0x270;
    pub const PROCESSOR_FEATURES: usize = 0x274;
    pub const NUMBER_OF_PHYSICAL_PAGES: usize = 0x2e8;
    pub const QPC_FREQUENCY: usize = 0x300;
    pub const TICK_COUNT: usize = 0x320;
    pub const COOKIE: usize = 0x330;
    pub const ACTIVE_PROCESSOR_COUNT: usize = 0x3c0;
}

/// 100 ns units from 1601 to 1970.
const EPOCH_1601: u64 = 116_444_736_000_000_000;

static STARTED: OnceLock<Result<usize, VmError>> = OnceLock::new();
/// The writable view.
static WRITABLE: AtomicUsize = AtomicUsize::new(0);

fn put<T>(at: usize, value: T) {
    // SAFETY: inside the writable view of the page.
    unsafe { ((WRITABLE.load(Ordering::Relaxed) + at) as *mut T).write_volatile(value) }
}

/// A `KSYSTEM_TIME` written the way readers expect: high part twice
/// around the low one, so a reader seeing them differ reads again.
fn put_time(at: usize, value: u64) {
    put::<i32>(at + 8, (value >> 32) as i32);
    put::<u32>(at, value as u32);
    put::<i32>(at + 4, (value >> 32) as i32);
}

/// What the page tells the title about the machine.
#[derive(Debug, Clone, Copy)]
pub struct Machine {
    pub processors: u32,
    pub physical_pages: u32,
}

/// Maps the page (once) and starts its clock. Fails where `0x7ffe0000` is
/// taken (on macOS, a binary linked without `-pagezero_size 0x1000` owns
/// the low 4 GiB).
pub fn map(machine: Machine) -> Result<usize, VmError> {
    *STARTED.get_or_init(|| start(machine))
}

fn start(machine: Machine) -> Result<usize, VmError> {
    let section = Section::new(SIZE as u64, PAGE_READWRITE)?;
    let writable = section.map(None, 0, SIZE, PAGE_READWRITE, false)?;
    WRITABLE.store(writable, Ordering::Relaxed);
    if let Err(e) = section.map(Some(ADDRESS), 0, SIZE, PAGE_READONLY, false) {
        let _ = crate::section::unmap(writable, false);
        return Err(e);
    }
    use offsets::*;
    put::<u32>(TICK_COUNT_MULTIPLIER, 0x0fa0_0000);
    put::<u16>(IMAGE_NUMBER_LOW, 0x8664);
    put::<u16>(IMAGE_NUMBER_HIGH, 0x8664);
    for (i, unit) in "C:\\Windows".encode_utf16().chain([0]).enumerate() {
        put::<u16>(NT_SYSTEM_ROOT + i * 2, unit);
    }
    put::<u32>(NT_BUILD_NUMBER, 19041);
    put::<u32>(NT_PRODUCT_TYPE, 1); // VER_NT_WORKSTATION
    put::<u8>(PRODUCT_TYPE_IS_VALID, 1);
    put::<u32>(NT_MAJOR_VERSION, 10);
    put::<u32>(NT_MINOR_VERSION, 0);
    // PF_* the console's CPU has (what IsProcessorFeaturePresent answers):
    // cmpxchg16b, SSE through SSE4.2, AVX, AVX2, RDRAND, RDTSCP, NX, ...
    for feature in [2u8, 3, 6, 7, 8, 10, 12, 13, 17, 20, 23, 28, 32, 36, 37, 38, 39, 40] {
        put::<u8>(PROCESSOR_FEATURES + usize::from(feature), 1);
    }
    put::<u32>(NUMBER_OF_PHYSICAL_PAGES, machine.physical_pages);
    put::<u64>(QPC_FREQUENCY, 10_000_000);
    put::<u32>(COOKIE, std::process::id().wrapping_mul(0x9e37_79b9));
    put::<u32>(ACTIVE_PROCESSOR_COUNT, machine.processors);
    let started = Instant::now();
    refresh(started);
    std::thread::Builder::new()
        .name("user-shared-data".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(1));
                refresh(started);
            }
        })
        .map_err(|_| VmError::NoMemory)?;
    // Both views outlive the section's descriptor.
    drop(section);
    Ok(ADDRESS)
}

fn refresh(started: Instant) {
    let since = started.elapsed();
    let interrupt = since.as_nanos() as u64 / 100;
    put_time(offsets::INTERRUPT_TIME, interrupt);
    // The tick count is milliseconds, as `TickCountMultiplier` scales it.
    put_time(offsets::TICK_COUNT, since.as_millis() as u64);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    put_time(offsets::SYSTEM_TIME, EPOCH_1601 + now.as_nanos() as u64 / 100);
    put_time(offsets::TIME_ZONE_BIAS, 0);
}

/// A `KSYSTEM_TIME` of the page, read as Windows' readers do.
pub fn read_time(at: usize) -> u64 {
    loop {
        // SAFETY: the mapped page.
        let (high1, low, high2) = unsafe {
            (
                ((ADDRESS + at + 4) as *const i32).read_volatile(),
                ((ADDRESS + at) as *const u32).read_volatile(),
                ((ADDRESS + at + 8) as *const i32).read_volatile(),
            )
        };
        if high1 == high2 {
            return (u64::from(high1 as u32) << 32) | u64::from(low);
        }
    }
}
