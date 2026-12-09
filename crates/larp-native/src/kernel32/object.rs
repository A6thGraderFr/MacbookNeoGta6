//! Waitable objects: events, semaphores and mutexes, and the waits on any
//! handle (`WaitForSingleObject`, `WaitForMultipleObjects`, threads and
//! timers included), alertable waits and APCs (`QueueUserAPC`);
//! `CloseHandle`, `DuplicateHandle`, and named objects.
//!
//! Every object's state changes under one process-wide lock, which is held
//! only for the change. A waiting thread sleeps on its own condition
//! variable, listed under each object it waits for, so a change wakes the
//! threads waiting on that object and no others (a thread waiting on one
//! event does not wake for every semaphore in the process). A wait checks
//! and takes its objects under the same lock, so `WaitForMultipleObjects`
//! with `bWaitAll` takes all of them or none, and no wake is lost between
//! a check and the sleep.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Instant;

use super::thread::{ThreadState, current_state, current_thread_id};
use super::{CURRENT_PROCESS, Object, Table, close_handle, error, fail, new_handle, object, park};
use crate::crt::{exports, narrow, wide};

pub(crate) struct Event {
    manual: bool,
    signaled: AtomicBool,
}

pub(crate) struct Semaphore {
    count: AtomicI32,
    maximum: i32,
}

pub(crate) struct Mutant {
    /// The owner's thread id, 0 when free.
    owner: AtomicU32,
    recursion: AtomicU32,
    /// Its owner ended without releasing it; the next wait to take it
    /// returns `WAIT_ABANDONED_0` (+ its index), as on Windows.
    abandoned: AtomicBool,
}

/// `WAIT_OBJECT_0`, `WAIT_ABANDONED_0`, `WAIT_IO_COMPLETION`, `WAIT_TIMEOUT`, `WAIT_FAILED`.
pub(crate) const WAIT_OBJECT_0: u32 = 0;
pub(crate) const WAIT_ABANDONED_0: u32 = 0x80;
pub(crate) const WAIT_IO_COMPLETION: u32 = 0xc0;
pub(crate) const WAIT_TIMEOUT: u32 = 0x102;
pub(crate) const WAIT_FAILED: u32 = u32::MAX;
const MAXIMUM_WAIT_OBJECTS: usize = 64;

/// An asynchronous procedure call: run by its thread in an alertable wait.
pub(crate) type Apc = Box<dyn FnOnce() + Send>;

/// The wait lock, and who waits on what: (object key, waiting thread).
static WAIT: Mutex<Vec<(usize, Arc<ThreadState>)>> = Mutex::new(Vec::new());

fn wait_lock() -> MutexGuard<'static, Vec<(usize, Arc<ThreadState>)>> {
    WAIT.lock().unwrap_or_else(|e| e.into_inner())
}

/// What identifies a waitable thing to its waiters: the address of its
/// state (an event's, a thread's), the same through any handle to it.
pub(crate) fn key<T>(state: &T) -> usize {
    state as *const T as usize
}

fn object_key(object: &Object) -> usize {
    match object {
        Object::Event(e) => key(e),
        Object::Semaphore(s) => key(s),
        Object::Mutex(m) => key(m),
        Object::Thread(t) => key(&**t),
        Object::Timer(t) => key(t),
        Object::Port(p) => key(p),
        other => key(other),
    }
}

/// Changes the waitable state that `key` names with `change`, under the
/// wait lock, and wakes the threads waiting on it.
pub(crate) fn changed<T>(key: usize, change: impl FnOnce() -> T) -> T {
    let waiting = wait_lock();
    let result = change();
    for (k, t) in waiting.iter() {
        if *k == key {
            t.wake.notify_one();
        }
    }
    result
}

/// Queues `apc` for thread `t`, waking it if it waits alertably.
pub(crate) fn queue_apc(t: &ThreadState, apc: Apc) {
    let _waiting = wait_lock();
    t.apcs.lock().unwrap_or_else(|e| e.into_inner()).push_back(apc);
    t.wake.notify_one();
}

/// Runs the calling thread's queued APCs, oldest first; whether there were any.
fn run_apcs(me: &ThreadState) -> bool {
    let mut ran = false;
    loop {
        let next = me.apcs.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
        let Some(apc) = next else { return ran };
        apc();
        ran = true;
    }
}

