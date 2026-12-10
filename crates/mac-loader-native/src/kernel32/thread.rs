//! Threads: `CreateThread` (with `CREATE_SUSPENDED`), `ExitThread`, exit
//! codes, priorities and the rest of a thread's settings, sleeping, TLS
//! (`TlsAlloc`, over [`crate::teb`]) and FLS (`FlsAlloc`, with the
//! callbacks run when a thread ends).
//!
//! A title thread's code runs inside [`run_guarded`], which saves where it
//! was called from: `ExitThread` goes straight back there, past the title's
//! frames, as Windows ends a thread without unwinding it.
//!
//! Priorities reach the host: on macOS as quality-of-service classes, which
//! decide whether a thread runs on the performance or the efficiency cores
//! (a normal thread stays on the performance cores, an idle one goes to the
//! efficiency cores), on Linux as nice values. macOS lets a thread set only
//! its own class, so each thread applies its priority itself: when it
//! starts, when it is the one changed, and otherwise at its next wait or
//! sleep. A thread raised by another one (`SetThreadPriority` on its
//! handle, which `OpenThread` gives by id) is raised at once on macOS: the
//! raise is a QoS override, which the thread ends itself once it has set
//! its own class again ([`raise`]); a thread lowered from outside lowers
//! itself at its next wait.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};

use super::object::{Apc, WAIT_IO_COMPLETION, changed, key};
use super::{CURRENT_THREAD, Object, Table, error, fail, new_handle, object};
use crate::crt::exports;
use crate::teb;

/// `STILL_ACTIVE`: the exit code of a thread that runs.
pub(crate) const STILL_ACTIVE: u32 = 259;
const CREATE_SUSPENDED: u32 = 0x4;

/// A thread, as its handles see it.
pub(crate) struct ThreadState {
    pub(crate) id: u32,
    exit_code: AtomicU32,
    /// Set (under the wait lock) when the thread has ended.
    pub(crate) done: AtomicBool,
    suspended: Mutex<u32>,
    resumed: Condvar,
    /// The Windows priority (`THREAD_PRIORITY_*`).
    priority: AtomicI32,
    /// `THREAD_MODE_BACKGROUND_BEGIN` is in force.
    background: AtomicBool,
    affinity: AtomicUsize,
    description: Mutex<Vec<u16>>,
    /// Wakes the thread from a wait (used with the wait lock only).
    pub(crate) wake: Condvar,
    /// Its queued APCs (taken under the wait lock, then this).
    pub(crate) apcs: Mutex<VecDeque<Apc>>,
    /// The mutexes it owns (changed under the wait lock, then this), to
    /// abandon if it ends holding them.
    pub(crate) mutexes: Mutex<Vec<Weak<Object>>>,
    /// The class it last gave the host itself (a [`HostPriority`] as a number; `u8::MAX`: none yet), which a
    /// thread raising it from outside compares with ([`raise`]).
    applied: AtomicU8,
    /// macOS: the thread itself, and the QoS overrides other threads started on it ([`raise`]).
    #[cfg(target_os = "macos")]
    host: Mutex<HostThread>,
    /// macOS: `host` holds an override (looked at, unlocked, at each wait).
    #[cfg(target_os = "macos")]
    overridden: AtomicBool,
}

/// A thread as macOS knows it, for overrides from other threads ([`raise`]).
#[cfg(target_os = "macos")]
#[derive(Default)]
struct HostThread {
    /// Its `pthread_t`, set on the thread itself; 0 before, and once it has ended (cleared before macOS frees the
    /// `pthread_t`, under this lock, so an override is never started on a thread that is gone).
    pthread: usize,
    /// The overrides started on it (`pthread_override_t`), ended by the thread once it has set its own class.
    overrides: Vec<usize>,
}

impl ThreadState {
    fn new(id: u32, suspended: u32) -> ThreadState {
        ThreadState {
            id,
            exit_code: AtomicU32::new(STILL_ACTIVE),
            done: AtomicBool::new(false),
            suspended: Mutex::new(suspended),
            resumed: Condvar::new(),
            priority: AtomicI32::new(0),
            background: AtomicBool::new(false),
            affinity: AtomicUsize::new(super::system::process_affinity()),
            description: Mutex::new(Vec::new()),
            wake: Condvar::new(),
            apcs: Mutex::new(VecDeque::new()),
            mutexes: Mutex::new(Vec::new()),
            applied: AtomicU8::new(u8::MAX),
            #[cfg(target_os = "macos")]
            host: Mutex::new(HostThread::default()),
            #[cfg(target_os = "macos")]
            overridden: AtomicBool::new(false),
        }
    }

    fn finish(&self, code: u32) {
        super::object::abandon_mutexes(self);
        changed(key(self), || {
            self.exit_code.store(code, Ordering::Relaxed);
            self.done.store(true, Ordering::Relaxed);
        });
    }
}

