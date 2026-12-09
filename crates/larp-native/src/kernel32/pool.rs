//! The thread pool: worker threads that run the title's callbacks, and the
//! API over them: work (`SubmitThreadpoolWork`), timers
//! (`SetThreadpoolTimer`), waits (`SetThreadpoolWait`), I/O completions
//! (`CreateThreadpoolIo`), simple callbacks, cleanup groups, the
//! "when the callback returns" actions; and the older `QueueUserWorkItem`
//! and `RegisterWaitForSingleObject`.
//!
//! Workers are Windows threads (a TEB, thread attach and detach for the
//! images), made as work arrives: one per processor at once, and more,
//! one at a time, only while every worker is busy and work waits (a
//! callback that blocks on another callback must not deadlock the pool,
//! and a burst of short work must not make hundreds of threads). Idle
//! workers stay for the next work.
//!
//! The pool objects the title gets (`PTP_WORK` and the rest, and the
//! handles of timer-queue timers and registered waits) are pointers to
//! reference-counted state, checked against a registry before use.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use super::object::{WAIT_ABANDONED_0, WAIT_OBJECT_0, WAIT_TIMEOUT, wait};
use super::timer::{cancel, due_instant, schedule};
use super::{INVALID_HANDLE_VALUE, Object, Table, error, fail, object};
use crate::crt::exports;
use crate::teb;

// --- the workers ------------------------------------------------------------------

/// Work for a worker: the title's callback, wrapped.
pub(crate) type Job = Box<dyn FnOnce() + Send>;

struct Queue {
    jobs: VecDeque<Job>,
    workers: usize,
    idle: usize,
    /// A starvation check is scheduled.
    watching: bool,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue { jobs: VecDeque::new(), workers: 0, idle: 0, watching: false });
static WORK_READY: Condvar = Condvar::new();

/// Windows' default thread limit for a pool.
const MAX_WORKERS: usize = 512;
/// How long work may wait with every worker busy before another starts.
const STARVED: Duration = Duration::from_millis(10);

fn queue() -> MutexGuard<'static, Queue> {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner())
}

fn processors() -> usize {
    super::system::processors().max(1) as usize
}

/// A pool wait's result as its callback sees it: an abandoned mutex
/// counts as signaled (the callback's result is signaled or timed out).
fn signaled(result: u32) -> u32 {
    if result == WAIT_ABANDONED_0 { WAIT_OBJECT_0 } else { result }
}

/// Runs `job` on a pool worker.
pub(crate) fn submit(job: Job) {
    let mut q = queue();
    q.jobs.push_back(job);
    if q.idle > 0 {
        WORK_READY.notify_one();
    } else if q.workers < processors() {
        q.workers += 1;
        spawn_worker();
    } else if !q.watching {
        q.watching = true;
        schedule(Instant::now() + STARVED, Box::new(check_starved));
    }
}

/// On the timer service: work has waited with every worker busy, so one
/// more worker starts; checks again while that lasts.
fn check_starved() {
    let mut q = queue();
    if q.jobs.is_empty() || q.idle > 0 {
        q.watching = false;
        return;
    }
    if q.workers < MAX_WORKERS {
        q.workers += 1;
        spawn_worker();
    }
    schedule(Instant::now() + STARVED, Box::new(check_starved));
}

fn spawn_worker() {
    let spawned = std::thread::Builder::new().name("title pool".into()).stack_size(1 << 20).spawn(|| {
        // SAFETY: the TEB lives while the worker runs the title's callbacks.
        let _teb = unsafe { teb::attach() }.expect("no memory for a pool thread's TEB");
        // SAFETY: the images are ready to run (a title submitted work).
        unsafe { teb::run_tls_callbacks(teb::DLL_THREAD_ATTACH) };
        super::thread::settle_priority();
        let mut q = queue();
        loop {
            if let Some(job) = q.jobs.pop_front() {
                drop(q);
                job();
                q = queue();
                continue;
            }
            q.idle += 1;
            q = WORK_READY.wait(q).unwrap_or_else(|e| e.into_inner());
            q.idle -= 1;
        }
    });
    if spawned.is_err() {
        queue().workers -= 1;
        tracing::warn!("the thread pool could not start a worker");
    }
}

// --- the objects' handles ------------------------------------------------------------