/// Whether a wait on `object` would be satisfied now (under the lock).
fn ready(object: &Object, me: u32) -> bool {
    match object {
        Object::Event(e) => e.signaled.load(Ordering::Relaxed),
        Object::Semaphore(s) => s.count.load(Ordering::Relaxed) > 0,
        Object::Mutex(m) => [0, me].contains(&m.owner.load(Ordering::Relaxed)),
        Object::Thread(t) => t.done.load(Ordering::Relaxed),
        Object::Timer(t) => t.signaled(),
        // A port is signaled while it holds packets.
        Object::Port(p) => p.ready(),
        // A process that waits on itself waits forever; nothing completes a
        // wait on a mapping.
        Object::Process | Object::Mapping(_) => false,
        // Files are signaled once their (synchronous) I/O is done.
        Object::File(_) | Object::Search(_) | Object::Heap(_) => true,
    }
}

/// Takes what a satisfied wait takes (under the lock); whether it took an
/// abandoned mutex.
fn acquire(object: &Arc<Object>, me: &ThreadState) -> bool {
    match &**object {
        Object::Event(e) if !e.manual => e.signaled.store(false, Ordering::Relaxed),
        Object::Semaphore(s) => {
            s.count.fetch_sub(1, Ordering::Relaxed);
        }
        Object::Mutex(m) => {
            m.owner.store(me.id, Ordering::Relaxed);
            if m.recursion.fetch_add(1, Ordering::Relaxed) == 0 {
                hold(me, object);
            }
            return m.abandoned.swap(false, Ordering::Relaxed);
        }
        Object::Timer(t) => t.acquired(),
        Object::Port(p) => p.take(),
        _ => {}
    }
    false
}

/// Lists a mutex `me` now owns, for abandoning if `me` ends holding it.
fn hold(me: &ThreadState, mutex: &Arc<Object>) {
    let mut held = me.mutexes.lock().unwrap_or_else(|e| e.into_inner());
    if !held.iter().any(|w| std::ptr::eq(w.as_ptr(), Arc::as_ptr(mutex))) {
        held.push(Arc::downgrade(mutex));
    }
}

/// When a thread ends: the mutexes it still owns become free and
/// abandoned, and their waiters wake (one of them gets `WAIT_ABANDONED_0`).
pub(crate) fn abandon_mutexes(t: &ThreadState) {
    let held = std::mem::take(&mut *t.mutexes.lock().unwrap_or_else(|e| e.into_inner()));
    for o in held.iter().filter_map(Weak::upgrade) {
        if let Object::Mutex(m) = &*o {
            changed(key(m), || {
                if m.owner.load(Ordering::Relaxed) == t.id {
                    m.recursion.store(0, Ordering::Relaxed);
                    m.owner.store(0, Ordering::Relaxed);
                    m.abandoned.store(true, Ordering::Relaxed);
                }
            });
        }
    }
}

/// Waits for one of `objects` (or all, with `all`) for `ms` milliseconds;
/// an `alertable` wait also ends, with `WAIT_IO_COMPLETION`, once it has
/// run the APCs queued for the thread. No objects and not alertable: a
/// plain sleep.
pub(crate) fn wait(objects: &[Arc<Object>], all: bool, ms: u32, alertable: bool) -> u32 {
    super::thread::settle_priority();
    let me = current_thread_id();
    let state = current_state();
    let deadline = park::timeout(ms).map(|t| Instant::now() + t);
    let keys: Vec<usize> = objects.iter().map(|o| object_key(o)).collect();
    let mut waiting = wait_lock();
    let mut listed = false;
    let result = loop {
        if !objects.is_empty() {
            if all {
                if objects.iter().all(|o| ready(o, me)) {
                    // Abandoned: the index of the first abandoned mutex.
                    let mut abandoned = None;
                    for (i, o) in objects.iter().enumerate() {
                        if acquire(o, &state) {
                            abandoned.get_or_insert(i);
                        }
                    }
                    break abandoned.map_or(WAIT_OBJECT_0, |i| WAIT_ABANDONED_0 + i as u32);
                }
            } else if let Some(i) = objects.iter().position(|o| ready(o, me)) {
                let base = if acquire(&objects[i], &state) { WAIT_ABANDONED_0 } else { WAIT_OBJECT_0 };
                break base + i as u32;
            }
        }
        if alertable && !state.apcs.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            break WAIT_IO_COMPLETION;
        }
        if !listed {
            waiting.extend(keys.iter().map(|&k| (k, state.clone())));
            listed = true;
        }
        waiting = match deadline {
            None => state.wake.wait(waiting).unwrap_or_else(|e| e.into_inner()),
            Some(d) => {
                let now = Instant::now();
                if now >= d {
                    break WAIT_TIMEOUT;
                }
                state.wake.wait_timeout(waiting, d - now).unwrap_or_else(|e| e.into_inner()).0
            }
        };
    };
    if listed {
        waiting.retain(|(_, t)| !Arc::ptr_eq(t, &state));
    }
    drop(waiting);
    if result == WAIT_IO_COMPLETION {
        run_apcs(&state);
    }
    result
}