thread_local! {
    /// The calling thread's object, made when first asked for.
    static CURRENT: RefCell<Option<Arc<Object>>> = const { RefCell::new(None) };
    /// Where `ExitThread` returns to: the stack pointer `call_guarded` saved.
    static GUARD: Cell<usize> = const { Cell::new(0) };
    /// The priority this thread last gave the host (`i32::MIN`: none yet).
    static APPLIED: Cell<i32> = const { Cell::new(i32::MIN) };
    /// Clears the thread's `pthread_t` from its state as it ends, ending what overrides are left ([`raise`]).
    #[cfg(target_os = "macos")]
    static HOST_GUARD: RefCell<Option<raise::Guard>> = const { RefCell::new(None) };
}

/// Every thread with an object, by id, for `OpenThread`: title threads from their start, the others from the first
/// time they were asked for their own (`GetCurrentThread`, a wait). Entries whose object has gone are dropped as the
/// map grows ([`register`]).
static BY_ID: Mutex<BTreeMap<u32, Weak<Object>>> = Mutex::new(BTreeMap::new());

/// The size of [`BY_ID`] after which its gone entries are dropped next.
static PRUNE_AT: AtomicUsize = AtomicUsize::new(64);

fn register(id: u32, object: &Arc<Object>) {
    let mut by_id = BY_ID.lock().unwrap_or_else(|e| e.into_inner());
    by_id.insert(id, Arc::downgrade(object));
    if by_id.len() > PRUNE_AT.load(Ordering::Relaxed) {
        by_id.retain(|_, o| o.strong_count() > 0);
        PRUNE_AT.store((by_id.len() * 2).max(64), Ordering::Relaxed);
    }
}

/// Records the calling thread as macOS knows it in `state` (its own), for overrides from other threads.
fn adopt_host(state: &Arc<ThreadState>) {
    #[cfg(target_os = "macos")]
    raise::adopt(state);
    #[cfg(not(target_os = "macos"))]
    let _ = state;
}

/// The calling thread's id (`GetCurrentThreadId`).
pub(crate) fn current_thread_id() -> u32 {
    teb::thread_id() as u32
}

/// The calling thread's object (what `GetCurrentThread()` refers to).
pub(crate) fn current_object() -> Option<Arc<Object>> {
    Some(CURRENT.with(|c| {
        c.borrow_mut()
            .get_or_insert_with(|| {
                let id = current_thread_id();
                let state = Arc::new(ThreadState::new(id, 0));
                adopt_host(&state);
                let object = Arc::new(Object::Thread(state));
                register(id, &object);
                object
            })
            .clone()
    }))
}

pub(crate) fn current_state() -> Arc<ThreadState> {
    match current_object().as_deref() {
        Some(Object::Thread(t)) => t.clone(),
        _ => unreachable!("a thread's own object is a thread"),
    }
}

/// The thread a handle refers to; sets `ERROR_INVALID_HANDLE` if none.
fn thread(handle: usize) -> Option<Arc<ThreadState>> {
    match object(handle).as_deref() {
        Some(Object::Thread(t)) => Some(t.clone()),
        _ => fail(error::INVALID_HANDLE, None),
    }
}

// --- the guarded call ------------------------------------------------------------

/// Calls the title's `start(parameter)` (Windows x64 convention) after
/// saving the callee-saved registers and writing the stack pointer to
/// `slot`; [`leave_guarded`] with that pointer returns from here.
#[unsafe(naked)]
unsafe extern "sysv64" fn call_guarded(start: usize, parameter: usize, slot: *mut usize) -> u32 {
    core::arch::naked_asm!(
        "push rbp",
        "push rbx",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        // 32 bytes of home space for the callee, and 16-byte alignment.
        "sub rsp, 40",
        "mov [rdx], rsp",
        "mov rcx, rsi",
        "call rdi",
        "add rsp, 40",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbx",
        "pop rbp",
        "ret",
    )
}

/// Returns `code` from the [`call_guarded`] that saved `saved_rsp`,
/// dropping every frame above it.
#[unsafe(naked)]
unsafe extern "sysv64" fn leave_guarded(saved_rsp: usize, code: u32) -> ! {
    core::arch::naked_asm!(
        "mov rsp, rdi",
        "mov eax, esi",
        "add rsp, 40",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbx",
        "pop rbp",
        "ret",
    )
}

/// Runs the title's thread function `start(parameter)` on the calling
/// thread, so that `ExitThread` can end it; then the thread's FLS
/// callbacks. Returns the thread's exit code.
///
/// # Safety
/// `start` is the title's code; the thread has its TEB.
pub(crate) unsafe fn run_guarded(start: usize, parameter: usize) -> u32 {
    let mut slot = 0usize;
    let slot_at = &raw mut slot;
    let outer = GUARD.with(Cell::get);
    // The slot is written before the title's code runs, and read by
    // `ExitThread` on this thread only.
    GUARD.with(|g| g.set(slot_at as usize));
    // SAFETY: the caller's.
    let code = unsafe { call_guarded(start, parameter, slot_at) };
    GUARD.with(|g| g.set(outer));
    fls_detach();
    current_state().exit_code.store(code, Ordering::Relaxed);
    code
}

