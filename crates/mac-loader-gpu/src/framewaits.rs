//! Where the title's frame stands in the layer, with the card's time
//! summed (`MAC_LOADER_CARD_TIMES`; nothing otherwise): what the frame line
//! cannot say when no thread and not the card is at its limit.
//!
//! The title's frame is a chain of its own threads:
//! its update thread
//! waits for its render thread, which waits for its submit thread's
//! present and for the card's fence to reach the frame before's value,
//! while the submit thread runs the calls it is posted and waits for the
//! flip event before each present. The layer answers three of those: how
//! long each call of the title's takes ([`call`]), how long the wait for a
//! frame event sleeps ([`slept`]), and how long after the title's signal
//! of a fence the fence has its value ([`signalled`], [`reached`]), which
//! is what the render thread reads from the fence's memory.
//!
//! The title's own waits are semaphores between its threads, and polls
//! with `Sleep`: a spin with `Sleep(0)` on the fence's memory where its
//! render thread ends a frame, and `Sleep(1)` loops where a pool has run
//! out (its transient pages, its command lists, its job slots).
//! The `Sleep` calls are counted by the place in the
//! title that made them ([`title_sleep`]), with the time of the loop
//! around each: how long the render thread stands at the fence, and
//! whether a pool runs out in a frame at all.
//!
//! When in the frame its threads work is told by what they call: the draws
//! they record and the submissions they make, by the millisecond since the
//! present before ([`happened`]). A stretch of the frame with neither is
//! one in which the title records nothing and submits nothing. What its
//! threads do otherwise is theirs, and is in the sampled profile's shares
//! of a processor by thread.

use std::cell::Cell;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// A call of the title's into the layer that its frame's threads make.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Call {
    /// `ExecuteCommandLists` of a queue.
    Execute,
    /// A queue's `Signal` of a fence.
    Signal,
    /// A queue's `Wait` for a fence.
    Wait,
    /// The present.
    Present,
    /// A wait for a frame event that may not block for a whole interval
    /// (the poll of the origin event that takes the frame's token).
    EventPoll,
    /// A wait for a frame event that blocks (the flip event before each
    /// present).
    EventWait,
}

const CALLS: usize = 6;
const NAMES: [&str; CALLS] = [
    "ExecuteCommandLists",
    "a queue's Signal",
    "a queue's Wait",
    "the present",
    "polls of a frame event",
    "blocking waits for a frame event",
];

/// Something the title's threads do in a frame, placed in the frame by
/// when it happens ([`happened`]).
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Then {
    /// A draw or dispatch recorded.
    Draw,
    /// An `ExecuteCommandLists` begun.
    Execute,
}

/// The milliseconds after a present that have a count of their own; what
/// happens later is counted in the last.
const SLICES: usize = 48;

/// Per [`Then`] and per millisecond since the present before: how many
/// since the last report.
static AFTER_PRESENT: [[AtomicU64; SLICES]; 2] = [const { [const { AtomicU64::new(0) }; SLICES] }; 2];

/// When the title's last present began, in [`now`]'s nanoseconds.
static PRESENT_AT: AtomicU64 = AtomicU64::new(0);

