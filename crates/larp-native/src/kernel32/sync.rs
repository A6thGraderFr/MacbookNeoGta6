//! The locks a program keeps in its own memory: critical sections, SRW
//! locks, condition variables, one-time initialisation, `WaitOnAddress`,
//! and interlocked singly linked lists. Each takes the fast path with one
//! atomic operation on the program's structure and parks on its address
//! ([`super::park`]) only when it has to wait.

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicI32, AtomicU64, AtomicUsize, Ordering};

use super::park;
use super::thread::current_thread_id;
use super::{Table, error, fail};
use crate::crt::exports;

// --- critical sections ----------------------------------------------------------

/// `RTL_CRITICAL_SECTION`, as the program allocates it (40 bytes). The lock
/// word is `LockCount` (-1 free, as Windows initialises it).
#[repr(C)]
pub(crate) struct CriticalSection {
    debug_info: AtomicUsize,
    lock_count: AtomicI32,
    recursion_count: AtomicI32,
    owning_thread: AtomicUsize,
    lock_semaphore: AtomicUsize,
    spin_count: AtomicUsize,
}

const _: () = assert!(std::mem::size_of::<CriticalSection>() == 40);

/// `CRITICAL_SECTION_NO_DEBUG_INFO`'s `DebugInfo`.
const NO_DEBUG_INFO: usize = usize::MAX;

unsafe extern "win64" fn InitializeCriticalSection(cs: *mut CriticalSection) {
    // SAFETY: the program's structure.
    unsafe { InitializeCriticalSectionAndSpinCount(cs, 0) };
}

unsafe extern "win64" fn InitializeCriticalSectionAndSpinCount(cs: *mut CriticalSection, spin: u32) -> i32 {
    // SAFETY: the program's 40 bytes.
    unsafe {
        cs.write(CriticalSection {
            debug_info: AtomicUsize::new(NO_DEBUG_INFO),
            lock_count: AtomicI32::new(-1),
            recursion_count: AtomicI32::new(0),
            owning_thread: AtomicUsize::new(0),
            lock_semaphore: AtomicUsize::new(0),
            spin_count: AtomicUsize::new((spin & 0x00ff_ffff) as usize),
        });
    }
    1
}

unsafe extern "win64" fn InitializeCriticalSectionEx(cs: *mut CriticalSection, spin: u32, _flags: u32) -> i32 {
    // SAFETY: as above.
    unsafe { InitializeCriticalSectionAndSpinCount(cs, spin) }
}

unsafe extern "win64" fn SetCriticalSectionSpinCount(cs: *mut CriticalSection, spin: u32) -> u32 {
    // SAFETY: an initialised section.
    unsafe { (*cs).spin_count.swap((spin & 0x00ff_ffff) as usize, Ordering::Relaxed) as u32 }
}

unsafe extern "win64" fn DeleteCriticalSection(cs: *mut CriticalSection) {
    // SAFETY: the program's section, which no one holds now.
    unsafe {
        (*cs).debug_info.store(0, Ordering::Relaxed);
        (*cs).owning_thread.store(0, Ordering::Relaxed);
    }
}

/// Takes the lock word if it is free.
fn try_take(cs: &CriticalSection, me: usize) -> bool {
    if cs.lock_count.compare_exchange(-1, 0, Ordering::Acquire, Ordering::Relaxed).is_ok() {
        cs.owning_thread.store(me, Ordering::Relaxed);
        cs.recursion_count.store(1, Ordering::Relaxed);
        true
    } else {
        false
    }
}