unsafe extern "win64" fn ExitThread(code: u32) -> ! {
    let slot = GUARD.with(Cell::get);
    if slot == 0 {
        eprintln!("mac-loader-native: ExitThread({code}) on a thread the title did not start");
        std::process::abort();
    }
    // SAFETY: the slot `run_guarded` gave this thread, still on its stack.
    unsafe { leave_guarded(*(slot as *const usize), code) }
}

/// Ends the calling title thread with `code` (`_endthreadex`).
pub(crate) fn exit_thread(code: u32) -> ! {
    // SAFETY: as ExitThread.
    unsafe { ExitThread(code) }
}

// --- CreateThread ----------------------------------------------------------------

/// Starts a title thread running `start(parameter)` (`CreateThread`,
/// `_beginthreadex`): its handle and id. With `close_at_exit` the handle
/// closes itself when the thread ends (`_beginthread`).
pub(crate) fn create_thread(
    stack_size: usize,
    start: usize,
    parameter: usize,
    flags: u32,
    close_at_exit: bool,
) -> Option<(usize, u32)> {
    let id = teb::new_thread_id();
    let state = Arc::new(ThreadState::new(id as u32, u32::from(flags & CREATE_SUSPENDED != 0)));
    let object = Arc::new(Object::Thread(state.clone()));
    register(id as u32, &object);
    let handle = new_handle(object.clone());
    // A reserve (STACK_SIZE_PARAM_IS_A_RESERVATION) or a commit: either is
    // a size, and at least the 1 MiB Windows gives by default (our own code
    // runs on it too).
    let stack = stack_size.max(1 << 20).next_multiple_of(crate::vm::GRANULARITY);
    let own = object.clone();
    let spawned = std::thread::Builder::new().name(format!("title {id:#x}")).stack_size(stack).spawn(move || {
        teb::adopt_thread_id(id);
        adopt_host(&state);
        CURRENT.with(|c| *c.borrow_mut() = Some(own));
        {
            let mut count = state.suspended.lock().unwrap_or_else(|e| e.into_inner());
            while *count > 0 {
                count = state.resumed.wait(count).unwrap_or_else(|e| e.into_inner());
            }
        }
        settle_priority();
        // SAFETY: the TEB lives while the thread runs the title's code;
        // `start` is the title's (its promise to CreateThread).
        let code = unsafe {
            let teb = teb::attach().expect("no memory for a title thread's TEB");
            teb::run_tls_callbacks(teb::DLL_THREAD_ATTACH);
            let code = run_guarded(start, parameter);
            teb::run_tls_callbacks(teb::DLL_THREAD_DETACH);
            drop(teb);
            code
        };
        state.finish(code);
        CURRENT.with(|c| c.borrow_mut().take());
        if close_at_exit {
            super::close_handle(handle);
        }
    });
    match spawned {
        Ok(_) => Some((handle, id as u32)),
        Err(_) => {
            super::close_handle(handle);
            None
        }
    }
}

unsafe extern "win64" fn CreateThread(
    _attributes: usize,
    stack_size: usize,
    start: usize,
    parameter: usize,
    flags: u32,
    id_out: *mut u32,
) -> usize {
    match create_thread(stack_size, start, parameter, flags, false) {
        Some((handle, id)) => {
            if !id_out.is_null() {
                // SAFETY: the caller's out parameter.
                unsafe { *id_out = id };
            }
            handle
        }
        None => fail(error::NOT_ENOUGH_MEMORY, 0),
    }
}

unsafe extern "win64" fn CreateRemoteThread(
    process: usize,
    attributes: usize,
    stack_size: usize,
    start: usize,
    parameter: usize,
    flags: u32,
    id_out: *mut u32,
) -> usize {
    if process != super::CURRENT_PROCESS {
        return fail(error::ACCESS_DENIED, 0);
    }
    // SAFETY: as CreateThread.
    unsafe { CreateThread(attributes, stack_size, start, parameter, flags, id_out) }
}

unsafe extern "win64" fn ResumeThread(handle: usize) -> u32 {
    let Some(t) = thread(handle) else {
        return u32::MAX;
    };
    let mut count = t.suspended.lock().unwrap_or_else(|e| e.into_inner());
    let before = *count;
    if *count > 0 {
        *count -= 1;
        if *count == 0 {
            t.resumed.notify_all();
        }
    }
    before
}

/// A thread that started already cannot be stopped from outside on POSIX:
/// its count goes up, and it runs on.
unsafe extern "win64" fn SuspendThread(handle: usize) -> u32 {
    let Some(t) = thread(handle) else {
        return u32::MAX;
    };
    let mut count = t.suspended.lock().unwrap_or_else(|e| e.into_inner());
    let before = *count;
    *count += 1;
    tracing::warn!("SuspendThread({:#x}): a running thread is not suspended", t.id);
    before
}