/// Nanoseconds since the first look at the clock here.
fn now() -> u64 {
    static FIRST: OnceLock<Instant> = OnceLock::new();
    FIRST.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// `what` happens now.
pub(crate) fn happened(what: Then) {
    if !crate::cardzones::times() {
        return;
    }
    let ms = now().saturating_sub(PRESENT_AT.load(Relaxed)) / 1_000_000;
    AFTER_PRESENT[what as usize][(ms as usize).min(SLICES - 1)].fetch_add(1, Relaxed);
}

/// Per [`Call`] since the last report: calls, their microseconds, the
/// longest one's.
static IN: [[AtomicU64; 3]; CALLS] = [const { [const { AtomicU64::new(0) }; 3] }; CALLS];

/// Since the last report: waits for a frame event that slept, and their
/// microseconds asleep.
static SLEPT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

thread_local! {
    /// Whether this thread is inside a call counted here: a call of the
    /// title's that another one makes (the extended form of one) counts
    /// once.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// A call being timed ([`call`]).
pub(crate) struct Timed(Option<(Call, Instant)>);

/// The title made the call `what` on this thread: timed until what this
/// returns is dropped.
pub(crate) fn call(what: Call) -> Timed {
    if !crate::cardzones::times() || INSIDE.replace(true) {
        return Timed(None);
    }
    match what {
        Call::Present => PRESENT_AT.store(now(), Relaxed),
        Call::Execute => happened(Then::Execute),
        _ => {}
    }
    Timed(Some((what, Instant::now())))
}

impl Drop for Timed {
    fn drop(&mut self) {
        let Some((what, since)) = self.0 else { return };
        INSIDE.set(false);
        let us = since.elapsed().as_micros() as u64;
        let sum = &IN[what as usize];
        sum[0].fetch_add(1, Relaxed);
        sum[1].fetch_add(us, Relaxed);
        sum[2].fetch_max(us, Relaxed);
    }
}

/// A wait for a frame event slept `us` microseconds.
pub(crate) fn slept(us: u64) {
    if us > 0 && crate::cardzones::times() {
        SLEPT[0].fetch_add(1, Relaxed);
        SLEPT[1].fetch_add(us, Relaxed);
    }
}

/// The title's signals of fences that have not reached their value, and
/// per fence (its address) since the last report: signals that reached
/// theirs, the microseconds from the signal's call to the value, the
/// longest.
struct Fences {
    pending: Vec<(usize, u64, Instant)>,
    sums: Vec<(usize, [u64; 3])>,
}

static FENCES: Mutex<Fences> = Mutex::new(Fences { pending: Vec::new(), sums: Vec::new() });

/// Signals kept at most: a fence that never takes a value signalled (one
/// released, or moved only by a list's write into its memory) is dropped
/// from the pending ones here.
const PENDING_MOST: usize = 4096;

/// The title called a queue's `Signal` of `fence` to `value`.
pub(crate) fn signalled(fence: usize, value: u64) {
    if !crate::cardzones::times() {
        return;
    }
    let mut fences = FENCES.lock().unwrap_or_else(|e| e.into_inner());
    if fences.pending.len() >= PENDING_MOST {
        fences.pending.clear();
    }
    fences.pending.push((fence, value, Instant::now()));
}

/// `fence` has taken `value`: the title's signals of it up to there have
/// what they asked for.
pub(crate) fn reached(fence: usize, value: u64) {
    if !crate::cardzones::times() {
        return;
    }
    let mut fences = FENCES.lock().unwrap_or_else(|e| e.into_inner());
    let Fences { pending, sums } = &mut *fences;
    pending.retain(|&(f, v, since)| {
        if f != fence || v > value {
            return true;
        }
        let us = since.elapsed().as_micros() as u64;
        let at = sums.iter().position(|s| s.0 == fence).unwrap_or_else(|| {
            sums.push((fence, [0; 3]));
            sums.len() - 1
        });
        let sum = &mut sums[at].1;
        (sum[0], sum[1], sum[2]) = (sum[0] + 1, sum[1] + us, sum[2].max(us));
        false
    });
}

/// The places in the title that call `Sleep`, at most, and one more that
/// sums the calls of any further place (its `at` stays 0).
const PLACES: usize = 256;

/// A place in the title that calls `Sleep` (its offset in the title's
/// image plus one; 0: none yet), and since the last report: its calls,
/// their nanoseconds asleep, the nanoseconds between one call's return
/// and the next from the same place where that was a loop ([`LOOP_GAP`]),
/// and the most milliseconds it asked for.
struct Place {
    at: AtomicUsize,
    sums: [AtomicU64; 4],
}

static SLEEPS: [Place; PLACES + 1] =
    [const { Place { at: AtomicUsize::new(0), sums: [const { AtomicU64::new(0) }; 4] } }; PLACES + 1];

/// The sums of the place `key`, which takes a free one the first time.
fn place(key: usize) -> &'static [AtomicU64; 4] {
    for place in &SLEEPS[..PLACES] {
        let at = match place.at.load(Relaxed) {
            0 => place.at.compare_exchange(0, key, Relaxed, Relaxed).err().unwrap_or(key),
            at => at,
        };
        if at == key {
            return &place.sums;
        }
    }
    &SLEEPS[PLACES].sums
}

/// Two `Sleep` calls from one place on one thread are passes of one loop
/// when the second comes this soon after the first returned: the title's
/// polls test a word and sleep again.
const LOOP_GAP: Duration = Duration::from_micros(100);

thread_local! {
    /// This thread's last `Sleep` counted: the place, and when it returned.
    static LAST_SLEEP: Cell<Option<(usize, Instant)>> = const { Cell::new(None) };
}

/// The title called `Sleep(ms)` from `at` (the return address's offset in
/// its image; 0: from below it), and `sleep` makes the call.
///
/// A `Sleep(0)` poll that has gone on for [`SPIN_GRACE`] naps
/// [`SPIN_NAP`] a pass instead of yielding ([`spin_ease`]): the render
/// thread's poll of its fence's memory at the end of a frame lasts as long
/// as the card's work, and a yield with nothing else to run returns at
/// once, so the poll holds a core for all that time (on a MacBook Neo one
/// of two fast ones) and warms a Mac that has no fan. The value is seen at
/// most a nap late, at the end of a wait that already took milliseconds.
pub fn title_sleep(at: usize, ms: u32, sleep: impl FnOnce()) {
    let spin = (ms == 0 && spin_ease()).then(|| spin_pass(SPIN.get(), at, Instant::now()));
    let napping = spin.is_some_and(|(nap, _)| nap);
    if napping {
        first_nap(at);
    }
    let call = move || if napping { crate::platform::nap(SPIN_NAP) } else { sleep() };
    if crate::cardzones::times() {
        timed_sleep(at, ms, call);
    } else {
        call();
    }
    if let Some((_, began)) = spin {
        SPIN.set(Some(Spin { place: at, began, returned: Instant::now() }));
    }
}

/// A `Sleep(0)` poll that has gone on this long naps between its passes
/// ([`title_sleep`]).
const SPIN_GRACE: Duration = Duration::from_millis(2);

/// The nap of a pass of such a poll.
const SPIN_NAP: Duration = Duration::from_micros(100);

/// The most time from a pass's return to the next call from the same place
/// for both to be passes of one poll: a poll tests a word and calls again,
/// where a loop that works between its yields takes longer and is left as
/// it is.
const SPIN_GAP: Duration = Duration::from_micros(20);

/// A thread's `Sleep(0)` poll: its place, when its first pass began, when
/// its last pass returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spin {
    place: usize,
    began: Instant,
    returned: Instant,
}