unsafe extern "win64" fn EnterCriticalSection(cs: *mut CriticalSection) {
    // SAFETY: an initialised section.
    let cs = unsafe { &*cs };
    let me = current_thread_id() as usize;
    if cs.owning_thread.load(Ordering::Relaxed) == me {
        cs.recursion_count.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let spins = cs.spin_count.load(Ordering::Relaxed).min(4000);
    loop {
        if try_take(cs, me) {
            return;
        }
        for _ in 0..spins {
            std::hint::spin_loop();
            if cs.lock_count.load(Ordering::Relaxed) == -1 && try_take(cs, me) {
                return;
            }
        }
        park::wait(cs as *const _ as usize, || cs.lock_count.load(Ordering::SeqCst) != -1, None);
    }
}

unsafe extern "win64" fn TryEnterCriticalSection(cs: *mut CriticalSection) -> i32 {
    // SAFETY: an initialised section.
    let cs = unsafe { &*cs };
    let me = current_thread_id() as usize;
    if cs.owning_thread.load(Ordering::Relaxed) == me {
        cs.recursion_count.fetch_add(1, Ordering::Relaxed);
        return 1;
    }
    i32::from(try_take(cs, me))
}

unsafe extern "win64" fn LeaveCriticalSection(cs: *mut CriticalSection) {
    // SAFETY: a section the calling thread holds.
    let cs = unsafe { &*cs };
    if cs.recursion_count.fetch_sub(1, Ordering::Relaxed) > 1 {
        return;
    }
    cs.owning_thread.store(0, Ordering::Relaxed);
    cs.lock_count.store(-1, Ordering::SeqCst);
    park::wake(cs as *const _ as usize);
}

// --- SRW locks --------------------------------------------------------------------

/// The SRW lock word: bit 0 held exclusively, readers counted from bit 1.
const EXCLUSIVE: usize = 1;
const READER: usize = 2;

fn srw(lock: *mut usize) -> &'static AtomicUsize {
    // SAFETY: the program's pointer-sized, aligned SRWLOCK.
    unsafe { AtomicUsize::from_ptr(lock) }
}

unsafe extern "win64" fn InitializeSRWLock(lock: *mut usize) {
    srw(lock).store(0, Ordering::Relaxed);
}

/// How many times a contended SRW lock is re-checked before its thread
/// sleeps. Windows' SRW locks spin too: a lock held for a few hundred
/// cycles is cheaper to wait out on another core than to sleep and be
/// woken for (a few microseconds each way, more where Rosetta translates
/// the system calls). Not on a single processor, where the holder cannot
/// run while we spin.
const SRW_SPINS: u32 = 1024;

/// Spins until `free()` or the spin budget is spent; whether it got free.
fn spin_until(free: impl Fn() -> bool) -> bool {
    static MULTIPROCESSOR: OnceLock<bool> = OnceLock::new();
    if !*MULTIPROCESSOR.get_or_init(|| super::system::processors() > 1) {
        return free();
    }
    for _ in 0..SRW_SPINS {
        if free() {
            return true;
        }
        std::hint::spin_loop();
    }
    false
}

unsafe extern "win64" fn AcquireSRWLockExclusive(lock: *mut usize) {
    let word = srw(lock);
    let mut spun = false;
    loop {
        if word.compare_exchange_weak(0, EXCLUSIVE, Ordering::Acquire, Ordering::Relaxed).is_ok() {
            return;
        }
        if !spun {
            spun = true;
            if spin_until(|| word.load(Ordering::Relaxed) == 0) {
                continue;
            }
        }
        park::wait(lock as usize, || word.load(Ordering::SeqCst) != 0, None);
    }
}

unsafe extern "win64" fn TryAcquireSRWLockExclusive(lock: *mut usize) -> u8 {
    u8::from(srw(lock).compare_exchange(0, EXCLUSIVE, Ordering::Acquire, Ordering::Relaxed).is_ok())
}

unsafe extern "win64" fn ReleaseSRWLockExclusive(lock: *mut usize) {
    srw(lock).store(0, Ordering::SeqCst);
    park::wake(lock as usize);
}

unsafe extern "win64" fn AcquireSRWLockShared(lock: *mut usize) {
    let word = srw(lock);
    let mut spun = false;
    loop {
        let now = word.load(Ordering::Relaxed);
        if now & EXCLUSIVE == 0 {
            if word.compare_exchange_weak(now, now + READER, Ordering::Acquire, Ordering::Relaxed).is_ok() {
                return;
            }
            continue;
        }
        if !spun {
            spun = true;
            if spin_until(|| word.load(Ordering::Relaxed) & EXCLUSIVE == 0) {
                continue;
            }
        }
        park::wait(lock as usize, || word.load(Ordering::SeqCst) & EXCLUSIVE != 0, None);
    }
}

unsafe extern "win64" fn TryAcquireSRWLockShared(lock: *mut usize) -> u8 {
    let word = srw(lock);
    let mut now = word.load(Ordering::Relaxed);
    while now & EXCLUSIVE == 0 {
        match word.compare_exchange_weak(now, now + READER, Ordering::Acquire, Ordering::Relaxed) {
            Ok(_) => return 1,
            Err(seen) => now = seen,
        }
    }
    0
}

unsafe extern "win64" fn ReleaseSRWLockShared(lock: *mut usize) {
    if srw(lock).fetch_sub(READER, Ordering::SeqCst) == READER {
        park::wake(lock as usize);
    }
}

