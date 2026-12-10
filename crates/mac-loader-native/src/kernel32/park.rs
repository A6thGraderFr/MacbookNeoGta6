//! Waiting on an address: what Windows' keyed events and `WaitOnAddress` do,
//! and what the locks in the program's memory (critical sections, SRW
//! locks, condition variables) block on.
//!
//! A waiter parks on one of a fixed set of stripes chosen by the address,
//! re-checking its condition under the stripe's lock; a waker changes the
//! memory first, then wakes the stripe, and only takes its lock when
//! someone is parked there. Spurious wakeups are allowed (every caller
//! loops), so a stripe shared by two addresses costs only a re-check.

use std::sync::atomic::{AtomicUsize, Ordering, fence};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

struct Stripe {
    waiters: AtomicUsize,
    lock: Mutex<()>,
    wake: Condvar,
}

const STRIPES: usize = 128;

static TABLE: [Stripe; STRIPES] =
    [const { Stripe { waiters: AtomicUsize::new(0), lock: Mutex::new(()), wake: Condvar::new() } }; STRIPES];

fn stripe(addr: usize) -> &'static Stripe {
    // Fibonacci hashing of the address, word granular.
    let h = (addr >> 3).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - 7);
    &TABLE[h % STRIPES]
}

/// Parks the calling thread while `still()` holds, until woken through
/// `addr` or `timeout` passes. False if it timed out (with `still()` true).
pub(crate) fn wait(addr: usize, still: impl Fn() -> bool, timeout: Option<Duration>) -> bool {
    let s = stripe(addr);
    let deadline =
        timeout.map(|t| Instant::now().checked_add(t).unwrap_or_else(|| Instant::now() + Duration::from_secs(1 << 32)));
    s.waiters.fetch_add(1, Ordering::SeqCst);
    // Pairs with the fence in `wake`: either the waker sees this waiter, or
    // this waiter sees the waker's change in `still()`.
    fence(Ordering::SeqCst);
    let mut guard = s.lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut woken = true;
    while still() {
        match deadline {
            None => guard = s.wake.wait(guard).unwrap_or_else(|e| e.into_inner()),
            Some(d) => {
                let now = Instant::now();
                if now >= d {
                    woken = false;
                    break;
                }
                guard = s.wake.wait_timeout(guard, d - now).unwrap_or_else(|e| e.into_inner()).0;
            }
        }
    }
    drop(guard);
    s.waiters.fetch_sub(1, Ordering::SeqCst);
    woken
}

/// Wakes the threads parked on `addr` (and any sharing its stripe, which
/// re-check). Call after changing the memory they wait on.
pub(crate) fn wake(addr: usize) {
    let s = stripe(addr);
    fence(Ordering::SeqCst);
    if s.waiters.load(Ordering::SeqCst) > 0 {
        let _guard = s.lock.lock().unwrap_or_else(|e| e.into_inner());
        s.wake.notify_all();
    }
}

/// A Windows timeout in milliseconds (`INFINITE` is `u32::MAX`).
pub(crate) fn timeout(ms: u32) -> Option<Duration> {
    (ms != u32::MAX).then(|| Duration::from_millis(u64::from(ms)))
}
