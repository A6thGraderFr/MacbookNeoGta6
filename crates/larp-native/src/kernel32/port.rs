//! I/O completion ports: `CreateIoCompletionPort` (with files bound to
//! them), `GetQueuedCompletionStatus(Ex)`, `PostQueuedCompletionStatus`.
//!
//! A port is a waitable object of the wait system: a waiting thread takes a
//! packet in the same step that finds one (under the wait lock), so ports
//! get timeouts, alertable waits and APCs like every other wait. When the
//! port's last handle is closed, its waiters return with
//! `ERROR_ABANDONED_WAIT_0`, as Windows' do.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use super::object::{WAIT_IO_COMPLETION, WAIT_OBJECT_0, WAIT_TIMEOUT, changed, key, wait};
use super::{INVALID_HANDLE_VALUE, Object, Table, error, fail, new_handle, object};
use crate::crt::exports;

/// One completion: what `GetQueuedCompletionStatus` hands out.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Packet {
    pub(crate) bytes: u32,
    pub(crate) key: usize,
    pub(crate) overlapped: usize,
    /// The operation's NTSTATUS (`OVERLAPPED_ENTRY.Internal`) and Win32 error.
    pub(crate) status: usize,
    pub(crate) error: u32,
}

pub(crate) struct Port {
    state: Mutex<PortState>,
}

struct PortState {
    packets: VecDeque<Packet>,
    handles: usize,
    closed: bool,
}

thread_local! {
    /// Whether the calling thread waits in `GetQueuedCompletionStatus`
    /// (a plain wait on a port takes no packet), and the packet it took.
    static TAKING: Cell<bool> = const { Cell::new(false) };
    static TAKEN: Cell<Option<Packet>> = const { Cell::new(None) };
}

impl Port {
    fn new() -> Port {
        Port { state: Mutex::new(PortState { packets: VecDeque::new(), handles: 0, closed: false }) }
    }

    fn state(&self) -> MutexGuard<'_, PortState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Queues a packet, waking a thread that waits on the port.
    pub(crate) fn post(&self, packet: Packet) {
        changed(key(self), || self.state().packets.push_back(packet));
    }

    /// Under the wait lock: a packet is there, or the port was closed.
    pub(crate) fn ready(&self) -> bool {
        let s = self.state();
        !s.packets.is_empty() || s.closed
    }

    /// Under the wait lock: a thread waiting for a packet takes the first.
    pub(crate) fn take(&self) {
        if TAKING.with(Cell::get) {
            let packet = self.state().packets.pop_front();
            TAKEN.with(|t| t.set(packet));
        }
    }

    pub(crate) fn handle_opened(&self) {
        self.state().handles += 1;
    }

    pub(crate) fn handle_closed(&self) {
        let last = {
            let mut s = self.state();
            s.handles = s.handles.saturating_sub(1);
            s.handles == 0
        };
        if last {
            changed(key(self), || self.state().closed = true);
        }
    }
}

/// The port behind `handle`; sets `ERROR_INVALID_HANDLE` if none.
fn port(handle: usize) -> Option<Arc<Object>> {
    match object(handle) {
        Some(o) if matches!(&*o, Object::Port(_)) => Some(o),
        _ => fail(error::INVALID_HANDLE, None),
    }
}

unsafe extern "win64" fn CreateIoCompletionPort(file: usize, existing: usize, key: usize, _threads: u32) -> usize {
    if file == INVALID_HANDLE_VALUE {
        if existing != 0 {
            return fail(error::INVALID_PARAMETER, 0);
        }
        return new_handle(Arc::new(Object::Port(Port::new())));
    }
    let Some(f) = object(file).filter(|o| matches!(&**o, Object::File(_))) else {
        return fail(error::INVALID_HANDLE, 0);
    };
    let (port_object, handle) = if existing == 0 {
        let o = Arc::new(Object::Port(Port::new()));
        (o.clone(), new_handle(o))
    } else {
        match port(existing) {
            Some(o) => (o, existing),
            None => return 0,
        }
    };
    if !super::file::bind_completion(&f, super::file::Completion::Port(port_object, key)) {
        if existing == 0 {
            super::close_handle(handle);
        }
        return fail(error::INVALID_PARAMETER, 0);
    }
    handle
}