// --- condition variables -------------------------------------------------------------

/// `CONDITION_VARIABLE_LOCKMODE_SHARED`.
const LOCKMODE_SHARED: u32 = 1;

unsafe extern "win64" fn InitializeConditionVariable(cv: *mut usize) {
    srw(cv).store(0, Ordering::Relaxed);
}

/// Waits for a wake of `cv` (its word is a generation count), with the
/// lock released by `release` and taken again by `take`.
fn sleep_on(cv: *mut usize, ms: u32, release: impl FnOnce(), take: impl FnOnce()) -> i32 {
    let word = srw(cv);
    let generation = word.load(Ordering::SeqCst);
    release();
    let woken = park::wait(cv as usize, || word.load(Ordering::SeqCst) == generation, park::timeout(ms));
    take();
    if woken { 1 } else { fail(error::TIMEOUT, 0) }
}

unsafe extern "win64" fn SleepConditionVariableSRW(cv: *mut usize, lock: *mut usize, ms: u32, flags: u32) -> i32 {
    let shared = flags & LOCKMODE_SHARED != 0;
    sleep_on(
        cv,
        ms,
        // SAFETY: the lock the calling thread holds, in the mode it says.
        || unsafe { if shared { ReleaseSRWLockShared(lock) } else { ReleaseSRWLockExclusive(lock) } },
        // SAFETY: as above.
        || unsafe { if shared { AcquireSRWLockShared(lock) } else { AcquireSRWLockExclusive(lock) } },
    )
}

unsafe extern "win64" fn SleepConditionVariableCS(cv: *mut usize, cs: *mut CriticalSection, ms: u32) -> i32 {
    // The section is released fully (recursion included) and taken back
    // as deep as it was.
    // SAFETY: a section the calling thread holds.
    let depth = unsafe { (*cs).recursion_count.load(Ordering::Relaxed) }.max(1);
    sleep_on(
        cv,
        ms,
        // SAFETY: as above.
        || unsafe {
            (*cs).recursion_count.store(1, Ordering::Relaxed);
            LeaveCriticalSection(cs);
        },
        // SAFETY: as above.
        || unsafe {
            EnterCriticalSection(cs);
            (*cs).recursion_count.store(depth, Ordering::Relaxed);
        },
    )
}

unsafe extern "win64" fn WakeConditionVariable(cv: *mut usize) {
    // Waking all is allowed (spurious wakeups are the caller's to expect).
    srw(cv).fetch_add(1, Ordering::SeqCst);
    park::wake(cv as usize);
}

unsafe extern "win64" fn WakeAllConditionVariable(cv: *mut usize) {
    srw(cv).fetch_add(1, Ordering::SeqCst);
    park::wake(cv as usize);
}

// --- one-time initialisation ------------------------------------------------------------

const ONCE_FRESH: usize = 0;
const ONCE_RUNNING: usize = 1;
const ONCE_DONE: usize = 2;
/// `INIT_ONCE_CHECK_ONLY`, `INIT_ONCE_INIT_FAILED`.
const CHECK_ONLY: u32 = 1;
const INIT_FAILED: u32 = 4;

type InitOnceFn = unsafe extern "win64" fn(once: *mut usize, parameter: usize, context: *mut usize) -> i32;

unsafe extern "win64" fn InitOnceInitialize(once: *mut usize) {
    srw(once).store(ONCE_FRESH, Ordering::Relaxed);
}

/// Waits while another thread runs the initialisation; true if it is done.
fn claim(once: *mut usize) -> Option<bool> {
    let word = srw(once);
    loop {
        match word.compare_exchange(ONCE_FRESH, ONCE_RUNNING, Ordering::Acquire, Ordering::Acquire) {
            Ok(_) => return Some(false),
            Err(ONCE_DONE) => return Some(true),
            Err(_) => {
                park::wait(once as usize, || word.load(Ordering::SeqCst) == ONCE_RUNNING, None);
            }
        }
    }
}

fn finish(once: *mut usize, done: bool) {
    srw(once).store(if done { ONCE_DONE } else { ONCE_FRESH }, Ordering::SeqCst);
    park::wake(once as usize);
}

unsafe extern "win64" fn InitOnceExecuteOnce(
    once: *mut usize,
    f: InitOnceFn,
    parameter: usize,
    context: *mut usize,
) -> i32 {
    match claim(once) {
        Some(true) => 1,
        _ => {
            // SAFETY: the program's initialisation function.
            let ok = unsafe { f(once, parameter, context) } != 0;
            finish(once, ok);
            i32::from(ok)
        }
    }
}