thread_local! {
    /// This thread's last `Sleep(0)` poll ([`title_sleep`]).
    static SPIN: Cell<Option<Spin>> = const { Cell::new(None) };
}

/// For a `Sleep(0)` from `place` at `now`, after the thread's last poll
/// `last`: whether this pass naps (its poll has gone on for
/// [`SPIN_GRACE`]), and when its poll began (`now` for a new one).
fn spin_pass(last: Option<Spin>, place: usize, now: Instant) -> (bool, Instant) {
    match last {
        Some(s) if s.place == place && now.saturating_duration_since(s.returned) <= SPIN_GAP => {
            (now.saturating_duration_since(s.began) >= SPIN_GRACE, s.began)
        }
        _ => (false, now),
    }
}

/// Whether the title's long `Sleep(0)` polls nap ([`title_sleep`]):
/// `MAC_LOADER_SPIN_EASE`, on with the Mac defaults; `0` turns it off, `1` on.
fn spin_ease() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = match std::env::var("MAC_LOADER_SPIN_EASE").as_deref().map(str::trim) {
            Ok("0") => false,
            Ok("1") => true,
            _ => crate::platform::mac_defaults(),
        };
        tracing::info!(
            on,
            "title waits: a Sleep(0) poll of the title's that goes on for {} ms naps {} µs a pass instead of \
             spinning (MAC_LOADER_SPIN_EASE)",
            SPIN_GRACE.as_millis(),
            SPIN_NAP.as_micros()
        );
        on
    })
}