unsafe extern "win64" fn TerminateThread(_handle: usize, _code: u32) -> i32 {
    fail(error::ACCESS_DENIED, 0)
}

unsafe extern "win64" fn GetExitCodeThread(handle: usize, code: *mut u32) -> i32 {
    let Some(t) = thread(handle) else { return 0 };
    // SAFETY: the caller's out parameter.
    unsafe { *code = t.exit_code.load(Ordering::Relaxed) };
    1
}

unsafe extern "win64" fn GetCurrentThread() -> usize {
    CURRENT_THREAD
}

unsafe extern "win64" fn GetCurrentThreadId() -> u32 {
    current_thread_id()
}

/// A new handle to the thread with the id (any access asked for is given); `ERROR_INVALID_PARAMETER` if no thread
/// has it.
unsafe extern "win64" fn OpenThread(_access: u32, _inherit: i32, id: u32) -> usize {
    if id == current_thread_id() {
        return current_object().map_or(0, new_handle);
    }
    let found = BY_ID.lock().unwrap_or_else(|e| e.into_inner()).get(&id).and_then(Weak::upgrade);
    match found {
        Some(object) => new_handle(object),
        None => fail(error::INVALID_PARAMETER, 0),
    }
}

unsafe extern "win64" fn GetThreadId(handle: usize) -> u32 {
    thread(handle).map_or(0, |t| t.id)
}

unsafe extern "win64" fn GetProcessIdOfThread(handle: usize) -> u32 {
    thread(handle).map_or(0, |_| std::process::id())
}

// --- settings -------------------------------------------------------------------

const THREAD_PRIORITY_IDLE: i32 = -15;
const THREAD_PRIORITY_LOWEST: i32 = -2;
const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
const THREAD_PRIORITY_HIGHEST: i32 = 2;
const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
const THREAD_MODE_BACKGROUND_BEGIN: i32 = 0x1_0000;
const THREAD_MODE_BACKGROUND_END: i32 = 0x2_0000;

/// What the host is asked for, for a Windows priority (or background mode); the most urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum HostPriority {
    /// macOS `QOS_CLASS_USER_INTERACTIVE`: the performance cores, first.
    Interactive,
    /// `QOS_CLASS_USER_INITIATED`: the performance cores (a normal thread).
    Initiated,
    /// `QOS_CLASS_UTILITY`: either kind of core.
    Utility,
    /// `QOS_CLASS_BACKGROUND`: the efficiency cores.
    Background,
}

pub(crate) fn host_priority(priority: i32, background: bool) -> HostPriority {
    match priority {
        _ if background => HostPriority::Background,
        THREAD_PRIORITY_HIGHEST.. => HostPriority::Interactive,
        0.. => HostPriority::Initiated,
        THREAD_PRIORITY_BELOW_NORMAL => HostPriority::Utility,
        _ => HostPriority::Background,
    }
}

/// Gives the calling thread's priority to the host.
fn apply_host_priority(p: HostPriority) {
    #[cfg(target_os = "macos")]
    {
        use libc::qos_class_t::*;
        let class = match p {
            HostPriority::Interactive => QOS_CLASS_USER_INTERACTIVE,
            HostPriority::Initiated => QOS_CLASS_USER_INITIATED,
            HostPriority::Utility => QOS_CLASS_UTILITY,
            HostPriority::Background => QOS_CLASS_BACKGROUND,
        };
        // SAFETY: sets the calling thread's own class.
        unsafe { libc::pthread_set_qos_class_self_np(class, 0) };
    }
    #[cfg(target_os = "linux")]
    {
        // Nice values; raising a thread above normal needs privileges, so
        // a refusal is ignored.
        let nice = match p {
            HostPriority::Interactive => -5,
            HostPriority::Initiated => 0,
            HostPriority::Utility => 5,
            HostPriority::Background => 15,
        };
        // SAFETY: the calling thread's own id and nice value.
        unsafe {
            let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
            libc::setpriority(libc::PRIO_PROCESS, tid, nice);
        }
    }
}

/// Applies the calling thread's Windows priority to the host if it changed
/// since it last did: at its start, and at each wait and sleep.
/// Runs one of our own service threads (the timer service, the thread
/// pool's waits) at the priority of the title's most urgent threads: on a
/// Mac, QoS user-interactive, on the performance cores, whose timers macOS
/// gives the least slack (it lets low-QoS threads' timers drift, to batch
/// wake-ups and save power), so the title's timers and waits fire on time.
pub(crate) fn service_thread_priority() {
    current_state().priority.store(THREAD_PRIORITY_HIGHEST, Ordering::Relaxed);
    settle_priority();
}