unsafe extern "win64" fn InitOnceBeginInitialize(
    once: *mut usize,
    flags: u32,
    pending: *mut i32,
    _context: *mut usize,
) -> i32 {
    if flags & CHECK_ONLY != 0 {
        let done = srw(once).load(Ordering::Acquire) == ONCE_DONE;
        // SAFETY: the program's out parameter.
        unsafe { *pending = i32::from(!done) };
        return if done { 1 } else { fail(error::GEN_FAILURE, 0) };
    }
    let done = claim(once) == Some(true);
    // SAFETY: as above.
    unsafe { *pending = i32::from(!done) };
    1
}

unsafe extern "win64" fn InitOnceComplete(once: *mut usize, flags: u32, _context: usize) -> i32 {
    finish(once, flags & INIT_FAILED == 0);
    1
}

// --- WaitOnAddress -----------------------------------------------------------------------

/// Whether `size` bytes at `a` and `b` are equal.
unsafe fn same(a: *const u8, b: *const u8, size: usize) -> bool {
    // SAFETY: the program's two values of `size` (1, 2, 4 or 8) bytes.
    unsafe {
        match size {
            1 => std::ptr::read_volatile(a) == *b,
            2 => std::ptr::read_volatile(a.cast::<u16>()) == *b.cast::<u16>(),
            4 => std::ptr::read_volatile(a.cast::<u32>()) == *b.cast::<u32>(),
            _ => std::ptr::read_volatile(a.cast::<u64>()) == *b.cast::<u64>(),
        }
    }
}

unsafe extern "win64" fn WaitOnAddress(address: *const u8, compare: *const u8, size: usize, ms: u32) -> i32 {
    if !matches!(size, 1 | 2 | 4 | 8) {
        return fail(error::INVALID_PARAMETER, 0);
    }
    // SAFETY: the program's values; checked once, then while parked.
    let still = || unsafe { same(address, compare, size) };
    if !still() {
        return 1;
    }
    if park::wait(address as usize, still, park::timeout(ms)) { 1 } else { fail(error::TIMEOUT, 0) }
}

unsafe extern "win64" fn WakeByAddressSingle(address: *const u8) {
    park::wake(address as usize);
}

unsafe extern "win64" fn WakeByAddressAll(address: *const u8) {
    park::wake(address as usize);
}

// --- interlocked singly linked lists ------------------------------------------------------

/// `SLIST_HEADER` (16 bytes): the first entry, then the depth in the low 16
/// bits. Changed under a lock per header address, so the list stays whole
/// whatever the entries' alignment.
fn slist_lock(head: usize) -> std::sync::MutexGuard<'static, ()> {
    static LOCKS: [Mutex<()>; 16] = [const { Mutex::new(()) }; 16];
    LOCKS[(head >> 4) % 16].lock().unwrap_or_else(|e| e.into_inner())
}

fn slist_words(head: *mut u64) -> (&'static AtomicU64, &'static AtomicU64) {
    // SAFETY: the program's 16-byte aligned header.
    unsafe { (AtomicU64::from_ptr(head), AtomicU64::from_ptr(head.add(1))) }
}

unsafe extern "win64" fn InitializeSListHead(head: *mut u64) {
    let (first, depth) = slist_words(head);
    first.store(0, Ordering::Relaxed);
    depth.store(0, Ordering::Relaxed);
}

unsafe extern "win64" fn InterlockedPushEntrySList(head: *mut u64, entry: *mut u64) -> u64 {
    let _guard = slist_lock(head as usize);
    let (first, depth) = slist_words(head);
    let old = first.load(Ordering::Acquire);
    // SAFETY: the program's entry (its first word is `Next`).
    unsafe { *entry = old };
    first.store(entry as u64, Ordering::Release);
    depth.store(depth.load(Ordering::Relaxed).wrapping_add(1) & 0xffff, Ordering::Relaxed);
    old
}

unsafe extern "win64" fn InterlockedPopEntrySList(head: *mut u64) -> u64 {
    let _guard = slist_lock(head as usize);
    let (first, depth) = slist_words(head);
    let top = first.load(Ordering::Acquire);
    if top != 0 {
        // SAFETY: an entry pushed on this list.
        first.store(unsafe { *(top as *const u64) }, Ordering::Release);
        depth.store(depth.load(Ordering::Relaxed).wrapping_sub(1) & 0xffff, Ordering::Relaxed);
    }
    top
}

