//! Timers: one service thread that sleeps until the next deadline, and
//! what is built on it: waitable timers (`CreateWaitableTimer`,
//! `SetWaitableTimer`, with completion routines run as APCs) and timer
//! queues (`CreateTimerQueueTimer`, callbacks run on the thread pool).
//!
//! The service thread runs no title code: a deadline signals a timer, queues
//! an APC or hands a callback to the pool, so a slow callback never delays
//! another timer.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime};

use super::object::{changed, key, queue_apc};
use super::pool;
use super::system::filetime_of;
use super::thread::{ThreadState, current_state};
use super::{INVALID_HANDLE_VALUE, Object, Table, error, fail, object};
use crate::crt::{exports, narrow, wide};

// --- the service ----------------------------------------------------------------

/// A deadline's work: quick, it runs on the service thread.
pub(crate) type Task = Box<dyn FnOnce() + Send>;

struct Service {
    /// (deadline, id) to work, soonest first.
    due: BTreeMap<(Instant, u64), Task>,
    started: bool,
}

static SERVICE: Mutex<Service> = Mutex::new(Service { due: BTreeMap::new(), started: false });
static SERVICE_CHANGED: Condvar = Condvar::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn service() -> MutexGuard<'static, Service> {
    SERVICE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs `task` on the service thread at `due`; returns an id for [`cancel`].
pub(crate) fn schedule(due: Instant, task: Task) -> u64 {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let mut s = service();
    if !s.started {
        s.started = true;
        std::thread::Builder::new()
            .name("mac-loader timers".into())
            .spawn(run_service)
            .expect("cannot start the timer service thread");
    }
    s.due.insert((due, id), task);
    SERVICE_CHANGED.notify_one();
    id
}

/// Forgets a scheduled task; false if it ran or was cancelled already.
pub(crate) fn cancel(id: u64) -> bool {
    let mut s = service();
    let found = s.due.keys().find(|(_, i)| *i == id).copied();
    found.is_some_and(|k| s.due.remove(&k).is_some())
}