/// Waits for a packet on `o` for `ms`; the packet, or the wait's result.
fn next_packet(o: &Arc<Object>, ms: u32, alertable: bool) -> Result<Packet, u32> {
    TAKEN.with(|t| t.set(None));
    TAKING.with(|t| t.set(true));
    let result = wait(std::slice::from_ref(o), false, ms, alertable);
    TAKING.with(|t| t.set(false));
    match result {
        WAIT_OBJECT_0 => TAKEN.with(Cell::take).ok_or(error::ABANDONED_WAIT_0),
        WAIT_TIMEOUT => Err(error::WAIT_TIMEOUT),
        WAIT_IO_COMPLETION => Err(WAIT_IO_COMPLETION),
        _ => Err(error::INVALID_HANDLE),
    }
}

unsafe extern "win64" fn GetQueuedCompletionStatus(
    handle: usize,
    bytes: *mut u32,
    key: *mut usize,
    overlapped: *mut usize,
    ms: u32,
) -> i32 {
    let Some(o) = port(handle) else { return 0 };
    match next_packet(&o, ms, false) {
        Ok(p) => {
            // SAFETY: the caller's out parameters.
            unsafe {
                *bytes = p.bytes;
                *key = p.key;
                *overlapped = p.overlapped;
            }
            if p.error == 0 { 1 } else { fail(p.error, 0) }
        }
        Err(e) => {
            // SAFETY: as above: no packet, no OVERLAPPED.
            unsafe { *overlapped = 0 };
            fail(e, 0)
        }
    }
}

/// `OVERLAPPED_ENTRY`.
#[repr(C)]
struct OverlappedEntry {
    key: usize,
    overlapped: usize,
    internal: usize,
    bytes: u32,
}

unsafe extern "win64" fn GetQueuedCompletionStatusEx(
    handle: usize,
    entries: *mut OverlappedEntry,
    count: u32,
    removed: *mut u32,
    ms: u32,
    alertable: i32,
) -> i32 {
    let Some(o) = port(handle) else { return 0 };
    if entries.is_null() || count == 0 {
        return fail(error::INVALID_PARAMETER, 0);
    }
    let first = match next_packet(&o, ms, alertable != 0) {
        Ok(p) => p,
        Err(e) => {
            // SAFETY: the caller's out parameter.
            unsafe { *removed = 0 };
            return fail(e, 0);
        }
    };
    let Object::Port(port) = &*o else { unreachable!("checked above") };
    let mut taken = vec![first];
    {
        let mut s = port.state();
        while taken.len() < count as usize
            && let Some(p) = s.packets.pop_front()
        {
            taken.push(p);
        }
    }
    for (i, p) in taken.iter().enumerate() {
        // SAFETY: the caller's array of `count` entries.
        unsafe {
            entries.add(i).write(OverlappedEntry { key: p.key, overlapped: p.overlapped, internal: p.status, bytes: p.bytes })
        };
    }
    // SAFETY: the caller's out parameter.
    unsafe { *removed = taken.len() as u32 };
    1
}

unsafe extern "win64" fn PostQueuedCompletionStatus(handle: usize, bytes: u32, key: usize, overlapped: usize) -> i32 {
    match port(handle).as_deref() {
        Some(Object::Port(p)) => {
            p.post(Packet { bytes, key, overlapped, status: 0, error: 0 });
            1
        }
        _ => 0,
    }
}

pub(super) fn exports(t: &mut Table) {
    exports!(t: CreateIoCompletionPort, GetQueuedCompletionStatus, GetQueuedCompletionStatusEx,
        PostQueuedCompletionStatus);
}