/// Live pool objects: pointer to its type.
fn live() -> MutexGuard<'static, HashMap<usize, TypeId>> {
    static LIVE: OnceLock<Mutex<HashMap<usize, TypeId>>> = OnceLock::new();
    LIVE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The pointer the title gets for `object`; holds a reference until
/// [`take_handle`].
pub(crate) fn into_handle<T: Any + Send + Sync>(object: Arc<T>) -> usize {
    let handle = Arc::into_raw(object) as usize;
    live().insert(handle, TypeId::of::<T>());
    handle
}

/// The object behind a pointer from [`into_handle`], if it is a live `T`.
pub(crate) fn from_handle<T: Any + Send + Sync>(handle: usize) -> Option<Arc<T>> {
    let live = live();
    if live.get(&handle) != Some(&TypeId::of::<T>()) {
        return None;
    }
    // SAFETY: a pointer from `Arc::into_raw` of a `T` whose reference the
    // registry still holds (checked under its lock).
    unsafe {
        Arc::increment_strong_count(handle as *const T);
        Some(Arc::from_raw(handle as *const T))
    }
}

/// Ends a pointer's life: the registry's reference is given back.
pub(crate) fn take_handle<T: Any + Send + Sync>(handle: usize) -> Option<Arc<T>> {
    let mut live = live();
    if live.get(&handle) != Some(&TypeId::of::<T>()) {
        return None;
    }
    live.remove(&handle);
    // SAFETY: as above; the registry's reference becomes this one.
    Some(unsafe { Arc::from_raw(handle as *const T) })
}

/// The pointer for `object`, if it still has one.
pub(crate) fn handle_of<T: Any + Send + Sync>(object: &Arc<T>) -> Option<usize> {
    let handle = Arc::as_ptr(object) as usize;
    live().contains_key(&handle).then_some(handle)
}

// --- running callbacks -------------------------------------------------------------

/// How many of an object's callbacks are queued and running, and the
/// wait for them to finish (`WaitForThreadpoolWorkCallbacks` and the rest).
#[derive(Default)]
pub(crate) struct Tracker {
    counts: Mutex<(u32, u32)>,
    idle: Condvar,
}

impl Tracker {
    fn counts(&self) -> MutexGuard<'_, (u32, u32)> {
        self.counts.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn queued(&self) {
        self.counts().0 += 1;
    }

    /// A queued callback is about to run; false if it was cancelled.
    fn start(&self) -> bool {
        let mut c = self.counts();
        if c.0 == 0 {
            return false;
        }
        c.0 -= 1;
        c.1 += 1;
        true
    }

    fn finish(&self) {
        let mut c = self.counts();
        c.1 -= 1;
        if *c == (0, 0) {
            self.idle.notify_all();
        }
    }

    /// Waits until no callback is queued or running; `cancel` drops the
    /// queued ones first. A callback waiting for its own object does not
    /// wait for itself.
    fn wait(&self, cancel: bool, owner: usize) {
        let mut c = self.counts();
        if cancel {
            c.0 = 0;
        }
        let me = usize::from(in_callback_of(owner));
        while c.0 > 0 || c.1 as usize > me {
            c = self.idle.wait(c).unwrap_or_else(|e| e.into_inner());
        }
    }
}

thread_local! {
    /// The object whose callback this thread runs, 0 if none.
    static CURRENT_CALLBACK: Cell<usize> = const { Cell::new(0) };
}

/// Whether the calling thread runs a callback of the object at `owner`.
pub(crate) fn in_callback_of(owner: usize) -> bool {
    owner != 0 && CURRENT_CALLBACK.with(Cell::get) == owner
}