pub(crate) fn settle_priority() {
    let state = current_state();
    let priority = state.priority.load(Ordering::Relaxed);
    let background = state.background.load(Ordering::Relaxed);
    let wanted = if background { THREAD_MODE_BACKGROUND_BEGIN } else { priority };
    if APPLIED.with(Cell::get) != wanted {
        APPLIED.with(|a| a.set(wanted));
        let host = host_priority(priority, background);
        apply_host_priority(host);
        state.applied.store(host as u8, Ordering::Relaxed);
    }
    // Its own class is set: overrides other threads started on it end ([`raise`]).
    #[cfg(target_os = "macos")]
    if state.overridden.load(Ordering::Relaxed) {
        raise::end_all(&state);
    }
}

unsafe extern "win64" fn SetThreadPriority(handle: usize, priority: i32) -> i32 {
    let Some(t) = thread(handle) else { return 0 };
    let mine = t.id == current_thread_id();
    match priority {
        THREAD_MODE_BACKGROUND_BEGIN | THREAD_MODE_BACKGROUND_END => {
            // Only a thread itself may enter or leave background mode.
            if !mine {
                return fail(error::INVALID_PARAMETER, 0);
            }
            t.background.store(priority == THREAD_MODE_BACKGROUND_BEGIN, Ordering::Relaxed);
        }
        THREAD_PRIORITY_IDLE
        | THREAD_PRIORITY_LOWEST..=THREAD_PRIORITY_HIGHEST
        | THREAD_PRIORITY_TIME_CRITICAL => t.priority.store(priority, Ordering::Relaxed),
        _ => return fail(error::INVALID_PARAMETER, 0),
    }
    if mine {
        settle_priority();
    } else {
        raise::from_outside(&t);
    }
    1
}

/// Raising a thread from another one. macOS lets a thread set only its own class, so a thread changed from outside
/// takes its new priority at its next wait or sleep, which a busy one (a pipeline worker in a compile) may not reach
/// for a while. A raise is needed sooner: a title thread waits on what the raised thread does (`raise_maker` in the
/// pipelines). macOS has an override for that, `pthread_override_qos_class_start_np`: the target runs at the higher
/// class at once until the override ends, which the target does itself once it has set its own class again
/// ([`settle_priority`]). A lowering waits for the thread's next wait, as before.
mod raise {
    use super::ThreadState;
    #[cfg(target_os = "macos")]
    use super::{HOST_GUARD, HostPriority, host_priority};
    #[cfg(target_os = "macos")]
    use std::sync::{Arc, atomic::Ordering};

    #[cfg(target_os = "macos")]
    unsafe extern "C" {
        fn pthread_override_qos_class_start_np(
            thread: libc::pthread_t,
            class: libc::qos_class_t,
            relative_priority: i32,
        ) -> *mut libc::c_void;
        fn pthread_override_qos_class_end_np(over: *mut libc::c_void) -> i32;
    }

    /// Ends the thread's overrides as it ends, before macOS frees its `pthread_t`.
    #[cfg(target_os = "macos")]
    pub(super) struct Guard(Arc<ThreadState>);

    #[cfg(target_os = "macos")]
    impl Drop for Guard {
        fn drop(&mut self) {
            let mut host = self.0.host.lock().unwrap_or_else(|e| e.into_inner());
            host.pthread = 0;
            end(&mut host.overrides);
            self.0.overridden.store(false, Ordering::Relaxed);
        }
    }

    #[cfg(target_os = "macos")]
    fn end(overrides: &mut Vec<usize>) {
        for over in overrides.drain(..) {
            // SAFETY: an override `from_outside` started, ended once.
            unsafe { pthread_override_qos_class_end_np(over as *mut libc::c_void) };
        }
    }

    /// Records the calling thread (its `pthread_t`) in its own state.
    #[cfg(target_os = "macos")]
    pub(super) fn adopt(state: &Arc<ThreadState>) {
        // SAFETY: the calling thread's own handle.
        state.host.lock().unwrap_or_else(|e| e.into_inner()).pthread = unsafe { libc::pthread_self() } as usize;
        // During a thread's own end its locals may be gone already: it then keeps no guard, and is never raised
        // from outside after.
        let kept = HOST_GUARD.try_with(|g| *g.borrow_mut() = Some(Guard(state.clone())));
        if kept.is_err() {
            state.host.lock().unwrap_or_else(|e| e.into_inner()).pthread = 0;
        }
    }

    /// On the thread itself, its class set: the overrides others started on it end.
    #[cfg(target_os = "macos")]
    pub(super) fn end_all(state: &ThreadState) {
        let mut host = state.host.lock().unwrap_or_else(|e| e.into_inner());
        state.overridden.store(false, Ordering::Relaxed);
        end(&mut host.overrides);
    }