fn run_service() {
    super::thread::service_thread_priority();
    let mut s = service();
    loop {
        let Some(&(due, id)) = s.due.keys().next() else {
            s = SERVICE_CHANGED.wait(s).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        let now = Instant::now();
        if due > now {
            s = SERVICE_CHANGED.wait_timeout(s, due - now).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        let task = s.due.remove(&(due, id)).expect("the first key is there");
        drop(s);
        task();
        s = service();
    }
}

/// When a Windows due time falls: negative is relative, in 100 ns units;
/// otherwise an absolute `FILETIME` (UTC), now if it has passed.
pub(crate) fn due_instant(due: i64) -> Instant {
    let now = Instant::now();
    if due < 0 {
        return now + Duration::from_nanos(due.unsigned_abs().saturating_mul(100));
    }
    let wall = filetime_of(SystemTime::now()) as i64;
    now + Duration::from_nanos((due - wall).max(0) as u64 * 100)
}

// --- waitable timers -------------------------------------------------------------

/// A waitable timer: signaled at its due time (and each period after), a
/// manual-reset one until set again, an auto-reset one until a wait takes it.
pub(crate) struct Timer {
    manual: bool,
    signaled: AtomicBool,
    armed: Mutex<Armed>,
}

#[derive(Default)]
struct Armed {
    /// The scheduled firing, if any.
    task: Option<u64>,
    /// Bumped by each set and cancel: a firing of an older one does nothing.
    generation: u64,
}

impl Timer {
    pub(crate) fn signaled(&self) -> bool {
        self.signaled.load(Ordering::Relaxed)
    }

    /// A wait was satisfied by the timer (under the wait lock).
    pub(crate) fn acquired(&self) {
        if !self.manual {
            self.signaled.store(false, Ordering::Relaxed);
        }
    }

    fn armed(&self) -> MutexGuard<'_, Armed> {
        self.armed.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// `PTIMERAPCROUTINE`: (argument, low and high halves of the firing time).
type TimerRoutine = unsafe extern "win64" fn(usize, u32, u32);

/// One firing of the timer behind `weak`, set as `generation`.
struct Firing {
    weak: Weak<Object>,
    generation: u64,
    due: Instant,
    period: Option<Duration>,
    /// The completion routine and its argument, run on the thread that set it.
    routine: Option<(usize, usize, Arc<ThreadState>)>,
}

impl Firing {
    fn arm(self) -> u64 {
        let due = self.due;
        schedule(due, Box::new(move || self.fire()))
    }

    fn fire(mut self) {
        let Some(o) = self.weak.upgrade() else { return };
        let Object::Timer(t) = &*o else { return };
        let mut armed = t.armed();
        if armed.generation != self.generation {
            return;
        }
        changed(key(t), || t.signaled.store(true, Ordering::Relaxed));
        if let Some((routine, argument, thread)) = &self.routine {
            let (routine, argument) = (*routine, *argument);
            let now = filetime_of(SystemTime::now());
            queue_apc(
                thread,
                Box::new(move || {
                    // SAFETY: the title's PTIMERAPCROUTINE.
                    let f: TimerRoutine = unsafe { std::mem::transmute(routine) };
                    unsafe { f(argument, now as u32, (now >> 32) as u32) };
                }),
            );
        }
        armed.task = match self.period {
            Some(period) => {
                self.due += period;
                // Behind (a long sleep): the next firing from now.
                if self.due < Instant::now() {
                    self.due = Instant::now() + period;
                }
                Some(self.arm())
            }
            None => None,
        };
    }
}

const CREATE_WAITABLE_TIMER_MANUAL_RESET: u32 = 1;

fn is_timer(o: &Object) -> bool {
    matches!(o, Object::Timer(_))
}

fn timer(manual: bool) -> Object {
    Object::Timer(Timer { manual, signaled: AtomicBool::new(false), armed: Mutex::new(Armed::default()) })
}

unsafe extern "win64" fn CreateWaitableTimerW(_attributes: usize, manual: i32, name: *const u16) -> usize {
    // SAFETY: the title's name, if any.
    let name = (!name.is_null()).then(|| unsafe { wide(name) });
    super::object::create(name, || timer(manual != 0), is_timer)
}

unsafe extern "win64" fn CreateWaitableTimerA(_attributes: usize, manual: i32, name: *const std::ffi::c_char) -> usize {
    // SAFETY: as above.
    let name = (!name.is_null()).then(|| unsafe { narrow(name) });
    super::object::create(name, || timer(manual != 0), is_timer)
}

/// `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION` changes nothing: every timer
/// here is as precise as the host's clock.
unsafe extern "win64" fn CreateWaitableTimerExW(_attributes: usize, name: *const u16, flags: u32, _access: u32) -> usize {
    // SAFETY: as above.
    let name = (!name.is_null()).then(|| unsafe { wide(name) });
    let manual = flags & CREATE_WAITABLE_TIMER_MANUAL_RESET != 0;
    super::object::create(name, || timer(manual), is_timer)
}

unsafe extern "win64" fn OpenWaitableTimerW(_access: u32, _inherit: i32, name: *const u16) -> usize {
    // SAFETY: as above.
    let name = (!name.is_null()).then(|| unsafe { wide(name) });
    super::object::open(name, is_timer)
}

unsafe extern "win64" fn SetWaitableTimer(
    handle: usize,
    due: *const i64,
    period: i32,
    routine: usize,
    argument: usize,
    _resume: i32,
) -> i32 {
    let Some(o) = object(handle) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    let Object::Timer(t) = &*o else {
        return fail(error::INVALID_HANDLE, 0);
    };
    if due.is_null() || period < 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    // SAFETY: the caller's LARGE_INTEGER.
    let due = due_instant(unsafe { due.read_unaligned() });
    let mut armed = t.armed();
    if let Some(task) = armed.task.take() {
        cancel(task);
    }
    armed.generation += 1;
    // Setting a timer makes it non-signaled until it fires.
    changed(key(t), || t.signaled.store(false, Ordering::Relaxed));
    let firing = Firing {
        weak: Arc::downgrade(&o),
        generation: armed.generation,
        due,
        period: (period > 0).then(|| Duration::from_millis(period as u64)),
        routine: (routine != 0).then(|| (routine, argument, current_state())),
    };
    armed.task = Some(firing.arm());
    1
}

unsafe extern "win64" fn SetWaitableTimerEx(
    handle: usize,
    due: *const i64,
    period: i32,
    routine: usize,
    argument: usize,
    _wake_context: usize,
    _tolerable_delay: u32,
) -> i32 {
    // SAFETY: as SetWaitableTimer.
    unsafe { SetWaitableTimer(handle, due, period, routine, argument, 0) }
}

/// Stops the timer; its signaled state stays as it is.
unsafe extern "win64" fn CancelWaitableTimer(handle: usize) -> i32 {
    match object(handle).as_deref() {
        Some(Object::Timer(t)) => {
            let mut armed = t.armed();
            if let Some(task) = armed.task.take() {
                cancel(task);
            }
            armed.generation += 1;
            1
        }
        _ => fail(error::INVALID_HANDLE, 0),
    }
}

// --- timer queues -----------------------------------------------------------------

/// `WAITORTIMERCALLBACK`: (parameter, TRUE for a timer).
type WaitOrTimerCallback = unsafe extern "win64" fn(usize, u8);

/// A timer-queue timer. The handle the title gets is a pointer to it.
pub(crate) struct QueueTimer {
    callback: usize,
    parameter: usize,
    state: Mutex<QueueTimerState>,
    /// Running callbacks reaching zero.
    idle: Condvar,
}

#[derive(Default)]
struct QueueTimerState {
    task: Option<u64>,
    generation: u64,
    period: Option<Duration>,
    running: u32,
    deleted: bool,
    /// Signaled when the last running callback returns after a delete.
    completion: Option<Arc<Object>>,
}

impl QueueTimer {
    fn state(&self) -> MutexGuard<'_, QueueTimerState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Schedules the next firing at `due` (under the timer's lock).
    fn arm(self: &Arc<Self>, state: &mut QueueTimerState, due: Instant) {
        let (me, generation) = (Arc::downgrade(self), state.generation);
        state.task = Some(schedule(
            due,
            Box::new(move || {
                if let Some(t) = me.upgrade() {
                    t.fire(generation, due);
                }
            }),
        ));
    }

    fn fire(self: &Arc<Self>, generation: u64, due: Instant) {
        let mut state = self.state();
        if state.generation != generation || state.deleted {
            return;
        }
        state.running += 1;
        state.task = None;
        if let Some(period) = state.period {
            let next = (due + period).max(Instant::now());
            self.arm(&mut state, next);
        }
        drop(state);
        let me = self.clone();
        pool::submit(Box::new(move || {
            // SAFETY: the title's WAITORTIMERCALLBACK.
            let f: WaitOrTimerCallback = unsafe { std::mem::transmute(me.callback) };
            unsafe { f(me.parameter, 1) };
            let mut state = me.state();
            state.running -= 1;
            if state.running == 0 {
                me.idle.notify_all();
                if let Some(event) = state.completion.take() {
                    signal(&event);
                }
            }
        }));
    }
}

/// Signals an event the title passed for "done".
fn signal(event: &Object) {
    if let Object::Event(e) = event {
        super::object::set_event(e, true);
    }
}

/// A timer queue: the timers made in it, deleted with it.
pub(crate) struct TimerQueue {
    timers: Mutex<Vec<Arc<QueueTimer>>>,
}

/// The queue `CreateTimerQueueTimer` uses when given none.
fn default_queue() -> &'static TimerQueue {
    static DEFAULT: TimerQueue = TimerQueue { timers: Mutex::new(Vec::new()) };
    &DEFAULT
}

unsafe extern "win64" fn CreateTimerQueue() -> usize {
    pool::into_handle(Arc::new(TimerQueue { timers: Mutex::new(Vec::new()) }))
}

/// The queue a handle names: the default one for 0.
fn queue(handle: usize) -> Option<QueueRef> {
    if handle == 0 {
        return Some(QueueRef::Default);
    }
    pool::from_handle::<TimerQueue>(handle).map(QueueRef::Made)
}

enum QueueRef {
    Default,
    Made(Arc<TimerQueue>),
}

impl QueueRef {
    fn timers(&self) -> MutexGuard<'_, Vec<Arc<QueueTimer>>> {
        let q = match self {
            QueueRef::Default => default_queue(),
            QueueRef::Made(q) => q,
        };
        q.timers.lock().unwrap_or_else(|e| e.into_inner())
    }
}