unsafe extern "win64" fn WaitForSingleObject(handle: usize, ms: u32) -> u32 {
    // SAFETY: as WaitForSingleObjectEx.
    unsafe { WaitForSingleObjectEx(handle, ms, 0) }
}

unsafe extern "win64" fn WaitForSingleObjectEx(handle: usize, ms: u32, alertable: i32) -> u32 {
    match object(handle) {
        Some(o) => wait(&[o], false, ms, alertable != 0),
        None => fail(error::INVALID_HANDLE, WAIT_FAILED),
    }
}

unsafe extern "win64" fn WaitForMultipleObjects(count: u32, handles: *const usize, all: i32, ms: u32) -> u32 {
    // SAFETY: as WaitForMultipleObjectsEx.
    unsafe { WaitForMultipleObjectsEx(count, handles, all, ms, 0) }
}

unsafe extern "win64" fn WaitForMultipleObjectsEx(
    count: u32,
    handles: *const usize,
    all: i32,
    ms: u32,
    alertable: i32,
) -> u32 {
    if count == 0 || count as usize > MAXIMUM_WAIT_OBJECTS || handles.is_null() {
        return fail(error::INVALID_PARAMETER, WAIT_FAILED);
    }
    // SAFETY: the caller's array of `count` handles.
    let handles = unsafe { std::slice::from_raw_parts(handles, count as usize) };
    let Some(objects) = handles.iter().map(|&h| object(h)).collect::<Option<Vec<_>>>() else {
        return fail(error::INVALID_HANDLE, WAIT_FAILED);
    };
    wait(&objects, all != 0, ms, alertable != 0)
}

unsafe extern "win64" fn SignalObjectAndWait(signal: usize, wait_on: usize, ms: u32, alertable: i32) -> u32 {
    let ok = match object(signal).as_deref() {
        Some(Object::Event(e)) => {
            set_event(e, true);
            true
        }
        // SAFETY: handles of ours.
        Some(Object::Semaphore(_)) => unsafe { ReleaseSemaphore(signal, 1, std::ptr::null_mut()) != 0 },
        Some(Object::Mutex(_)) => unsafe { ReleaseMutex(signal) != 0 },
        _ => fail(error::INVALID_HANDLE, false),
    };
    // SAFETY: as WaitForSingleObjectEx.
    if ok { unsafe { WaitForSingleObjectEx(wait_on, ms, alertable) } } else { WAIT_FAILED }
}

/// `QueueUserAPC`: `function(data)` runs on the thread the next time it
/// waits alertably (`SleepEx`, `WaitFor...Ex` with `bAlertable`).
unsafe extern "win64" fn QueueUserAPC(function: usize, thread: usize, data: usize) -> u32 {
    let Some(o) = object(thread) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    let Object::Thread(t) = &*o else {
        return fail(error::INVALID_HANDLE, 0);
    };
    if function == 0 || t.done.load(Ordering::Relaxed) {
        return fail(error::INVALID_PARAMETER, 0);
    }
    queue_apc(
        t,
        Box::new(move || {
            // SAFETY: the title's PAPCFUNC, given its own argument.
            let f: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(function) };
            unsafe { f(data) };
        }),
    );
    1
}

/// `QueueUserAPC2`: flags (special user APCs) ignored.
unsafe extern "win64" fn QueueUserAPC2(function: usize, thread: usize, data: usize, _flags: u32) -> i32 {
    // SAFETY: as QueueUserAPC.
    i32::from(unsafe { QueueUserAPC(function, thread, data) } != 0)
}

// --- names ------------------------------------------------------------------------