/// What to do as a callback returns (`SetEventWhenCallbackReturns` ...).
enum Action {
    Call(&'static str, usize, usize),
}

/// A `PTP_CALLBACK_INSTANCE`: lives on the worker's stack for the callback.
struct Instance {
    actions: RefCell<Vec<Action>>,
    tracker: RefCell<Option<Arc<Tracker>>>,
}

/// Runs a callback of `owner` (counted in `tracker`, if any) with a fresh
/// callback instance; then the instance's actions.
fn run_callback(owner: usize, tracker: Option<Arc<Tracker>>, call: impl FnOnce(usize)) {
    if tracker.as_ref().is_some_and(|t| !t.start()) {
        return;
    }
    let instance = Instance { actions: RefCell::new(Vec::new()), tracker: RefCell::new(tracker) };
    let outer = CURRENT_CALLBACK.with(|c| c.replace(owner));
    call(&instance as *const Instance as usize);
    CURRENT_CALLBACK.with(|c| c.set(outer));
    for Action::Call(name, a, b) in instance.actions.take() {
        if let Some(f) = super::resolve(name) {
            // SAFETY: one of our own functions of up to three arguments;
            // the third, where there is one (ReleaseSemaphore's old count),
            // is null.
            let f: unsafe extern "win64" fn(usize, usize, usize) -> usize = unsafe { std::mem::transmute(f) };
            unsafe { f(a, b, 0) };
        }
    }
    if let Some(t) = instance.tracker.take() {
        t.finish();
    }
}

/// The instance a title passes back, during its callback.
unsafe fn instance<'a>(pci: usize) -> Option<&'a Instance> {
    // SAFETY: an instance pointer we gave the running callback.
    (pci != 0).then(|| unsafe { &*(pci as *const Instance) })
}

fn when_done(pci: usize, action: Action) {
    // SAFETY: the title's instance pointer.
    if let Some(i) = unsafe { instance(pci) } {
        i.actions.borrow_mut().push(action);
    }
}

unsafe extern "win64" fn SetEventWhenCallbackReturns(pci: usize, event: usize) {
    when_done(pci, Action::Call("SetEvent", event, 0));
}

unsafe extern "win64" fn ReleaseSemaphoreWhenCallbackReturns(pci: usize, semaphore: usize, count: u32) {
    // ReleaseSemaphore's third argument (the old count) is left null.
    when_done(pci, Action::Call("ReleaseSemaphore", semaphore, count as usize));
}

unsafe extern "win64" fn ReleaseMutexWhenCallbackReturns(pci: usize, mutex: usize) {
    when_done(pci, Action::Call("ReleaseMutex", mutex, 0));
}

unsafe extern "win64" fn LeaveCriticalSectionWhenCallbackReturns(pci: usize, section: usize) {
    when_done(pci, Action::Call("LeaveCriticalSection", section, 0));
}

unsafe extern "win64" fn FreeLibraryWhenCallbackReturns(pci: usize, module: usize) {
    when_done(pci, Action::Call("FreeLibrary", module, 0));
}

/// The pool grows by itself when callbacks block: always yes.
unsafe extern "win64" fn CallbackMayRunLong(_pci: usize) -> i32 {
    1
}

/// The callback counts as finished for those waiting on its object.
unsafe extern "win64" fn DisassociateCurrentThreadFromCallback(pci: usize) {
    // SAFETY: the title's instance pointer.
    if let Some(i) = unsafe { instance(pci) }
        && let Some(t) = i.tracker.take()
    {
        t.finish();
    }
}

// --- callback environments and cleanup groups ---------------------------------------

/// A cleanup group: the objects made with it, closed together.
pub(crate) struct Group {
    members: Mutex<Vec<(usize, Kind)>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Work,
    Timer,
    Wait,
    Io,
}

/// The cleanup group a `TP_CALLBACK_ENVIRON` names: `Version` (4 bytes),
/// `Pool`, then `CleanupGroup` at offset 16.
unsafe fn env_group(env: usize) -> Option<Arc<Group>> {
    if env == 0 {
        return None;
    }
    // SAFETY: the title's callback environment.
    let group = unsafe { ((env + 16) as *const usize).read_unaligned() };
    from_handle::<Group>(group)
}

/// Makes `object` a pool object of the title's, in its environment's group.
unsafe fn adopt<T: Any + Send + Sync>(object: Arc<T>, kind: Kind, env: usize) -> usize {
    let handle = into_handle(object);
    // SAFETY: the caller's environment.
    if let Some(group) = unsafe { env_group(env) } {
        group.members.lock().unwrap_or_else(|e| e.into_inner()).push((handle, kind));
    }
    handle
}

/// Removes a closed object from whichever group has it.
fn leave_groups(handle: usize) {
    let groups: Vec<usize> = live().iter().filter(|(_, t)| **t == TypeId::of::<Group>()).map(|(h, _)| *h).collect();
    for g in groups {
        if let Some(group) = from_handle::<Group>(g) {
            group.members.lock().unwrap_or_else(|e| e.into_inner()).retain(|(h, _)| *h != handle);
        }
    }
}

unsafe extern "win64" fn CreateThreadpoolCleanupGroup() -> usize {
    into_handle(Arc::new(Group { members: Mutex::new(Vec::new()) }))
}

unsafe extern "win64" fn CloseThreadpoolCleanupGroupMembers(group: usize, cancel: i32, _context: usize) {
    let Some(group) = from_handle::<Group>(group) else { return };
    let members = std::mem::take(&mut *group.members.lock().unwrap_or_else(|e| e.into_inner()));
    // SAFETY: our own functions, on the group's live members.
    unsafe {
        for (handle, kind) in members {
            match kind {
                Kind::Work => {
                    WaitForThreadpoolWorkCallbacks(handle, cancel);
                    CloseThreadpoolWork(handle);
                }
                Kind::Timer => {
                    SetThreadpoolTimer(handle, std::ptr::null(), 0, 0);
                    WaitForThreadpoolTimerCallbacks(handle, cancel);
                    CloseThreadpoolTimer(handle);
                }
                Kind::Wait => {
                    SetThreadpoolWait(handle, 0, std::ptr::null());
                    WaitForThreadpoolWaitCallbacks(handle, cancel);
                    CloseThreadpoolWait(handle);
                }
                Kind::Io => {
                    WaitForThreadpoolIoCallbacks(handle, cancel);
                    CloseThreadpoolIo(handle);
                }
            }
        }
    }
}

unsafe extern "win64" fn CloseThreadpoolCleanupGroup(group: usize) {
    take_handle::<Group>(group);
}

/// A private pool: every pool here is the one process pool.
struct PrivatePool;

unsafe extern "win64" fn CreateThreadpool(_reserved: usize) -> usize {
    into_handle(Arc::new(PrivatePool))
}

unsafe extern "win64" fn CloseThreadpool(pool: usize) {
    take_handle::<PrivatePool>(pool);
}

unsafe extern "win64" fn SetThreadpoolThreadMaximum(_pool: usize, _most: u32) {}

unsafe extern "win64" fn SetThreadpoolThreadMinimum(_pool: usize, _least: u32) -> i32 {
    1
}

unsafe extern "win64" fn SetThreadpoolStackInformation(_pool: usize, _info: usize) -> i32 {
    1
}

// --- work and simple callbacks ---------------------------------------------------------

pub(crate) struct Work {
    callback: usize,
    context: usize,
    tracker: Arc<Tracker>,
}

/// `PTP_WORK_CALLBACK`: (instance, context, work).
type WorkCallback = unsafe extern "win64" fn(usize, usize, usize);

unsafe extern "win64" fn CreateThreadpoolWork(callback: usize, context: usize, env: usize) -> usize {
    if callback == 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let work = Arc::new(Work { callback, context, tracker: Arc::default() });
    // SAFETY: the title's environment.
    unsafe { adopt(work, Kind::Work, env) }
}

unsafe extern "win64" fn SubmitThreadpoolWork(handle: usize) {
    let Some(work) = from_handle::<Work>(handle) else { return };
    work.tracker.queued();
    submit(Box::new(move || {
        run_callback(handle, Some(work.tracker.clone()), |pci| {
            // SAFETY: the title's PTP_WORK_CALLBACK.
            let f: WorkCallback = unsafe { std::mem::transmute(work.callback) };
            unsafe { f(pci, work.context, handle) };
        });
    }));
}

unsafe extern "win64" fn WaitForThreadpoolWorkCallbacks(handle: usize, cancel: i32) {
    if let Some(work) = from_handle::<Work>(handle) {
        work.tracker.wait(cancel != 0, handle);
    }
}

unsafe extern "win64" fn CloseThreadpoolWork(handle: usize) {
    if take_handle::<Work>(handle).is_some() {
        leave_groups(handle);
    }
}

/// `PTP_SIMPLE_CALLBACK`: (instance, context).
type SimpleCallback = unsafe extern "win64" fn(usize, usize);

unsafe extern "win64" fn TrySubmitThreadpoolCallback(callback: usize, context: usize, _env: usize) -> i32 {
    if callback == 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    submit(Box::new(move || {
        run_callback(0, None, |pci| {
            // SAFETY: the title's PTP_SIMPLE_CALLBACK.
            let f: SimpleCallback = unsafe { std::mem::transmute(callback) };
            unsafe { f(pci, context) };
        });
    }));
    1
}

/// `QueueUserWorkItem`: `function(context)` on the pool.
unsafe extern "win64" fn QueueUserWorkItem(function: usize, context: usize, _flags: u32) -> i32 {
    if function == 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    submit(Box::new(move || {
        // SAFETY: the title's LPTHREAD_START_ROUTINE.
        let f: unsafe extern "win64" fn(usize) -> u32 = unsafe { std::mem::transmute(function) };
        unsafe { f(context) };
    }));
    1
}

// --- timers ----------------------------------------------------------------------------

pub(crate) struct PoolTimer {
    callback: usize,
    context: usize,
    tracker: Arc<Tracker>,
    armed: Mutex<TimerArmed>,
}

#[derive(Default)]
struct TimerArmed {
    task: Option<u64>,
    generation: u64,
    set: bool,
}

fn fire_timer(handle: usize, generation: u64, due: Instant, period: Option<Duration>) {
    let Some(timer) = from_handle::<PoolTimer>(handle) else { return };
    let mut armed = timer.armed.lock().unwrap_or_else(|e| e.into_inner());
    if armed.generation != generation {
        return;
    }
    armed.task = match period {
        Some(p) => {
            let next = (due + p).max(Instant::now());
            Some(schedule(next, Box::new(move || fire_timer(handle, generation, next, period))))
        }
        None => {
            armed.set = false;
            None
        }
    };
    drop(armed);
    timer.tracker.queued();
    let t = timer.clone();
    submit(Box::new(move || {
        run_callback(handle, Some(t.tracker.clone()), |pci| {
            // SAFETY: the title's PTP_TIMER_CALLBACK: (instance, context, timer).
            let f: WorkCallback = unsafe { std::mem::transmute(t.callback) };
            unsafe { f(pci, t.context, handle) };
        });
    }));
}

unsafe extern "win64" fn CreateThreadpoolTimer(callback: usize, context: usize, env: usize) -> usize {
    if callback == 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let timer = Arc::new(PoolTimer { callback, context, tracker: Arc::default(), armed: Mutex::default() });
    // SAFETY: the title's environment.
    unsafe { adopt(timer, Kind::Timer, env) }
}

/// Sets (or with no due time, stops) the timer; whether it was set before.
unsafe extern "win64" fn SetThreadpoolTimerEx(handle: usize, due: *const i64, period: u32, _window: u32) -> i32 {
    let Some(timer) = from_handle::<PoolTimer>(handle) else { return 0 };
    let mut armed = timer.armed.lock().unwrap_or_else(|e| e.into_inner());
    let was = armed.set;
    if let Some(task) = armed.task.take() {
        cancel(task);
    }
    armed.generation += 1;
    armed.set = !due.is_null();
    if due.is_null() {
        return i32::from(was);
    }
    // SAFETY: the caller's FILETIME (a 64-bit due time).
    let when = due_instant(unsafe { due.read_unaligned() });
    let (generation, period) = (armed.generation, (period > 0).then(|| Duration::from_millis(u64::from(period))));
    armed.task = Some(schedule(when, Box::new(move || fire_timer(handle, generation, when, period))));
    i32::from(was)
}

unsafe extern "win64" fn SetThreadpoolTimer(handle: usize, due: *const i64, period: u32, window: u32) {
    // SAFETY: as SetThreadpoolTimerEx.
    unsafe { SetThreadpoolTimerEx(handle, due, period, window) };
}

unsafe extern "win64" fn IsThreadpoolTimerSet(handle: usize) -> i32 {
    from_handle::<PoolTimer>(handle).map_or(0, |t| i32::from(t.armed.lock().unwrap_or_else(|e| e.into_inner()).set))
}

unsafe extern "win64" fn WaitForThreadpoolTimerCallbacks(handle: usize, cancel: i32) {
    if let Some(timer) = from_handle::<PoolTimer>(handle) {
        timer.tracker.wait(cancel != 0, handle);
    }
}

unsafe extern "win64" fn CloseThreadpoolTimer(handle: usize) {
    if let Some(timer) = take_handle::<PoolTimer>(handle) {
        let mut armed = timer.armed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(task) = armed.task.take() {
            cancel(task);
        }
        armed.generation += 1;
        drop(armed);
        leave_groups(handle);
    }
}

// --- waits -------------------------------------------------------------------------------

pub(crate) struct PoolWait {
    callback: usize,
    context: usize,
    tracker: Arc<Tracker>,
    armed: Mutex<WaitArmed>,
}

#[derive(Default)]
struct WaitArmed {
    generation: u64,
    /// Set to stop the pending wait.
    cancel: Option<Arc<Object>>,
}

/// An event of our own, in no handle table.
fn private_event() -> Arc<Object> {
    let handle = super::resolve("CreateEventW").map(|f| {
        // SAFETY: our own CreateEventW: manual reset, not set, no name.
        let f: unsafe extern "win64" fn(usize, i32, i32, usize) -> usize = unsafe { std::mem::transmute(f) };
        unsafe { f(0, 1, 0, 0) }
    });
    let handle = handle.expect("CreateEventW is ours");
    let event = object(handle).expect("a handle just made");
    super::close_handle(handle);
    event
}

fn set_private(event: &Object) {
    if let Object::Event(e) = event {
        super::object::set_event(e, true);
    }
}

/// How long until a Windows due time, in milliseconds (null: forever).
unsafe fn due_ms(due: *const i64) -> u32 {
    if due.is_null() {
        return u32::MAX;
    }
    // SAFETY: the caller's FILETIME.
    let when = due_instant(unsafe { due.read_unaligned() });
    when.saturating_duration_since(Instant::now()).as_millis().min(u128::from(u32::MAX - 1)) as u32
}

unsafe extern "win64" fn CreateThreadpoolWait(callback: usize, context: usize, env: usize) -> usize {
    if callback == 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let w = Arc::new(PoolWait { callback, context, tracker: Arc::default(), armed: Mutex::default() });
    // SAFETY: the title's environment.
    unsafe { adopt(w, Kind::Wait, env) }
}

/// Waits for `target` (or the timeout) on a thread of its own, then queues
/// the callback; setting again or with no handle stops a pending wait.
/// Whether a pending wait was stopped.
unsafe extern "win64" fn SetThreadpoolWaitEx(handle: usize, target: usize, timeout: *const i64, _reserved: usize) -> i32 {
    let Some(w) = from_handle::<PoolWait>(handle) else { return 0 };
    let mut armed = w.armed.lock().unwrap_or_else(|e| e.into_inner());
    armed.generation += 1;
    let stopped = armed.cancel.take().inspect(|c| set_private(c)).is_some();
    let Some(target) = (target != 0).then(|| object(target)).flatten() else {
        return i32::from(stopped);
    };
    let cancel = private_event();
    armed.cancel = Some(cancel.clone());
    let generation = armed.generation;
    drop(armed);
    // SAFETY: the caller's due time.
    let ms = unsafe { due_ms(timeout) };
    let spawned = std::thread::Builder::new().name("title wait".into()).spawn(move || {
        super::thread::service_thread_priority();
        let r = signaled(wait(&[target, cancel], false, ms, false));
        if r != WAIT_OBJECT_0 && r != WAIT_TIMEOUT {
            return; // stopped, or the wait failed
        }
        let mut armed = w.armed.lock().unwrap_or_else(|e| e.into_inner());
        if armed.generation != generation {
            return;
        }
        armed.cancel = None; // one wait per set
        drop(armed);
        w.tracker.queued();
        let w2 = w.clone();
        submit(Box::new(move || {
            run_callback(handle, Some(w2.tracker.clone()), |pci| {
                // SAFETY: the title's PTP_WAIT_CALLBACK: (instance, context, wait, result).
                let f: unsafe extern "win64" fn(usize, usize, usize, u32) = unsafe { std::mem::transmute(w2.callback) };
                unsafe { f(pci, w2.context, handle, r) };
            });
        }));
    });
    if spawned.is_err() {
        tracing::warn!("SetThreadpoolWait: no thread for the wait");
    }
    i32::from(stopped)
}

unsafe extern "win64" fn SetThreadpoolWait(handle: usize, target: usize, timeout: *const i64) {
    // SAFETY: as SetThreadpoolWaitEx.
    unsafe { SetThreadpoolWaitEx(handle, target, timeout, 0) };
}

unsafe extern "win64" fn WaitForThreadpoolWaitCallbacks(handle: usize, cancel: i32) {
    if let Some(w) = from_handle::<PoolWait>(handle) {
        w.tracker.wait(cancel != 0, handle);
    }
}

unsafe extern "win64" fn CloseThreadpoolWait(handle: usize) {
    if let Some(w) = take_handle::<PoolWait>(handle) {
        let mut armed = w.armed.lock().unwrap_or_else(|e| e.into_inner());
        armed.generation += 1;
        if let Some(c) = armed.cancel.take() {
            set_private(&c);
        }
        drop(armed);
        leave_groups(handle);
    }
}

// --- I/O completions ----------------------------------------------------------------------

pub(crate) struct PoolIo {
    callback: usize,
    context: usize,
    tracker: Arc<Tracker>,
    closed: AtomicBool,
}

/// An I/O on a file bound to `io` completed: its callback goes to the pool
/// with `(overlapped, error, bytes)`.
pub(crate) fn io_completed(io: &Arc<PoolIo>, overlapped: usize, result: u32, bytes: usize) {
    if io.closed.load(Ordering::Relaxed) {
        return;
    }
    let Some(handle) = handle_of(io) else { return };
    io.tracker.queued();
    let io = io.clone();
    submit(Box::new(move || {
        run_callback(handle, Some(io.tracker.clone()), |pci| {
            // SAFETY: the title's PTP_WIN32_IO_CALLBACK:
            // (instance, context, overlapped, result, bytes, io).
            let f: unsafe extern "win64" fn(usize, usize, usize, u32, usize, usize) =
                unsafe { std::mem::transmute(io.callback) };
            unsafe { f(pci, io.context, overlapped, result, bytes, handle) };
        });
    }));
}

unsafe extern "win64" fn CreateThreadpoolIo(file: usize, callback: usize, context: usize, env: usize) -> usize {
    let Some(o) = object(file) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    if callback == 0 || !matches!(&*o, Object::File(_)) {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let io = Arc::new(PoolIo { callback, context, tracker: Arc::default(), closed: AtomicBool::new(false) });
    if !super::file::bind_completion(&o, super::file::Completion::Pool(io.clone())) {
        return fail(error::INVALID_PARAMETER, 0);
    }
    // SAFETY: the title's environment.
    unsafe { adopt(io, Kind::Io, env) }
}

/// Every I/O here completes before its call returns: nothing to arm.
unsafe extern "win64" fn StartThreadpoolIo(_io: usize) {}

unsafe extern "win64" fn CancelThreadpoolIo(_io: usize) {}

unsafe extern "win64" fn WaitForThreadpoolIoCallbacks(handle: usize, cancel: i32) {
    if let Some(io) = from_handle::<PoolIo>(handle) {
        io.tracker.wait(cancel != 0, handle);
    }
}

unsafe extern "win64" fn CloseThreadpoolIo(handle: usize) {
    if let Some(io) = take_handle::<PoolIo>(handle) {
        io.closed.store(true, Ordering::Relaxed);
        leave_groups(handle);
    }
}

// --- registered waits (RegisterWaitForSingleObject) -----------------------------------------

const WT_EXECUTEONLYONCE: u32 = 0x8;

pub(crate) struct Registered {
    cancel: Arc<Object>,
    running: Mutex<u32>,
    idle: Condvar,
    completion: Mutex<Option<Arc<Object>>>,
}

unsafe extern "win64" fn RegisterWaitForSingleObject(
    out: *mut usize,
    target: usize,
    callback: usize,
    context: usize,
    ms: u32,
    flags: u32,
) -> i32 {
    let Some(target) = object(target) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    if out.is_null() || callback == 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let r = Arc::new(Registered {
        cancel: private_event(),
        running: Mutex::new(0),
        idle: Condvar::new(),
        completion: Mutex::new(None),
    });
    let handle = into_handle(r.clone());
    let spawned = std::thread::Builder::new().name("title wait".into()).spawn(move || {
        super::thread::service_thread_priority();
        loop {
            let result = signaled(wait(&[target.clone(), r.cancel.clone()], false, ms, false));
            if result != WAIT_OBJECT_0 && result != WAIT_TIMEOUT {
                return;
            }
            *r.running.lock().unwrap_or_else(|e| e.into_inner()) += 1;
            let r2 = r.clone();
            submit(Box::new(move || {
                run_callback(handle, None, |_| {
                    // SAFETY: the title's WAITORTIMERCALLBACK: (context, timed out).
                    let f: unsafe extern "win64" fn(usize, u8) = unsafe { std::mem::transmute(callback) };
                    unsafe { f(context, u8::from(result == WAIT_TIMEOUT)) };
                });
                let mut running = r2.running.lock().unwrap_or_else(|e| e.into_inner());
                *running -= 1;
                if *running == 0 {
                    r2.idle.notify_all();
                    if let Some(event) = r2.completion.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        set_private(&event);
                    }
                }
            }));
            if flags & WT_EXECUTEONLYONCE != 0 {
                return;
            }
        }
    });
    if spawned.is_err() {
        take_handle::<Registered>(handle);
        return fail(error::NOT_ENOUGH_MEMORY, 0);
    }
    // SAFETY: the caller's out parameter.
    unsafe { *out = handle };
    1
}

unsafe extern "win64" fn UnregisterWaitEx(handle: usize, completion: usize) -> i32 {
    let Some(r) = take_handle::<Registered>(handle) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    set_private(&r.cancel);
    let mut running = r.running.lock().unwrap_or_else(|e| e.into_inner());
    if *running == 0 || in_callback_of(handle) {
        drop(running);
        if completion != 0
            && completion != INVALID_HANDLE_VALUE
            && let Some(event) = object(completion)
        {
            set_private(&event);
        }
        return 1;
    }
    match completion {
        INVALID_HANDLE_VALUE => {
            while *running > 0 {
                running = r.idle.wait(running).unwrap_or_else(|e| e.into_inner());
            }
            1
        }
        0 => fail(error::IO_PENDING, 0),
        event => {
            *r.completion.lock().unwrap_or_else(|e| e.into_inner()) = object(event);
            1
        }
    }
}

unsafe extern "win64" fn UnregisterWait(handle: usize) -> i32 {
    // SAFETY: as UnregisterWaitEx.
    unsafe { UnregisterWaitEx(handle, 0) }
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: SetEventWhenCallbackReturns, ReleaseSemaphoreWhenCallbackReturns, ReleaseMutexWhenCallbackReturns,
        LeaveCriticalSectionWhenCallbackReturns, FreeLibraryWhenCallbackReturns, CallbackMayRunLong,
        DisassociateCurrentThreadFromCallback, CreateThreadpoolCleanupGroup, CloseThreadpoolCleanupGroupMembers,
        CloseThreadpoolCleanupGroup, CreateThreadpool, CloseThreadpool, SetThreadpoolThreadMaximum,
        SetThreadpoolThreadMinimum, SetThreadpoolStackInformation, CreateThreadpoolWork, SubmitThreadpoolWork,
        WaitForThreadpoolWorkCallbacks, CloseThreadpoolWork, TrySubmitThreadpoolCallback, QueueUserWorkItem,
        CreateThreadpoolTimer, SetThreadpoolTimerEx, SetThreadpoolTimer, IsThreadpoolTimerSet,
        WaitForThreadpoolTimerCallbacks, CloseThreadpoolTimer, CreateThreadpoolWait, SetThreadpoolWaitEx,
        SetThreadpoolWait, WaitForThreadpoolWaitCallbacks, CloseThreadpoolWait, CreateThreadpoolIo, StartThreadpoolIo,
        CancelThreadpoolIo, WaitForThreadpoolIoCallbacks, CloseThreadpoolIo, RegisterWaitForSingleObject,
        UnregisterWaitEx, UnregisterWait);
    // ntdll's names.
    let aliases: &[(&'static str, &str)] = &[
        ("TpPostWork", "SubmitThreadpoolWork"),
        ("TpWaitForWork", "WaitForThreadpoolWorkCallbacks"),
        ("TpReleaseWork", "CloseThreadpoolWork"),
        ("TpSetTimer", "SetThreadpoolTimer"),
        ("TpReleaseTimer", "CloseThreadpoolTimer"),
    ];
    for &(alias, name) in aliases {
        if let Some(&f) = t.get(name) {
            t.insert(alias, f);
        }
    }
}