/// Says the first few places whose polls nap, once each.
fn first_nap(at: usize) {
    static SAID: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
    let key = at + 1;
    for said in &SAID {
        match said.load(Relaxed) {
            held if held == key => return,
            0 => {}
            _ => continue,
        }
        match said.compare_exchange(0, key, Relaxed, Relaxed) {
            Ok(_) => {
                tracing::info!(
                    place = format_args!("+{at:#x}"),
                    "title waits: a Sleep(0) poll went on for {} ms; it naps between its passes",
                    SPIN_GRACE.as_millis()
                );
                return;
            }
            Err(held) if held == key => return,
            Err(_) => {}
        }
    }
}

/// [`title_sleep`] with `MAC_LOADER_CARD_TIMES`: `sleep` timed, and counted by its
/// place.
fn timed_sleep(at: usize, ms: u32, sleep: impl FnOnce()) {
    let key = at + 1;
    let sums = place(key);
    let began = Instant::now();
    if let Some((last, returned)) = LAST_SLEEP.get()
        && last == key
    {
        let gap = began.duration_since(returned);
        if gap < LOOP_GAP {
            sums[2].fetch_add(gap.as_nanos() as u64, Relaxed);
        }
    }
    sleep();
    let returned = Instant::now();
    sums[0].fetch_add(1, Relaxed);
    sums[1].fetch_add(returned.duration_since(began).as_nanos() as u64, Relaxed);
    sums[3].fetch_max(u64::from(ms), Relaxed);
    LAST_SLEEP.set(Some((key, returned)));
}

/// The report's line for the title's `Sleep` calls.
fn sleeps(frames: f64) {
    let mut places: Vec<(usize, [u64; 4])> = SLEEPS
        .iter()
        .filter_map(|p| {
            let sums = p.sums.each_ref().map(|c| c.swap(0, Relaxed));
            (sums[0] > 0).then(|| (p.at.load(Relaxed), sums))
        })
        .collect();
    if places.is_empty() {
        return;
    }
    places.sort_by_key(|p| std::cmp::Reverse(p.1[1] + p.1[2]));
    let ms = |ns: u64| ns as f64 / 1e6 / frames;
    let all: u64 = places.iter().map(|p| p.1[1] + p.1[2]).sum();
    let named: Vec<String> = places
        .iter()
        .take(12)
        .map(|&(at, [calls, asleep, between, most])| {
            let place = match at {
                0 => "further places".to_owned(),
                1 => "below the title's image".to_owned(),
                at => format!("+{:#x}", at - 1),
            };
            format!(
                "{place} Sleep({most}) {:.1} calls, {:.3} ms asleep, {:.3} ms between the calls of a loop",
                calls as f64 / frames,
                ms(asleep),
                ms(between)
            )
        })
        .collect();
    tracing::info!(
        "the title's own Sleep calls (MAC_LOADER_CARD_TIMES), per frame over {frames:.0} frames, by the place in the title's image that called (the return address; the heaviest of {} places, {:.2} ms in all of them, threads added up): {}",
        places.len(),
        ms(all),
        named.join("; "),
    );
}