fn names() -> MutexGuard<'static, HashMap<String, Weak<Object>>> {
    static NAMES: OnceLock<Mutex<HashMap<String, Weak<Object>>>> = OnceLock::new();
    NAMES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// A new object, or the existing one of the same name (with
/// `ERROR_ALREADY_EXISTS`, as Windows gives it), as a new handle.
pub(crate) fn create(name: Option<String>, make: impl FnOnce() -> Object, same_kind: fn(&Object) -> bool) -> usize {
    let Some(name) = name else {
        super::set_error(error::SUCCESS);
        return new_handle(Arc::new(make()));
    };
    let mut names = names();
    if let Some(existing) = names.get(&name).and_then(Weak::upgrade) {
        if !same_kind(&existing) {
            return fail(error::INVALID_HANDLE, 0);
        }
        super::set_error(error::ALREADY_EXISTS);
        return new_handle(existing);
    }
    let object = Arc::new(make());
    names.insert(name, Arc::downgrade(&object));
    super::set_error(error::SUCCESS);
    new_handle(object)
}

/// A new handle to the named object of a kind (`OpenEvent` and the rest).
pub(crate) fn open(name: Option<String>, same_kind: fn(&Object) -> bool) -> usize {
    match name.and_then(|n| names().get(&n).and_then(Weak::upgrade)) {
        Some(o) if same_kind(&o) => new_handle(o),
        _ => fail(error::FILE_NOT_FOUND, 0),
    }
}

/// A title's object name (`Local\` and `Global\` are the same namespace).
unsafe fn name_w(name: *const u16) -> Option<String> {
    // SAFETY: the title's string, if any.
    (!name.is_null()).then(|| unsafe { wide(name) })
}

unsafe fn name_a(name: *const std::ffi::c_char) -> Option<String> {
    // SAFETY: as above.
    (!name.is_null()).then(|| unsafe { narrow(name) })
}

// --- events -----------------------------------------------------------------------

const CREATE_EVENT_MANUAL_RESET: u32 = 1;
const CREATE_EVENT_INITIAL_SET: u32 = 2;

fn is_event(o: &Object) -> bool {
    matches!(o, Object::Event(_))
}

fn event(manual: bool, initial: bool) -> Object {
    Object::Event(Event { manual, signaled: AtomicBool::new(initial) })
}

pub(crate) fn set_event(e: &Event, on: bool) {
    changed(key(e), || e.signaled.store(on, Ordering::Relaxed));
}

unsafe extern "win64" fn CreateEventW(_attributes: usize, manual: i32, initial: i32, name: *const u16) -> usize {
    // SAFETY: the title's name.
    create(unsafe { name_w(name) }, || event(manual != 0, initial != 0), is_event)
}

unsafe extern "win64" fn CreateEventA(
    _attributes: usize,
    manual: i32,
    initial: i32,
    name: *const std::ffi::c_char,
) -> usize {
    // SAFETY: as above.
    create(unsafe { name_a(name) }, || event(manual != 0, initial != 0), is_event)
}

unsafe extern "win64" fn CreateEventExW(_attributes: usize, name: *const u16, flags: u32, _access: u32) -> usize {
    let (manual, initial) = (flags & CREATE_EVENT_MANUAL_RESET != 0, flags & CREATE_EVENT_INITIAL_SET != 0);
    // SAFETY: as above.
    create(unsafe { name_w(name) }, || event(manual, initial), is_event)
}

unsafe extern "win64" fn CreateEventExA(
    _attributes: usize,
    name: *const std::ffi::c_char,
    flags: u32,
    _access: u32,
) -> usize {
    let (manual, initial) = (flags & CREATE_EVENT_MANUAL_RESET != 0, flags & CREATE_EVENT_INITIAL_SET != 0);
    // SAFETY: as above.
    create(unsafe { name_a(name) }, || event(manual, initial), is_event)
}

unsafe extern "win64" fn OpenEventW(_access: u32, _inherit: i32, name: *const u16) -> usize {
    // SAFETY: as above.
    open(unsafe { name_w(name) }, is_event)
}

unsafe extern "win64" fn OpenEventA(_access: u32, _inherit: i32, name: *const std::ffi::c_char) -> usize {
    // SAFETY: as above.
    open(unsafe { name_a(name) }, is_event)
}