unsafe extern "win64" fn InterlockedFlushSList(head: *mut u64) -> u64 {
    let _guard = slist_lock(head as usize);
    let (first, depth) = slist_words(head);
    depth.store(0, Ordering::Relaxed);
    first.swap(0, Ordering::AcqRel)
}

unsafe extern "win64" fn QueryDepthSList(head: *mut u64) -> u16 {
    (slist_words(head).1.load(Ordering::Relaxed) & 0xffff) as u16
}

unsafe extern "win64" fn InterlockedPushListSListEx(head: *mut u64, list: *mut u64, end: *mut u64, count: u32) -> u64 {
    let _guard = slist_lock(head as usize);
    let (first, depth) = slist_words(head);
    let old = first.load(Ordering::Acquire);
    // SAFETY: the program's chain from `list` to `end`.
    unsafe { *end = old };
    first.store(list as u64, Ordering::Release);
    depth.store(depth.load(Ordering::Relaxed).wrapping_add(u64::from(count)) & 0xffff, Ordering::Relaxed);
    old
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: InitializeCriticalSection, InitializeCriticalSectionAndSpinCount, InitializeCriticalSectionEx,
        SetCriticalSectionSpinCount, DeleteCriticalSection, EnterCriticalSection, TryEnterCriticalSection,
        LeaveCriticalSection, InitializeSRWLock, AcquireSRWLockExclusive, TryAcquireSRWLockExclusive,
        ReleaseSRWLockExclusive, AcquireSRWLockShared, TryAcquireSRWLockShared, ReleaseSRWLockShared,
        InitializeConditionVariable, SleepConditionVariableSRW, SleepConditionVariableCS, WakeConditionVariable,
        WakeAllConditionVariable, InitOnceInitialize, InitOnceExecuteOnce, InitOnceBeginInitialize, InitOnceComplete,
        WaitOnAddress, WakeByAddressSingle, WakeByAddressAll, InitializeSListHead, InterlockedPushEntrySList,
        InterlockedPopEntrySList, InterlockedFlushSList, QueryDepthSList, InterlockedPushListSListEx);
    let aliases: &[(&'static str, &str)] = &[
        // ntdll's names for the same functions.
        ("RtlInitializeCriticalSection", "InitializeCriticalSection"),
        ("RtlInitializeCriticalSectionAndSpinCount", "InitializeCriticalSectionAndSpinCount"),
        ("RtlInitializeCriticalSectionEx", "InitializeCriticalSectionEx"),
        ("RtlDeleteCriticalSection", "DeleteCriticalSection"),
        ("RtlEnterCriticalSection", "EnterCriticalSection"),
        ("RtlTryEnterCriticalSection", "TryEnterCriticalSection"),
        ("RtlLeaveCriticalSection", "LeaveCriticalSection"),
        ("RtlInitializeSRWLock", "InitializeSRWLock"),
        ("RtlAcquireSRWLockExclusive", "AcquireSRWLockExclusive"),
        ("RtlAcquireSRWLockShared", "AcquireSRWLockShared"),
        ("RtlReleaseSRWLockExclusive", "ReleaseSRWLockExclusive"),
        ("RtlReleaseSRWLockShared", "ReleaseSRWLockShared"),
        ("RtlTryAcquireSRWLockExclusive", "TryAcquireSRWLockExclusive"),
        ("RtlTryAcquireSRWLockShared", "TryAcquireSRWLockShared"),
        ("RtlInitializeConditionVariable", "InitializeConditionVariable"),
        ("RtlWakeConditionVariable", "WakeConditionVariable"),
        ("RtlWakeAllConditionVariable", "WakeAllConditionVariable"),
        ("RtlWaitOnAddress", "WaitOnAddress"),
        ("RtlWakeAddressSingle", "WakeByAddressSingle"),
        ("RtlWakeAddressAll", "WakeByAddressAll"),
        ("RtlInitializeSListHead", "InitializeSListHead"),
        ("RtlInterlockedPushEntrySList", "InterlockedPushEntrySList"),
        ("RtlInterlockedPopEntrySList", "InterlockedPopEntrySList"),
        ("RtlInterlockedFlushSList", "InterlockedFlushSList"),
        ("RtlQueryDepthSList", "QueryDepthSList"),
        ("RtlFirstEntrySList", "QueryDepthSList"),
    ];
    for &(alias, name) in aliases {
        let at = t[name];
        t.insert(alias, at);
    }
}