    /// `t`'s priority was changed by another thread: on macOS a raise above the class `t` gave itself is an
    /// override at once.
    pub(super) fn from_outside(t: &ThreadState) {
        #[cfg(target_os = "macos")]
        {
            let wanted = host_priority(t.priority.load(Ordering::Relaxed), t.background.load(Ordering::Relaxed));
            let applied = t.applied.load(Ordering::Relaxed);
            if applied == u8::MAX || wanted as u8 >= applied {
                return;
            }
            let class = match wanted {
                HostPriority::Interactive => libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE,
                HostPriority::Initiated => libc::qos_class_t::QOS_CLASS_USER_INITIATED,
                HostPriority::Utility => libc::qos_class_t::QOS_CLASS_UTILITY,
                HostPriority::Background => return,
            };
            let mut host = t.host.lock().unwrap_or_else(|e| e.into_inner());
            if host.pthread == 0 {
                return;
            }
            // SAFETY: the thread's own `pthread_t`, which it clears under this lock before it is freed.
            let over = unsafe { pthread_override_qos_class_start_np(host.pthread as libc::pthread_t, class, 0) };
            if !over.is_null() {
                host.overrides.push(over as usize);
                t.overridden.store(true, Ordering::Relaxed);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = t;
    }

    /// The overrides started on `t` and not ended yet (0 off macOS).
    #[cfg(test)]
    pub(crate) fn held(t: &ThreadState) -> usize {
        #[cfg(target_os = "macos")]
        let held = t.host.lock().unwrap_or_else(|e| e.into_inner()).overrides.len();
        #[cfg(not(target_os = "macos"))]
        let held = {
            let _ = t;
            0
        };
        held
    }
}

/// The QoS overrides started on the thread behind `handle` and not ended yet (always 0 off macOS).
#[cfg(test)]
pub(crate) fn overrides_held(handle: usize) -> usize {
    thread(handle).map_or(0, |t| raise::held(&t))
}

unsafe extern "win64" fn GetThreadPriority(handle: usize) -> i32 {
    // THREAD_PRIORITY_ERROR_RETURN for a bad handle.
    thread(handle).map_or(i32::MAX, |t| t.priority.load(Ordering::Relaxed))
}

unsafe extern "win64" fn SetThreadPriorityBoost(handle: usize, _disable: i32) -> i32 {
    i32::from(thread(handle).is_some())
}

unsafe extern "win64" fn GetThreadPriorityBoost(handle: usize, disabled: *mut i32) -> i32 {
    if thread(handle).is_none() {
        return 0;
    }
    // SAFETY: the caller's out parameter.
    unsafe { *disabled = 0 };
    1
}

/// The mask is kept, not applied: macOS has no thread affinity.
unsafe extern "win64" fn SetThreadAffinityMask(handle: usize, mask: usize) -> usize {
    let Some(t) = thread(handle) else { return 0 };
    if mask & super::system::process_affinity() == 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    t.affinity.swap(mask, Ordering::Relaxed)
}

unsafe extern "win64" fn SetThreadIdealProcessor(handle: usize, processor: u32) -> u32 {
    if thread(handle).is_none() {
        return u32::MAX;
    }
    // Every thread's ideal processor stays 0 (MAXIMUM_PROCESSORS, 64,
    // only asks for it).
    let _ = processor;
    0
}

unsafe extern "win64" fn SetThreadIdealProcessorEx(handle: usize, _ideal: usize, previous: *mut u32) -> i32 {
    if thread(handle).is_none() {
        return 0;
    }
    if !previous.is_null() {
        // SAFETY: the caller's PROCESSOR_NUMBER (group, number, reserved).
        unsafe { previous.write(0) };
    }
    1
}

unsafe extern "win64" fn SetThreadGroupAffinity(handle: usize, _affinity: usize, previous: *mut usize) -> i32 {
    let Some(t) = thread(handle) else { return 0 };
    if !previous.is_null() {
        // SAFETY: the caller's GROUP_AFFINITY (mask, group, reserved).
        unsafe {
            previous.write(t.affinity.load(Ordering::Relaxed));
            previous.add(1).write(0);
        }
    }
    1
}

unsafe extern "win64" fn GetThreadGroupAffinity(handle: usize, affinity: *mut usize) -> i32 {
    let Some(t) = thread(handle) else { return 0 };
    // SAFETY: as above.
    unsafe {
        affinity.write(t.affinity.load(Ordering::Relaxed));
        affinity.add(1).write(0);
    }
    1
}

/// `SetThreadDescription`: kept, and given to the host thread as its name
/// when it is the calling thread (debuggers and crash logs show it).
unsafe extern "win64" fn SetThreadDescription(handle: usize, description: *const u16) -> i32 {
    let Some(t) = thread(handle) else {
        return 0x8007_0006u32 as i32;
    }; // E_HANDLE
    // SAFETY: the title's string.
    let text = if description.is_null() { Vec::new() } else { unsafe { crate::crt::units(description) }.to_vec() };
    if t.id == current_thread_id() {
        set_host_name(&String::from_utf16_lossy(&text));
    }
    *t.description.lock().unwrap_or_else(|e| e.into_inner()) = text;
    0 // S_OK
}

fn set_host_name(name: &str) {
    let Ok(name) = std::ffi::CString::new(name.chars().take(15).collect::<String>()) else {
        return;
    };
    // SAFETY: a NUL-terminated name for the calling thread.
    unsafe {
        #[cfg(target_os = "linux")]
        libc::pthread_setname_np(libc::pthread_self(), name.as_ptr());
        #[cfg(target_os = "macos")]
        libc::pthread_setname_np(name.as_ptr());
    }
}

unsafe extern "win64" fn GetThreadDescription(handle: usize, description: *mut *mut u16) -> i32 {
    let Some(t) = thread(handle) else {
        return 0x8007_0006u32 as i32;
    };
    let text = t.description.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // LocalFree releases it.
    let copy = super::memory::local_copy(&text);
    // SAFETY: the caller's out parameter.
    unsafe { *description = copy };
    if copy.is_null() { 0x8007_000Eu32 as i32 } else { 0 } // E_OUTOFMEMORY
}

unsafe extern "win64" fn SetThreadStackGuarantee(size: *mut u32) -> i32 {
    // The signal handlers run on their own stack: nothing to reserve.
    if !size.is_null() {
        // SAFETY: the caller's in/out parameter.
        unsafe { *size = 0 };
    }
    1
}

unsafe extern "win64" fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize) {
    let teb = teb::current();
    let (base, limit) = if teb != 0 {
        // SAFETY: the calling thread's TEB.
        unsafe {
            (*((teb + teb::offsets::STACK_BASE) as *const usize), *((teb + teb::offsets::STACK_LIMIT) as *const usize))
        }
    } else {
        teb::stack_bounds()
    };
    // SAFETY: the caller's out parameters.
    unsafe {
        *low = limit;
        *high = base;
    }
}

unsafe extern "win64" fn GetCurrentProcessorNumber() -> u32 {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: no arguments.
        u32::try_from(unsafe { libc::sched_getcpu() }).unwrap_or(0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

unsafe extern "win64" fn GetCurrentProcessorNumberEx(number: *mut u16) {
    // SAFETY: the caller's PROCESSOR_NUMBER: group, number (u8), reserved.
    unsafe {
        number.write(0);
        number.add(1).cast::<u8>().write(GetCurrentProcessorNumber() as u8);
        number.add(1).cast::<u8>().add(1).write(0);
    }
}

// --- sleeping ---------------------------------------------------------------------

unsafe extern "win64" fn Sleep(ms: u32) {
    // SAFETY: as SleepEx.
    unsafe { SleepEx(ms, 0) };
}

unsafe extern "win64" fn SleepEx(ms: u32, alertable: i32) -> u32 {
    if alertable != 0 {
        // Ends early, with WAIT_IO_COMPLETION, once queued APCs have run.
        let r = super::object::wait(&[], false, ms, true);
        return if r == WAIT_IO_COMPLETION { r } else { 0 };
    }
    settle_priority();
    match ms {
        0 => std::thread::yield_now(),
        u32::MAX => loop {
            std::thread::park();
        },
        ms => std::thread::sleep(std::time::Duration::from_millis(u64::from(ms))),
    }
    0
}

unsafe extern "win64" fn SwitchToThread() -> i32 {
    std::thread::yield_now();
    1
}

// --- TLS --------------------------------------------------------------------------

/// `TLS_OUT_OF_INDEXES`.
const TLS_OUT_OF_INDEXES: u32 = u32::MAX;

unsafe extern "win64" fn TlsAlloc() -> u32 {
    teb::tls_alloc().unwrap_or_else(|| fail(error::NO_MORE_ITEMS, TLS_OUT_OF_INDEXES))
}

unsafe extern "win64" fn TlsFree(slot: u32) -> i32 {
    if teb::tls_free(slot) { 1 } else { fail(error::INVALID_PARAMETER, 0) }
}

unsafe extern "win64" fn TlsGetValue(slot: u32) -> usize {
    // Windows clears the last error, so 0 can be told from a failure.
    super::set_error(error::SUCCESS);
    teb::tls_get(slot)
}

unsafe extern "win64" fn TlsSetValue(slot: u32, value: usize) -> i32 {
    if teb::tls_set(slot, value) { 1 } else { fail(error::INVALID_PARAMETER, 0) }
}

// --- FLS --------------------------------------------------------------------------

/// `FLS_MAXIMUM_AVAILABLE` (Windows 10).
const FLS_SLOTS: usize = 4080;
const FLS_OUT_OF_INDEXES: u32 = u32::MAX;

type FlsCallback = unsafe extern "win64" fn(value: usize);

/// Per slot: its generation, odd while allocated (a value written in an
/// earlier generation reads as 0), and its callback.
static FLS_GENERATION: [AtomicU32; FLS_SLOTS] = [const { AtomicU32::new(0) }; FLS_SLOTS];
static FLS_CALLBACK: [AtomicUsize; FLS_SLOTS] = [const { AtomicUsize::new(0) }; FLS_SLOTS];
static FLS_LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    /// The calling thread's values: (generation, value) per slot used.
    static FLS_VALUES: RefCell<Vec<(u32, usize)>> = const { RefCell::new(Vec::new()) };
}

fn fls_generation(slot: u32) -> Option<u32> {
    let g = FLS_GENERATION.get(slot as usize)?.load(Ordering::Acquire);
    (g % 2 == 1).then_some(g)
}

unsafe extern "win64" fn FlsAlloc(callback: usize) -> u32 {
    let _guard = FLS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Slot 0 stays unused, as Windows keeps it.
    for slot in 1..FLS_SLOTS {
        let g = FLS_GENERATION[slot].load(Ordering::Relaxed);
        if g.is_multiple_of(2) {
            FLS_CALLBACK[slot].store(callback, Ordering::Relaxed);
            FLS_GENERATION[slot].store(g.wrapping_add(1), Ordering::Release);
            return slot as u32;
        }
    }
    fail(error::NO_MORE_ITEMS, FLS_OUT_OF_INDEXES)
}

/// `FlsFree`: the callback runs for the calling thread's value; the other
/// threads' values are dropped without it.
unsafe extern "win64" fn FlsFree(slot: u32) -> i32 {
    let value = FLS_VALUES.with(|v| {
        let generation = fls_generation(slot)?;
        let mut values = v.borrow_mut();
        let entry = values.get_mut(slot as usize)?;
        (entry.0 == generation && entry.1 != 0).then(|| std::mem::take(entry).1)
    });
    let callback = {
        let _guard = FLS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(generation) = fls_generation(slot) else {
            return fail(error::INVALID_PARAMETER, 0);
        };
        FLS_GENERATION[slot as usize].store(generation.wrapping_add(1), Ordering::Release);
        FLS_CALLBACK[slot as usize].swap(0, Ordering::Relaxed)
    };
    if let (Some(value), 1..) = (value, callback) {
        // SAFETY: the title's callback for the slot.
        unsafe { std::mem::transmute::<usize, FlsCallback>(callback)(value) };
    }
    1
}

unsafe extern "win64" fn FlsGetValue(slot: u32) -> usize {
    let Some(generation) = fls_generation(slot) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    super::set_error(error::SUCCESS);
    FLS_VALUES.with(|v| match v.borrow().get(slot as usize) {
        Some(&(g, value)) if g == generation => value,
        _ => 0,
    })
}

unsafe extern "win64" fn FlsSetValue(slot: u32, value: usize) -> i32 {
    let Some(generation) = fls_generation(slot) else {
        return fail(error::INVALID_PARAMETER, 0);
    };
    FLS_VALUES.with(|v| {
        let mut values = v.borrow_mut();
        if values.len() <= slot as usize {
            values.resize(slot as usize + 1, (0, 0));
        }
        values[slot as usize] = (generation, value);
    });
    1
}

unsafe extern "win64" fn IsThreadAFiber() -> i32 {
    0
}

/// The calling thread's FLS callbacks, as it ends.
fn fls_detach() {
    let values = FLS_VALUES.with(|v| std::mem::take(&mut *v.borrow_mut()));
    for (slot, (generation, value)) in values.into_iter().enumerate() {
        if value == 0 || fls_generation(slot as u32) != Some(generation) {
            continue;
        }
        let callback = FLS_CALLBACK[slot].load(Ordering::Relaxed);
        if callback != 0 {
            // SAFETY: the title's callback for the slot.
            unsafe { std::mem::transmute::<usize, FlsCallback>(callback)(value) };
        }
    }
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: ExitThread, CreateThread, CreateRemoteThread, ResumeThread, SuspendThread,
        TerminateThread, GetExitCodeThread, GetCurrentThread, GetCurrentThreadId, OpenThread, GetThreadId,
        GetProcessIdOfThread,
        SetThreadPriority, GetThreadPriority, SetThreadPriorityBoost, GetThreadPriorityBoost, SetThreadAffinityMask,
        SetThreadIdealProcessor, SetThreadIdealProcessorEx, SetThreadGroupAffinity, GetThreadGroupAffinity,
        SetThreadDescription, GetThreadDescription, SetThreadStackGuarantee, GetCurrentThreadStackLimits,
        GetCurrentProcessorNumber, GetCurrentProcessorNumberEx, Sleep, SleepEx, SwitchToThread, TlsAlloc, TlsFree,
        TlsGetValue, TlsSetValue, FlsAlloc, FlsFree, FlsGetValue, FlsSetValue, IsThreadAFiber);
    t.insert("RtlExitUserThread", ExitThread as *const () as usize);
    t.insert("NtCurrentTeb", nt_current_teb as *const () as usize);
}

unsafe extern "win64" fn nt_current_teb() -> usize {
    teb::current()
}