fn with_event(handle: usize, on: bool) -> i32 {
    match object(handle).as_deref() {
        Some(Object::Event(e)) => {
            set_event(e, on);
            1
        }
        _ => fail(error::INVALID_HANDLE, 0),
    }
}

unsafe extern "win64" fn SetEvent(handle: usize) -> i32 {
    with_event(handle, true)
}

unsafe extern "win64" fn ResetEvent(handle: usize) -> i32 {
    with_event(handle, false)
}

/// `PulseEvent`: wakes whoever waits now. Here the event is set and, once
/// the waiters had the lock, reset: a waiter that was asleep sees it.
unsafe extern "win64" fn PulseEvent(handle: usize) -> i32 {
    let Some(o) = object(handle) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    let Object::Event(e) = &*o else {
        return fail(error::INVALID_HANDLE, 0);
    };
    set_event(e, true);
    std::thread::yield_now();
    set_event(e, false);
    1
}

// --- semaphores -------------------------------------------------------------------

fn is_semaphore(o: &Object) -> bool {
    matches!(o, Object::Semaphore(_))
}

fn semaphore(initial: i32, maximum: i32) -> Option<Object> {
    (maximum > 0 && (0..=maximum).contains(&initial))
        .then(|| Object::Semaphore(Semaphore { count: AtomicI32::new(initial), maximum }))
}

unsafe extern "win64" fn CreateSemaphoreW(_attributes: usize, initial: i32, maximum: i32, name: *const u16) -> usize {
    let Some(made) = semaphore(initial, maximum) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    // SAFETY: the title's name.
    create(unsafe { name_w(name) }, || made, is_semaphore)
}

unsafe extern "win64" fn CreateSemaphoreA(
    _attributes: usize,
    initial: i32,
    maximum: i32,
    name: *const std::ffi::c_char,
) -> usize {
    let Some(made) = semaphore(initial, maximum) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    // SAFETY: as above.
    create(unsafe { name_a(name) }, || made, is_semaphore)
}

unsafe extern "win64" fn CreateSemaphoreExW(
    attributes: usize,
    initial: i32,
    maximum: i32,
    name: *const u16,
    _flags: u32,
    _access: u32,
) -> usize {
    // SAFETY: as above.
    unsafe { CreateSemaphoreW(attributes, initial, maximum, name) }
}

unsafe extern "win64" fn OpenSemaphoreW(_access: u32, _inherit: i32, name: *const u16) -> usize {
    // SAFETY: as above.
    open(unsafe { name_w(name) }, is_semaphore)
}

unsafe extern "win64" fn ReleaseSemaphore(handle: usize, count: i32, previous: *mut i32) -> i32 {
    let Some(o) = object(handle) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    let Object::Semaphore(s) = &*o else {
        return fail(error::INVALID_HANDLE, 0);
    };
    if count <= 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let before = changed(key(s), || {
        let now = s.count.load(Ordering::Relaxed);
        if count > s.maximum - now {
            return None;
        }
        s.count.store(now + count, Ordering::Relaxed);
        Some(now)
    });
    let Some(before) = before else {
        return fail(error::TOO_MANY_POSTS, 0);
    };
    if !previous.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *previous = before };
    }
    1
}

// --- mutexes ----------------------------------------------------------------------

const CREATE_MUTEX_INITIAL_OWNER: u32 = 1;

fn is_mutex(o: &Object) -> bool {
    matches!(o, Object::Mutex(_))
}

fn mutant(owned: bool) -> Object {
    let me = if owned { current_thread_id() } else { 0 };
    Object::Mutex(Mutant {
        owner: AtomicU32::new(me),
        recursion: AtomicU32::new(u32::from(owned)),
        abandoned: AtomicBool::new(false),
    })
}

/// A new mutex's handle; one made owned is listed as held by its creator.
fn new_mutex(name: Option<String>, owned: bool) -> usize {
    let handle = create(name, || mutant(owned), is_mutex);
    if owned
        && let Some(o) = object(handle)
        && let Object::Mutex(m) = &*o
        && m.owner.load(Ordering::Relaxed) == current_thread_id()
    {
        hold(&current_state(), &o);
    }
    handle
}

unsafe extern "win64" fn CreateMutexW(_attributes: usize, owned: i32, name: *const u16) -> usize {
    // SAFETY: the title's name. (An existing mutex is not taken.)
    new_mutex(unsafe { name_w(name) }, owned != 0)
}