/// Behind the report of the card's time: the sums here since the last
/// report, `frames` being the frames of that time.
pub(crate) fn report(frames: f64) {
    sleeps(frames);
    // A frame's count in each millisecond, as far as the last that has one.
    let by_ms = |what: Then, decimals: usize| {
        let mut counts: Vec<u64> = AFTER_PRESENT[what as usize].iter().map(|c| c.swap(0, Relaxed)).collect();
        counts.truncate(counts.iter().rposition(|&n| n > 0).map_or(0, |last| last + 1));
        counts.iter().map(|&n| format!("{:.decimals$}", n as f64 / frames)).collect::<Vec<_>>().join(" ")
    };
    let (draws, executes) = (by_ms(Then::Draw, 0), by_ms(Then::Execute, 1));
    if !draws.is_empty() {
        tracing::info!(
            "the title's frame by the millisecond after its present (MAC_LOADER_CARD_TIMES), per frame over {frames:.0} frames, \
             from the first millisecond on (the {SLICES}th has all that came later): draws and dispatches recorded: {draws}; \
             ExecuteCommandLists begun: {executes}",
        );
    }
    let calls: Vec<String> = IN
        .iter()
        .zip(NAMES)
        .filter_map(|(sum, name)| {
            let [n, us, longest] = sum.each_ref().map(|c| c.swap(0, Relaxed));
            (n > 0).then(|| {
                format!("{name} {:.2} ({:.1}, {:.2})", us as f64 / 1e3 / frames, n as f64 / frames, longest as f64 / 1e3)
            })
        })
        .collect();
    let [slept, slept_us] = SLEPT.each_ref().map(|c| c.swap(0, Relaxed));
    let mut sums = std::mem::take(&mut FENCES.lock().unwrap_or_else(|e| e.into_inner()).sums);
    sums.sort_by_key(|s| std::cmp::Reverse(s.1[0]));
    let fences: Vec<String> = sums
        .iter()
        .map(|&(fence, [n, us, longest])| {
            format!(
                "{fence:#x} {:.1} a frame, {:.2} ms on average, {:.2} at most",
                n as f64 / frames,
                us as f64 / 1e3 / n.max(1) as f64,
                longest as f64 / 1e3
            )
        })
        .collect();
    if calls.is_empty() && fences.is_empty() {
        return;
    }
    tracing::info!(
        "the title's frame in the layer (MAC_LOADER_CARD_TIMES), per frame over {frames:.0} frames: its calls as ms inside (calls a \
         frame, the longest in ms): {}; of the waits for a frame event {:.1} a frame slept, {:.2} ms; from the title's signal \
         of a fence to the fence's value: {}",
        calls.join("; "),
        slept as f64 / frames,
        slept_us as f64 / 1e3 / frames,
        if fences.is_empty() { "none signalled".to_owned() } else { fences.join("; ") },
    );
}

#[cfg(test)]
mod spin_tests {
    use super::*;

    fn at(start: Instant, us: u64) -> Instant {
        start + Duration::from_micros(us)
    }

    #[test]
    fn a_first_pass_begins_a_poll_and_does_not_nap() {
        let now = Instant::now();
        assert_eq!(spin_pass(None, 7, now), (false, now));
    }

    #[test]
    fn a_poll_naps_once_it_has_gone_on_for_the_grace() {
        let start = Instant::now();
        let grace = SPIN_GRACE.as_micros() as u64;
        // Passes 5 µs apart from one place: one poll, napping from the grace on.
        let mut last = None;
        let mut first_nap = None;
        let mut t = 0;
        while t <= grace + 50 {
            let (nap, began) = spin_pass(last, 7, at(start, t));
            assert_eq!(began, start);
            if nap && first_nap.is_none() {
                first_nap = Some(t);
            }
            last = Some(Spin { place: 7, began, returned: at(start, t + 1) });
            t += 5;
        }
        let first = first_nap.expect("the poll naps");
        assert!(first >= grace && first < grace + 5, "first nap at {first} µs");
    }

    #[test]
    fn a_pause_longer_than_the_gap_or_another_place_begins_a_new_poll() {
        let start = Instant::now();
        let long = Spin { place: 7, began: start, returned: at(start, 5_000) };
        // Long past the grace, but the next call comes after the gap: a new poll.
        let later = at(start, 5_000 + SPIN_GAP.as_micros() as u64 + 1);
        assert_eq!(spin_pass(Some(long), 7, later), (false, later));
        // Right after, from another place: a new poll.
        let soon = at(start, 5_001);
        assert_eq!(spin_pass(Some(long), 8, soon), (false, soon));
        // Right after, from the same place: the long poll naps.
        assert_eq!(spin_pass(Some(long), 7, soon), (true, start));
    }
}