unsafe extern "win64" fn CreateTimerQueueTimer(
    out: *mut usize,
    queue_handle: usize,
    callback: usize,
    parameter: usize,
    due_ms: u32,
    period_ms: u32,
    _flags: u32,
) -> i32 {
    let Some(q) = queue(queue_handle) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    if out.is_null() || callback == 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let timer = Arc::new(QueueTimer {
        callback,
        parameter,
        state: Mutex::new(QueueTimerState {
            period: (period_ms > 0).then(|| Duration::from_millis(u64::from(period_ms))),
            ..QueueTimerState::default()
        }),
        idle: Condvar::new(),
    });
    {
        let mut state = timer.state();
        timer.arm(&mut state, Instant::now() + Duration::from_millis(u64::from(due_ms)));
    }
    q.timers().push(timer.clone());
    // SAFETY: the caller's out parameter.
    unsafe { *out = pool::into_handle(timer) };
    1
}

unsafe extern "win64" fn ChangeTimerQueueTimer(_queue: usize, handle: usize, due_ms: u32, period_ms: u32) -> i32 {
    let Some(timer) = pool::from_handle::<QueueTimer>(handle) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    let mut state = timer.state();
    if state.deleted {
        return fail(error::INVALID_HANDLE, 0);
    }
    if let Some(task) = state.task.take() {
        cancel(task);
    }
    state.generation += 1;
    state.period = (period_ms > 0).then(|| Duration::from_millis(u64::from(period_ms)));
    timer.arm(&mut state, Instant::now() + Duration::from_millis(u64::from(due_ms)));
    1
}