unsafe extern "win64" fn CreateMutexA(_attributes: usize, owned: i32, name: *const std::ffi::c_char) -> usize {
    // SAFETY: as above.
    new_mutex(unsafe { name_a(name) }, owned != 0)
}

unsafe extern "win64" fn CreateMutexExW(_attributes: usize, name: *const u16, flags: u32, _access: u32) -> usize {
    // SAFETY: as above.
    new_mutex(unsafe { name_w(name) }, flags & CREATE_MUTEX_INITIAL_OWNER != 0)
}

unsafe extern "win64" fn OpenMutexW(_access: u32, _inherit: i32, name: *const u16) -> usize {
    // SAFETY: as above.
    open(unsafe { name_w(name) }, is_mutex)
}

unsafe extern "win64" fn ReleaseMutex(handle: usize) -> i32 {
    let Some(o) = object(handle) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    let Object::Mutex(m) = &*o else {
        return fail(error::INVALID_HANDLE, 0);
    };
    let me = current_state();
    let released = changed(key(m), || {
        if m.owner.load(Ordering::Relaxed) != me.id {
            return false;
        }
        if m.recursion.fetch_sub(1, Ordering::Relaxed) == 1 {
            m.owner.store(0, Ordering::Relaxed);
            let mut held = me.mutexes.lock().unwrap_or_else(|e| e.into_inner());
            held.retain(|w| !std::ptr::eq(w.as_ptr(), Arc::as_ptr(&o)));
        }
        true
    });
    if released { 1 } else { fail(error::NOT_OWNER, 0) }
}

// --- handles ----------------------------------------------------------------------

unsafe extern "win64" fn CloseHandle(handle: usize) -> i32 {
    if close_handle(handle) { 1 } else { fail(error::INVALID_HANDLE, 0) }
}

const DUPLICATE_CLOSE_SOURCE: u32 = 1;

unsafe extern "win64" fn DuplicateHandle(
    source_process: usize,
    source: usize,
    target_process: usize,
    target: *mut usize,
    _access: u32,
    _inherit: i32,
    options: u32,
) -> i32 {
    if source_process != CURRENT_PROCESS || target_process != CURRENT_PROCESS {
        return fail(error::ACCESS_DENIED, 0);
    }
    let duplicate = if source == CURRENT_PROCESS { Some(Arc::new(Object::Process)) } else { object(source) };
    let Some(duplicate) = duplicate else {
        return fail(error::INVALID_HANDLE, 0);
    };
    if options & DUPLICATE_CLOSE_SOURCE != 0 {
        close_handle(source);
    }
    if !target.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *target = new_handle(duplicate) };
    }
    1
}

unsafe extern "win64" fn GetHandleInformation(handle: usize, flags: *mut u32) -> i32 {
    if object(handle).is_none() && handle != CURRENT_PROCESS {
        return fail(error::INVALID_HANDLE, 0);
    }
    if !flags.is_null() {
        // SAFETY: the caller's out parameter.
        unsafe { *flags = 0 };
    }
    1
}

unsafe extern "win64" fn SetHandleInformation(handle: usize, _mask: u32, _flags: u32) -> i32 {
    if object(handle).is_some() { 1 } else { fail(error::INVALID_HANDLE, 0) }
}

unsafe extern "win64" fn CompareObjectHandles(first: usize, second: usize) -> i32 {
    match (object(first), object(second)) {
        (Some(a), Some(b)) => i32::from(Arc::ptr_eq(&a, &b)),
        _ => 0,
    }
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: WaitForSingleObject, WaitForSingleObjectEx, WaitForMultipleObjects, WaitForMultipleObjectsEx,
        SignalObjectAndWait, CreateEventW, CreateEventA, CreateEventExW, CreateEventExA, OpenEventW, OpenEventA,
        SetEvent, ResetEvent, PulseEvent, CreateSemaphoreW, CreateSemaphoreA, CreateSemaphoreExW, OpenSemaphoreW,
        ReleaseSemaphore, CreateMutexW, CreateMutexA, CreateMutexExW, OpenMutexW, ReleaseMutex, CloseHandle,
        DuplicateHandle, GetHandleInformation, SetHandleInformation, CompareObjectHandles, QueueUserAPC,
        QueueUserAPC2);
}