/// Stops `timer`; with `completion` `INVALID_HANDLE_VALUE`, waits for its
/// running callbacks; with an event, signals it once they are done. Returns
/// false (`ERROR_IO_PENDING`) when callbacks still run and nobody waits.
fn delete_timer(timer: &Arc<QueueTimer>, completion: usize) -> bool {
    let mut state = timer.state();
    state.deleted = true;
    if let Some(task) = state.task.take() {
        cancel(task);
    }
    state.generation += 1;
    if state.running == 0 {
        drop(state);
        if completion != 0
            && completion != INVALID_HANDLE_VALUE
            && let Some(event) = object(completion)
        {
            signal(&event);
        }
        return true;
    }
    match completion {
        INVALID_HANDLE_VALUE => {
            // A callback deleting its own timer must not wait for itself.
            if pool::in_callback_of(Arc::as_ptr(timer) as usize) {
                return true;
            }
            while state.running > 0 {
                state = timer.idle.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            true
        }
        0 => false,
        event => {
            state.completion = object(event);
            true
        }
    }
}

unsafe extern "win64" fn DeleteTimerQueueTimer(queue_handle: usize, handle: usize, completion: usize) -> i32 {
    let Some(timer) = pool::take_handle::<QueueTimer>(handle) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    if let Some(q) = queue(queue_handle) {
        q.timers().retain(|t| !Arc::ptr_eq(t, &timer));
    }
    if delete_timer(&timer, completion) { 1 } else { fail(error::IO_PENDING, 0) }
}

unsafe extern "win64" fn DeleteTimerQueueEx(queue_handle: usize, completion: usize) -> i32 {
    let Some(q) = pool::take_handle::<TimerQueue>(queue_handle) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    let timers = std::mem::take(&mut *q.timers.lock().unwrap_or_else(|e| e.into_inner()));
    // Waits per timer when asked to; an event is signaled after the last.
    let each = if completion == INVALID_HANDLE_VALUE { INVALID_HANDLE_VALUE } else { 0 };
    for t in &timers {
        if let Some(handle) = pool::handle_of(t) {
            pool::take_handle::<QueueTimer>(handle);
        }
        delete_timer(t, each);
    }
    if completion != 0
        && completion != INVALID_HANDLE_VALUE
        && let Some(event) = object(completion)
    {
        signal(&event);
    }
    1
}

unsafe extern "win64" fn DeleteTimerQueue(queue_handle: usize) -> i32 {
    // SAFETY: as DeleteTimerQueueEx.
    unsafe { DeleteTimerQueueEx(queue_handle, 0) }
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: CreateWaitableTimerW, CreateWaitableTimerA, CreateWaitableTimerExW, OpenWaitableTimerW,
        SetWaitableTimer, SetWaitableTimerEx, CancelWaitableTimer, CreateTimerQueue, CreateTimerQueueTimer,
        ChangeTimerQueueTimer, DeleteTimerQueueTimer, DeleteTimerQueueEx, DeleteTimerQueue);
}
