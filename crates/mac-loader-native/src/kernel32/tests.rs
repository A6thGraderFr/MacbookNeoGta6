//! The Windows API layer, called the way a title calls it: through the
//! addresses [`super::resolve`] gives, with the Windows x64 convention, on
//! threads that have a TEB (where `GetLastError` lives).

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use mac_loader_pe::ImportSymbol;

use super::error;

/// A kernel32 function by name, as the given `extern "win64"` type.
macro_rules! k32 {
    ($name:literal: $($ty:tt)*) => {{
        let at = super::resolve($name).unwrap_or_else(|| panic!("kernel32 has no {}", $name));
        // SAFETY: the type is the function's own signature.
        #[allow(unused_unsafe)]
        unsafe { std::mem::transmute::<usize, unsafe extern "win64" $($ty)*>(at) }
    }};
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn c(s: &str) -> Vec<u8> {
    s.bytes().chain(std::iter::once(0)).collect()
}

/// Runs `f` on a thread of its own with a TEB, as title code runs.
fn with_teb<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(move || {
        // SAFETY: the TEB is dropped before the thread ends.
        let teb = unsafe { crate::teb::attach() }.expect("a TEB");
        let result = f();
        drop(teb);
        result
    })
    .join()
    .expect("the thread panicked")
}

fn last_error() -> u32 {
    // SAFETY: plain call.
    unsafe { k32!("GetLastError": fn() -> u32)() }
}

#[test]
fn imports_bind_by_dll_and_name() {
    let name = |n: &str| ImportSymbol::Name { hint: 0, name: n.to_string() };
    assert!(super::bind("KERNEL32.dll", &name("CreateThread")).is_some());
    assert!(super::bind("api-ms-win-core-synch-l1-2-0.dll", &name("WaitOnAddress")).is_some());
    assert!(super::bind("ntdll.dll", &name("RtlCaptureContext")).is_some());
    assert!(super::bind("user32.dll", &name("CreateThread")).is_none(), "not a system DLL of ours");
    assert!(super::bind("kernel32.dll", &name("NoSuchFunction")).is_none());
    // The combined binder finds both layers.
    assert!(crate::bind("ucrtbase.dll", &name("malloc")).is_some());
    assert!(crate::bind("kernelbase.dll", &name("HeapAlloc")).is_some());
    assert!(super::names().len() > 400, "{}", super::names().len());
}

#[test]
fn critical_sections_exclude_and_recurse() {
    #[repr(C, align(8))]
    struct Cs([u8; 40]);
    static mut CS: Cs = Cs([0; 40]);
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let init = k32!("InitializeCriticalSection": fn(*mut Cs));
    let enter = k32!("EnterCriticalSection": fn(*mut Cs));
    let leave = k32!("LeaveCriticalSection": fn(*mut Cs));
    let try_enter = k32!("TryEnterCriticalSection": fn(*mut Cs) -> i32);
    // The section, from any thread (a raw pointer is not `Send`).
    fn section() -> *mut Cs {
        &raw mut CS
    }
    let cs = section();
    // SAFETY: the section lives for the whole test; every thread pairs its
    // enters and leaves.
    unsafe {
        init(cs);
        let threads: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(move || {
                    let cs = section();
                    for _ in 0..5000 {
                        enter(cs);
                        enter(cs);
                        // Not atomic as a whole: only the lock keeps it right.
                        let v = COUNT.load(Ordering::Relaxed);
                        COUNT.store(v + 1, Ordering::Relaxed);
                        leave(cs);
                        leave(cs);
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        assert_eq!(COUNT.load(Ordering::Relaxed), 20_000);
        enter(cs);
        let other = std::thread::spawn(move || try_enter(section())).join().unwrap();
        assert_eq!(other, 0, "held by this thread");
        assert_eq!(try_enter(cs), 1, "but this thread may enter again");
        leave(cs);
        leave(cs);
        assert_eq!(std::thread::spawn(move || try_enter(section())).join().unwrap(), 1, "free again");
    }
}

#[test]
fn srw_locks_share_and_exclude() {
    let lock = Box::into_raw(Box::new(0usize));
    let shared = k32!("TryAcquireSRWLockShared": fn(*mut usize) -> u8);
    let exclusive = k32!("TryAcquireSRWLockExclusive": fn(*mut usize) -> u8);
    let release_shared = k32!("ReleaseSRWLockShared": fn(*mut usize));
    let release_exclusive = k32!("ReleaseSRWLockExclusive": fn(*mut usize));
    // SAFETY: the lock word is ours.
    unsafe {
        assert_eq!(shared(lock), 1);
        assert_eq!(shared(lock), 1, "readers share");
        assert_eq!(exclusive(lock), 0, "no writer while read");
        release_shared(lock);
        release_shared(lock);
        assert_eq!(exclusive(lock), 1);
        assert_eq!(shared(lock), 0, "no reader while written");
        release_exclusive(lock);
        assert_eq!(*lock, 0);
        drop(Box::from_raw(lock));
    }
}

#[test]
fn wait_on_address_sleeps_until_the_value_changes() {
    static VALUE: AtomicU32 = AtomicU32::new(0);
    let wait = k32!("WaitOnAddress": fn(*const u32, *const u32, usize, u32) -> i32);
    let wake = k32!("WakeByAddressAll": fn(*const u32));
    let undesired = 0u32;
    with_teb(move || {
        // SAFETY: our values.
        unsafe {
            let start = Instant::now();
            assert_eq!(wait(VALUE.as_ptr(), &undesired, 4, 30), 0, "nobody changes it");
            assert_eq!(last_error(), error::TIMEOUT);
            assert!(start.elapsed() >= Duration::from_millis(25));
            let waker = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                VALUE.store(1, Ordering::SeqCst);
                wake(VALUE.as_ptr());
            });
            assert_eq!(wait(VALUE.as_ptr(), &undesired, 4, u32::MAX), 1);
            assert_eq!(VALUE.load(Ordering::SeqCst), 1);
            waker.join().unwrap();
            // Already different: no wait at all.
            assert_eq!(wait(VALUE.as_ptr(), &undesired, 4, u32::MAX), 1);
        }
    });
}

#[test]
fn events_semaphores_and_mutexes_wait_like_windows() {
    with_teb(|| {
        let create_event = k32!("CreateEventW": fn(usize, i32, i32, *const u16) -> usize);
        let set = k32!("SetEvent": fn(usize) -> i32);
        let wait = k32!("WaitForSingleObject": fn(usize, u32) -> u32);
        let wait_many = k32!("WaitForMultipleObjects": fn(u32, *const usize, i32, u32) -> u32);
        let close = k32!("CloseHandle": fn(usize) -> i32);
        let create_semaphore = k32!("CreateSemaphoreW": fn(usize, i32, i32, *const u16) -> usize);
        let release_semaphore = k32!("ReleaseSemaphore": fn(usize, i32, *mut i32) -> i32);
        let create_mutex = k32!("CreateMutexW": fn(usize, i32, *const u16) -> usize);
        let release_mutex = k32!("ReleaseMutex": fn(usize) -> i32);
        // SAFETY: handles of ours.
        unsafe {
            let auto = create_event(0, 0, 0, std::ptr::null());
            let manual = create_event(0, 1, 1, std::ptr::null());
            assert_eq!(wait(auto, 10), 0x102, "WAIT_TIMEOUT");
            assert_eq!(set(auto), 1);
            assert_eq!(wait(auto, 0), 0);
            assert_eq!(wait(auto, 0), 0x102, "an auto-reset event resets");
            assert_eq!(wait(manual, 0), 0);
            assert_eq!(wait(manual, 0), 0, "a manual-reset one stays set");
            // The first signaled one wins; all of them only when all are.
            assert_eq!(wait_many(2, [auto, manual].as_ptr(), 0, 0), 1);
            assert_eq!(wait_many(2, [auto, manual].as_ptr(), 1, 10), 0x102);

            // Named objects: the second create opens the first.
            let name = w("Local\\mac-loader-test-event");
            let first = create_event(0, 1, 0, name.as_ptr());
            assert_eq!(last_error(), 0);
            let second = create_event(0, 1, 0, name.as_ptr());
            assert_eq!(last_error(), error::ALREADY_EXISTS);
            set(second);
            assert_eq!(wait(first, 0), 0, "one object");

            let semaphore = create_semaphore(0, 1, 2, std::ptr::null());
            let mut previous = -1;
            assert_eq!(release_semaphore(semaphore, 1, &mut previous), 1);
            assert_eq!(previous, 1);
            assert_eq!(release_semaphore(semaphore, 1, &mut previous), 0, "past the maximum");
            assert_eq!(last_error(), error::TOO_MANY_POSTS);
            assert_eq!(wait(semaphore, 0), 0);
            assert_eq!(wait(semaphore, 0), 0);
            assert_eq!(wait(semaphore, 0), 0x102, "count spent");

            let mutex = create_mutex(0, 1, std::ptr::null());
            assert_eq!(wait(mutex, 0), 0, "the owner takes it again");
            let theirs = std::thread::spawn(move || {
                // SAFETY: as above, from a thread with its own TEB.
                let teb = crate::teb::attach().unwrap();
                let r = (wait(mutex, 10), release_mutex(mutex), last_error());
                drop(teb);
                r
            })
            .join()
            .unwrap();
            assert_eq!(theirs, (0x102, 0, error::NOT_OWNER));
            assert_eq!(release_mutex(mutex), 1);
            assert_eq!(release_mutex(mutex), 1);
            assert_eq!(release_mutex(mutex), 0, "released as often as taken");

            for h in [auto, manual, first, second, semaphore, mutex] {
                assert_eq!(close(h), 1);
            }
            assert_eq!(close(auto), 0, "closed already");
            assert_eq!(last_error(), error::INVALID_HANDLE);
        }
    });
}

unsafe extern "win64" fn thread_start(parameter: usize) -> u32 {
    if parameter == 7 {
        // SAFETY: on a thread CreateThread started.
        unsafe { k32!("ExitThread": fn(u32) -> !)(70) }
    }
    parameter as u32 * 2
}

#[test]
fn threads_start_suspended_and_end_through_exit_thread() {
    // Title threads run every image's TLS callbacks: one at a time.
    let _serial = crate::teb::tests::TLS_CALLBACKS.lock().unwrap_or_else(|e| e.into_inner());
    with_teb(|| {
        let create = k32!("CreateThread": fn(usize, usize, usize, usize, u32, *mut u32) -> usize);
        let resume = k32!("ResumeThread": fn(usize) -> u32);
        let wait = k32!("WaitForSingleObject": fn(usize, u32) -> u32);
        let exit_code = k32!("GetExitCodeThread": fn(usize, *mut u32) -> i32);
        let thread_id = k32!("GetThreadId": fn(usize) -> u32);
        // SAFETY: the threads run `thread_start`.
        unsafe {
            let mut id = 0;
            let suspended = create(0, 0, thread_start as *const () as usize, 21, 4, &mut id);
            assert!(suspended != 0 && id % 4 == 0 && id != 0);
            assert_eq!(thread_id(suspended), id);
            assert_eq!(wait(suspended, 20), 0x102, "suspended threads do not run");
            let mut code = 0;
            exit_code(suspended, &mut code);
            assert_eq!(code, 259, "STILL_ACTIVE");
            assert_eq!(resume(suspended), 1);
            assert_eq!(wait(suspended, u32::MAX), 0);
            exit_code(suspended, &mut code);
            assert_eq!(code, 42);

            let exits = create(0, 0, thread_start as *const () as usize, 7, 0, std::ptr::null_mut());
            assert_eq!(wait(exits, u32::MAX), 0);
            exit_code(exits, &mut code);
            assert_eq!(code, 70, "ExitThread's code");
        }
    });
}

/// Takes the mutex it is given and ends without releasing it.
unsafe extern "win64" fn take_and_leave(mutex: usize) -> u32 {
    // SAFETY: on a thread CreateThread started; the test's mutex.
    unsafe { k32!("WaitForSingleObject": fn(usize, u32) -> u32)(mutex, u32::MAX) }
}

/// Makes a mutex it owns from the start, ends, and returns its handle.
unsafe extern "win64" fn create_owned(_: usize) -> u32 {
    // SAFETY: on a thread CreateThread started.
    unsafe { k32!("CreateMutexW": fn(usize, i32, *const u16) -> usize)(0, 1, std::ptr::null()) as u32 }
}

#[test]
fn a_mutex_whose_owner_ends_is_abandoned() {
    let _serial = crate::teb::tests::TLS_CALLBACKS.lock().unwrap_or_else(|e| e.into_inner());
    with_teb(|| {
        let create_mutex = k32!("CreateMutexW": fn(usize, i32, *const u16) -> usize);
        let create_event = k32!("CreateEventW": fn(usize, i32, i32, *const u16) -> usize);
        let create = k32!("CreateThread": fn(usize, usize, usize, usize, u32, *mut u32) -> usize);
        let wait = k32!("WaitForSingleObject": fn(usize, u32) -> u32);
        let wait_many = k32!("WaitForMultipleObjects": fn(u32, *const usize, i32, u32) -> u32);
        let release = k32!("ReleaseMutex": fn(usize) -> i32);
        let exit_code = k32!("GetExitCodeThread": fn(usize, *mut u32) -> i32);
        let start = |f: unsafe extern "win64" fn(usize) -> u32, parameter: usize| {
            // SAFETY: the threads run `f`, which takes `parameter`.
            let thread = unsafe { create(0, 0, f as *const () as usize, parameter, 0, std::ptr::null_mut()) };
            assert_eq!(unsafe { wait(thread, u32::MAX) }, 0);
            let mut code = u32::MAX;
            // SAFETY: our own out parameter.
            unsafe { exit_code(thread, &mut code) };
            code
        };
        // SAFETY: plain calls on our own handles.
        unsafe {
            let mutex = create_mutex(0, 0, std::ptr::null());
            assert_eq!(start(take_and_leave, mutex), 0, "the thread took it");
            assert_eq!(wait(mutex, 0), 0x80, "WAIT_ABANDONED_0");
            assert_eq!(wait(mutex, 0), 0, "now ours (recursively), no longer abandoned");
            assert_eq!(release(mutex), 1);
            assert_eq!(release(mutex), 1);
            assert_eq!(release(mutex), 0, "released: not the owner any more");
            assert_eq!(wait(mutex, 0), 0, "nobody left it again");
            assert_eq!(release(mutex), 1);

            // With bWaitAll, the index of the abandoned mutex.
            let event = create_event(0, 1, 1, std::ptr::null());
            let second = create_mutex(0, 0, std::ptr::null());
            assert_eq!(start(take_and_leave, second), 0);
            let both = [event, second];
            assert_eq!(wait_many(2, both.as_ptr(), 1, 0), 0x81);
            assert_eq!(release(second), 1);

            // A mutex made owned (CREATE_MUTEX_INITIAL_OWNER) by a thread that ends.
            let owned = start(create_owned, 0) as usize;
            assert_ne!(owned, 0);
            assert_eq!(wait(owned, 0), 0x80);
            assert_eq!(release(owned), 1);
        }
    });
}

#[test]
fn heaps_keep_sizes_and_zero_on_request() {
    let process_heap = k32!("GetProcessHeap": fn() -> usize);
    let alloc = k32!("HeapAlloc": fn(usize, u32, usize) -> *mut u8);
    let realloc = k32!("HeapReAlloc": fn(usize, u32, *mut u8, usize) -> *mut u8);
    let size = k32!("HeapSize": fn(usize, u32, *const u8) -> usize);
    let free = k32!("HeapFree": fn(usize, u32, *mut u8) -> i32);
    let local_alloc = k32!("LocalAlloc": fn(u32, usize) -> *mut u8);
    let local_free = k32!("LocalFree": fn(*mut u8) -> *mut u8);
    // SAFETY: blocks of ours.
    unsafe {
        let heap = process_heap();
        assert_eq!(heap, process_heap(), "one process heap");
        let p = alloc(heap, 0x8, 33);
        assert_eq!(p as usize % 16, 0, "16-byte aligned");
        assert!(std::slice::from_raw_parts(p, 33).iter().all(|&b| b == 0));
        assert_eq!(size(heap, 0, p), 33);
        p.write_bytes(0xab, 33);
        let q = realloc(heap, 0x8, p, 100);
        assert_eq!(size(heap, 0, q), 100);
        assert!(std::slice::from_raw_parts(q, 33).iter().all(|&b| b == 0xab), "contents kept");
        assert!(std::slice::from_raw_parts(q.add(33), 67).iter().all(|&b| b == 0), "the growth zeroed");
        assert_eq!(realloc(heap, 0x10, q, 200), std::ptr::null_mut(), "not in place");
        assert_eq!(free(heap, 0, q), 1);
        let l = local_alloc(0x40, 10);
        assert!(std::slice::from_raw_parts(l, 10).iter().all(|&b| b == 0));
        assert!(local_free(l).is_null());
    }
}

#[test]
fn virtual_memory_reports_what_it_holds() {
    with_teb(|| {
        let alloc = k32!("VirtualAlloc": fn(usize, usize, u32, u32) -> usize);
        let query = k32!("VirtualQuery": fn(usize, *mut super::memory::MemoryBasicInformation, usize) -> usize);
        let protect = k32!("VirtualProtect": fn(usize, usize, u32, *mut u32) -> i32);
        let free = k32!("VirtualFree": fn(usize, usize, u32) -> i32);
        // SAFETY: memory of ours.
        unsafe {
            let base = alloc(0, 0x2_0000, 0x3000, 0x04);
            assert_eq!(base % 0x1_0000, 0);
            let mut info = std::mem::zeroed::<super::memory::MemoryBasicInformation>();
            assert_eq!(query(base + 0x1000, &mut info, 48), 48);
            assert_eq!((info.allocation_base, info.state, info.protect), (base, 0x1000, 0x04));
            let mut old = 0;
            assert_eq!(protect(base, 0x1000, 0x02, &mut old), 1);
            assert_eq!(old, 0x04);
            assert_eq!(protect(base, 0x1000, 0x02, std::ptr::null_mut()), 0, "the old protection is required");
            assert_eq!(last_error(), error::NOACCESS);
            assert_eq!(free(base, 0, 0x8000), 1);
            assert_eq!(free(base, 0, 0x8000), 0);
            assert_eq!(last_error(), error::INVALID_ADDRESS);
        }
    });
}

#[test]
fn calendar_time_converts_both_ways() {
    use super::system::{FILETIME_UNIX_EPOCH, SystemTimeFields, file_time, system_time};
    let epoch = system_time(FILETIME_UNIX_EPOCH);
    assert_eq!((epoch.year, epoch.month, epoch.day, epoch.day_of_week), (1970, 1, 1, 4), "a Thursday");
    let leap = SystemTimeFields {
        year: 2024,
        month: 2,
        day: 29,
        day_of_week: 4,
        hour: 23,
        minute: 59,
        second: 58,
        milliseconds: 999,
    };
    let ft = file_time(&leap).expect("a real date");
    assert_eq!(system_time(ft), leap);
    assert_eq!(file_time(&SystemTimeFields { year: 2023, ..leap }), None, "2023 had no February 29");
    assert_eq!(file_time(&SystemTimeFields { year: 1600, ..leap }), None, "before 1601");
    let first = system_time(0);
    assert_eq!((first.year, first.month, first.day, first.day_of_week), (1601, 1, 1, 1), "a Monday");

    let now = k32!("GetSystemTimeAsFileTime": fn(*mut u64));
    let mut t = 0;
    // SAFETY: plain call.
    unsafe { now(&mut t) };
    assert!(system_time(t).year >= 2026);
}

#[test]
fn code_pages_convert_like_windows() {
    with_teb(|| {
        let to_wide = k32!("MultiByteToWideChar": fn(u32, u32, *const u8, i32, *mut u16, i32) -> i32);
        let to_bytes =
            k32!("WideCharToMultiByte": fn(u32, u32, *const u16, i32, *mut u8, i32, *const u8, *mut i32) -> i32);
        let mut out = [0u16; 16];
        let mut bytes = [0u8; 16];
        // SAFETY: our buffers, of the sizes given.
        unsafe {
            let euro = c("\u{20ac}5");
            assert_eq!(to_wide(65001, 0, euro.as_ptr(), -1, std::ptr::null_mut(), 0), 3, "the size asked");
            assert_eq!(to_wide(65001, 0, euro.as_ptr(), -1, out.as_mut_ptr(), 16), 3);
            assert_eq!(&out[..3], &[0x20ac, u16::from(b'5'), 0]);
            assert_eq!(to_wide(65001, 0, euro.as_ptr(), -1, out.as_mut_ptr(), 2), 0);
            assert_eq!(last_error(), error::INSUFFICIENT_BUFFER);
            // Windows-1252 has the euro at 0x80.
            let mut used = -1;
            assert_eq!(to_bytes(1252, 0, out.as_ptr(), 2, bytes.as_mut_ptr(), 16, std::ptr::null(), &mut used), 2);
            assert_eq!((&bytes[..2], used), (&[0x80, b'5'][..], 0));
            let snowman = [0x2603u16];
            to_bytes(1252, 0, snowman.as_ptr(), 1, bytes.as_mut_ptr(), 16, std::ptr::null(), &mut used);
            assert_eq!((bytes[0], used), (b'?', 1), "no snowman in 1252");
            // Broken UTF-8: replaced, or refused with MB_ERR_INVALID_CHARS.
            let broken = [b'a', 0xff, b'b'];
            assert_eq!(to_wide(65001, 0, broken.as_ptr(), 3, out.as_mut_ptr(), 16), 3);
            assert_eq!(out[1], 0xfffd);
            assert_eq!(to_wide(65001, 8, broken.as_ptr(), 3, out.as_mut_ptr(), 16), 0);
            assert_eq!(last_error(), error::NO_UNICODE_TRANSLATION);
        }
    });
}

#[test]
fn environment_variables_follow_the_buffer_protocol() {
    with_teb(|| {
        let set = k32!("SetEnvironmentVariableW": fn(*const u16, *const u16) -> i32);
        let get = k32!("GetEnvironmentVariableW": fn(*const u16, *mut u16, u32) -> u32);
        let expand = k32!("ExpandEnvironmentStringsW": fn(*const u16, *mut u16, u32) -> u32);
        let name = w("MAC_LOADER_K32_TEST");
        let mut buf = [0u16; 32];
        // SAFETY: our strings and buffer.
        unsafe {
            assert_eq!(set(name.as_ptr(), w("value").as_ptr()), 1);
            assert_eq!(get(name.as_ptr(), buf.as_mut_ptr(), 3), 6, "too small: the size with the NUL");
            assert_eq!(get(name.as_ptr(), buf.as_mut_ptr(), 32), 5, "copied: the length without it");
            assert_eq!(String::from_utf16_lossy(&buf[..5]), "value");
            assert_eq!(expand(w("[%MAC_LOADER_K32_TEST%|%NOPE_NOT_SET%]").as_ptr(), buf.as_mut_ptr(), 32), 23);
            assert_eq!(String::from_utf16_lossy(&buf[..22]), "[value|%NOPE_NOT_SET%]");
            assert_eq!(set(name.as_ptr(), std::ptr::null()), 1);
            assert_eq!(get(name.as_ptr(), buf.as_mut_ptr(), 32), 0);
            assert_eq!(last_error(), error::ENVVAR_NOT_FOUND);
        }
    });
}

#[test]
fn files_read_write_seek_and_search() {
    with_teb(|| {
        let create = k32!("CreateFileW": fn(*const u16, u32, u32, usize, u32, u32, usize) -> usize);
        let write = k32!("WriteFile": fn(usize, *const u8, u32, *mut u32, *mut c_void) -> i32);
        let read = k32!("ReadFile": fn(usize, *mut u8, u32, *mut u32, *mut [u64; 4]) -> i32);
        let close = k32!("CloseHandle": fn(usize) -> i32);
        let attributes = k32!("GetFileAttributesW": fn(*const u16) -> u32);
        let delete = k32!("DeleteFileW": fn(*const u16) -> i32);
        let dir = std::env::temp_dir().join(format!("mac-loader-k32-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Data.BIN");
        let wpath = w(path.to_str().unwrap());
        // SAFETY: our paths and buffers.
        unsafe {
            let f = create(wpath.as_ptr(), 0xC000_0000, 0, 0, 1, 0, 0);
            assert_ne!(f, super::INVALID_HANDLE_VALUE);
            let again = create(wpath.as_ptr(), 0xC000_0000, 0, 0, 1, 0, 0);
            assert_eq!((again, last_error()), (super::INVALID_HANDLE_VALUE, error::FILE_EXISTS), "CREATE_NEW");
            let mut n = 0;
            assert_eq!(write(f, b"0123456789".as_ptr(), 10, &mut n, std::ptr::null_mut()), 1);
            // An overlapped read at an offset, which completes at once.
            let mut ov = [0u64; 4];
            ov[2] = 4; // Offset 4, OffsetHigh 0
            let mut got = [0u8; 3];
            assert_eq!(read(f, got.as_mut_ptr(), 3, &mut n, &mut ov), 1);
            assert_eq!((&got, ov[1]), (b"456", 3), "InternalHigh is the count");
            ov[2] = 10;
            assert_eq!(read(f, got.as_mut_ptr(), 3, &mut n, &mut ov), 0, "at the end");
            assert_eq!(last_error(), error::HANDLE_EOF);
            assert_eq!(close(f), 1);
            assert_eq!(attributes(wpath.as_ptr()), 0x20, "FILE_ATTRIBUTE_ARCHIVE");
            let dir_attributes = attributes(w(dir.to_str().unwrap()).as_ptr());
            assert_eq!(dir_attributes, 0x10, "FILE_ATTRIBUTE_DIRECTORY");
            assert_eq!(attributes(w(dir.join("nope/x").to_str().unwrap()).as_ptr()), u32::MAX);
            assert_eq!(last_error(), error::PATH_NOT_FOUND, "a missing directory on the way");
        }
        // Wildcards match without case, as on Windows.
        let first = k32!("FindFirstFileW": fn(*const u16, *mut [u8; 592]) -> usize);
        let next = k32!("FindNextFileW": fn(usize, *mut [u8; 592]) -> i32);
        let find_close = k32!("FindClose": fn(usize) -> i32);
        let pattern = w(dir.join("*.bin").to_str().unwrap());
        let mut data = [0u8; 592];
        // SAFETY: as above.
        unsafe {
            let search = first(pattern.as_ptr(), &mut data);
            assert_ne!(search, super::INVALID_HANDLE_VALUE);
            let name: Vec<u16> =
                data[44..].chunks(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&u| u != 0).collect();
            assert_eq!(String::from_utf16_lossy(&name), "Data.BIN");
            assert_eq!(u32::from_le_bytes(data[32..36].try_into().unwrap()), 10, "its size");
            assert_eq!(next(search, &mut data), 0);
            assert_eq!(last_error(), error::NO_MORE_FILES);
            assert_eq!(find_close(search), 1);
            assert_eq!(delete(wpath.as_ptr()), 1);
            assert_eq!(first(pattern.as_ptr(), &mut data), super::INVALID_HANDLE_VALUE);
            assert_eq!(last_error(), error::FILE_NOT_FOUND);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    });
}

#[test]
fn paths_are_made_whole_the_windows_way() {
    use super::file::full_path;
    assert_eq!(full_path("C:\\games\\gta\\..\\.\\data\\x.rpf"), "C:\\games\\data\\x.rpf");
    assert_eq!(full_path("/tmp//a/./b/../c"), "\\tmp\\a\\c");
    assert_eq!(full_path("\\\\?\\C:\\long\\path\\"), "C:\\long\\path\\");
    assert!(full_path("relative\\file").ends_with("\\relative\\file"));
}

#[test]
fn modules_are_found_and_others_refused() {
    with_teb(|| {
        let get = k32!("GetModuleHandleW": fn(*const u16) -> usize);
        let proc_address = k32!("GetProcAddress": fn(usize, *const u8) -> usize);
        let load = k32!("LoadLibraryW": fn(*const u16) -> usize);
        let file_name = k32!("GetModuleFileNameW": fn(usize, *mut u16, u32) -> u32);
        // SAFETY: our strings and buffers.
        unsafe {
            let kernel32 = get(w("kernel32").as_ptr());
            assert_ne!(kernel32, 0);
            assert_eq!(kernel32, get(w("C:\\Windows\\System32\\KERNEL32.DLL").as_ptr()), "one module");
            assert_eq!(*(kernel32 as *const u16), 0x5a4d, "MZ");
            assert_eq!(proc_address(kernel32, c("Sleep").as_ptr()), super::resolve("Sleep").unwrap());
            let ucrt = load(w("ucrtbase.dll").as_ptr());
            assert_eq!(proc_address(ucrt, c("malloc").as_ptr()), crate::crt::resolve("malloc").unwrap());
            assert_eq!(proc_address(kernel32, c("NotAFunction").as_ptr()), 0);
            assert_eq!(last_error(), error::PROC_NOT_FOUND);
            assert_eq!(load(w("xinput1_4.dll").as_ptr()), 0);
            assert_eq!(last_error(), error::MOD_NOT_FOUND);
            let mut buf = [0u16; 8];
            assert_eq!(file_name(kernel32, buf.as_mut_ptr(), 8), 8, "truncated");
            assert_eq!(last_error(), error::INSUFFICIENT_BUFFER);
            assert_eq!(String::from_utf16_lossy(&buf[..7]), "C:\\Wind");
        }
    });
}

#[test]
fn format_message_says_what_errors_mean() {
    with_teb(|| {
        let format = k32!("FormatMessageW": fn(u32, usize, u32, u32, *mut u16, u32, usize) -> u32);
        let mut buf = [0u16; 128];
        // SAFETY: our buffers and inserts.
        unsafe {
            let n = format(0x1000 | 0x200, 0, 2, 0, buf.as_mut_ptr(), 128, 0);
            assert_eq!(String::from_utf16_lossy(&buf[..n as usize]), "The system cannot find the file specified.\r\n");
            let template = w("%1 has %2!d! items%0 (ignored)");
            let name = w("mac-loader");
            let inserts = [name.as_ptr() as usize, (-3i32) as u32 as usize];
            let n = format(
                0x400 | 0x2000,
                template.as_ptr() as usize,
                0,
                0,
                buf.as_mut_ptr(),
                128,
                inserts.as_ptr() as usize,
            );
            assert_eq!(String::from_utf16_lossy(&buf[..n as usize]), "mac-loader has -3 items");
            assert_eq!(format(0x1000, 0, 0xdead, 0, buf.as_mut_ptr(), 128, 0), 0);
            assert_eq!(last_error(), 317, "ERROR_MR_MID_NOT_FOUND");
        }
    });
}

#[test]
fn the_machine_is_described_consistently() {
    #[repr(C)]
    struct SystemInfo([u8; 48]);
    let info = k32!("GetSystemInfo": fn(*mut SystemInfo));
    let lpi = k32!("GetLogicalProcessorInformationEx": fn(u32, *mut u8, *mut u32) -> i32);
    let mut s = SystemInfo([0; 48]);
    // SAFETY: our buffers.
    unsafe {
        info(&mut s);
        let processors = u32::from_le_bytes(s.0[32..36].try_into().unwrap());
        assert_eq!(u32::from_le_bytes(s.0[4..8].try_into().unwrap()), 4096);
        assert_eq!(u32::from_le_bytes(s.0[40..44].try_into().unwrap()), 65536);
        assert_eq!(processors, super::system::processors());
        // Ask for the size, then get the cores.
        let mut len = 0u32;
        assert_eq!(lpi(0, std::ptr::null_mut(), &mut len), 0);
        assert_eq!(len, processors.min(64) * 48);
        let mut buf = vec![0u8; len as usize];
        assert_eq!(lpi(0, buf.as_mut_ptr(), &mut len), 1);
        let first_mask = usize::from_le_bytes(buf[32..40].try_into().unwrap());
        assert_eq!(first_mask, 1, "core 0 is processor 0");
    }
}

#[test]
fn fls_callbacks_run_when_a_slot_is_freed() {
    static FREED: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "win64" fn gone(value: usize) {
        FREED.store(value, Ordering::SeqCst);
    }
    let alloc = k32!("FlsAlloc": fn(usize) -> u32);
    let set = k32!("FlsSetValue": fn(u32, usize) -> i32);
    let get = k32!("FlsGetValue": fn(u32) -> usize);
    let free = k32!("FlsFree": fn(u32) -> i32);
    // SAFETY: our slot and callback.
    unsafe {
        let slot = alloc(gone as *const () as usize);
        assert_ne!(slot, u32::MAX);
        assert_eq!(get(slot), 0);
        assert_eq!(set(slot, 1234), 1);
        assert_eq!(get(slot), 1234);
        assert_eq!(std::thread::spawn(move || get(slot)).join().unwrap(), 0, "each thread has its own");
        assert_eq!(free(slot), 1);
        assert_eq!(FREED.load(Ordering::SeqCst), 1234);
        let again = alloc(0);
        // A slot used again starts empty, whoever had it before.
        assert_eq!(get(again), 0);
        free(again);
    }
}

#[test]
fn windows_priorities_become_mac_qos_classes() {
    use super::thread::{HostPriority, host_priority};
    // Above normal and up: the performance cores, first in line.
    assert_eq!(host_priority(15, false), HostPriority::Interactive);
    assert_eq!(host_priority(2, false), HostPriority::Interactive);
    // Normal threads: the performance cores.
    assert_eq!(host_priority(1, false), HostPriority::Initiated);
    assert_eq!(host_priority(0, false), HostPriority::Initiated);
    // Below normal may use either kind of core; lowest and idle, and any
    // thread in background mode, the efficiency cores.
    assert_eq!(host_priority(-1, false), HostPriority::Utility);
    assert_eq!(host_priority(-2, false), HostPriority::Background);
    assert_eq!(host_priority(-15, false), HostPriority::Background);
    assert_eq!(host_priority(2, true), HostPriority::Background);
}

/// What macOS really gave the thread, after `SetThreadPriority`.
#[test]
#[cfg(target_os = "macos")]
fn a_thread_runs_at_the_qos_its_priority_asks_for() {
    unsafe extern "C" {
        // <pthread/qos.h>; the libc crate does not have it.
        fn qos_class_self() -> libc::qos_class_t;
    }
    let qos = with_teb(|| {
        let set = k32!("SetThreadPriority": fn(usize, i32) -> i32);
        // SAFETY: plain calls on the calling thread.
        let read = || unsafe { qos_class_self() };
        let mut seen = Vec::new();
        // Background mode overrides the priority, and ending it gives the
        // thread its own priority's class back (normal: user-initiated).
        for priority in [2, 0, -1, -2, 0, 0x1_0000, 0x2_0000] {
            // SAFETY: as above.
            assert_eq!(unsafe { set(super::CURRENT_THREAD, priority) }, 1);
            // As numbers: the libc crate's enum has no `PartialEq`.
            seen.push(read() as u32);
        }
        seen
    });
    use libc::qos_class_t::*;
    assert_eq!(
        qos,
        [
            QOS_CLASS_USER_INTERACTIVE,
            QOS_CLASS_USER_INITIATED,
            QOS_CLASS_UTILITY,
            QOS_CLASS_BACKGROUND,
            QOS_CLASS_USER_INITIATED,
            QOS_CLASS_BACKGROUND,
            QOS_CLASS_USER_INITIATED
        ]
        .map(|q| q as u32)
    );
}

#[test]
fn completion_ports_queue_packets_and_time_out() {
    let create = k32!("CreateIoCompletionPort": fn(usize, usize, usize, u32) -> usize);
    let post = k32!("PostQueuedCompletionStatus": fn(usize, u32, usize, usize) -> i32);
    let get = k32!("GetQueuedCompletionStatus": fn(usize, *mut u32, *mut usize, *mut usize, u32) -> i32);
    let close = k32!("CloseHandle": fn(usize) -> i32);
    let (sum, timed_out, error, abandoned) = with_teb(move || {
        // SAFETY: plain calls with our own out parameters.
        unsafe {
            let port = create(super::INVALID_HANDLE_VALUE, 0, 0, 0);
            assert_ne!(port, 0);
            let posters: Vec<_> = (0..4usize)
                .map(|t| {
                    std::thread::spawn(move || {
                        for i in 0..25 {
                            assert_eq!(post(port, 1, t * 25 + i, 0), 1);
                        }
                    })
                })
                .collect();
            let (mut bytes, mut key, mut overlapped, mut sum) = (0u32, 0usize, 0usize, 0);
            for _ in 0..100 {
                assert_eq!(get(port, &mut bytes, &mut key, &mut overlapped, 5000), 1);
                sum += key;
            }
            posters.into_iter().for_each(|p| p.join().unwrap());
            let timed_out = get(port, &mut bytes, &mut key, &mut overlapped, 0) == 0 && overlapped == 0;
            let error = last_error();
            // A thread waiting on a port that is closed stops waiting.
            let waiter = std::thread::spawn(move || {
                let teb = crate::teb::attach().expect("a TEB");
                let (mut b, mut k, mut o) = (0u32, 0usize, 0usize);
                let ok = get(port, &mut b, &mut k, &mut o, 10_000);
                let e = last_error();
                drop(teb);
                (ok, e)
            });
            std::thread::sleep(Duration::from_millis(100));
            close(port);
            (sum, timed_out, error, waiter.join().unwrap())
        }
    });
    assert_eq!(sum, (0..100).sum::<usize>());
    assert!(timed_out);
    assert_eq!(error, error::WAIT_TIMEOUT);
    assert_eq!(abandoned, (0, error::ABANDONED_WAIT_0));
}

#[test]
fn file_mappings_share_memory_between_views() {
    let create = k32!("CreateFileMappingW": fn(usize, usize, u32, u32, u32, *const u16) -> usize);
    let open = k32!("OpenFileMappingW": fn(u32, i32, *const u16) -> usize);
    let map = k32!("MapViewOfFile": fn(usize, u32, u32, u32, usize) -> *mut u8);
    let unmap = k32!("UnmapViewOfFile": fn(*mut u8) -> i32);
    // SAFETY: our own mapping and views.
    with_teb(move || unsafe {
        let name = w("Local\\mac-loader-test-mapping");
        let mapping = create(super::INVALID_HANDLE_VALUE, 0, 0x04, 0, 1 << 20, name.as_ptr());
        assert_ne!(mapping, 0);
        let again = open(0xf001f, 0, name.as_ptr());
        assert_ne!(again, 0, "found by name");
        let (a, b) = (map(mapping, 0xf001f, 0, 0, 0), map(again, 0x4, 0, 0x1_0000, 0));
        assert!(!a.is_null() && !b.is_null() && a != b);
        a.add(0x1_0000 + 5).write(42);
        assert_eq!(b.add(5).read(), 42, "two views, one memory");
        assert!(map(mapping, 0x4, 0, 0x1000, 0).is_null(), "views start on 64 KiB");
        assert_eq!(last_error(), error::MAPPED_ALIGNMENT);
        assert_eq!(unmap(a), 1);
        assert_eq!(unmap(b), 1);
    });
}

#[test]
fn thread_pool_work_and_timer_queues_run_callbacks() {
    static RAN: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "win64" fn work(_instance: usize, context: usize, _work: usize) {
        RAN.fetch_add(context, Ordering::SeqCst);
    }
    unsafe extern "win64" fn tick(context: usize, fired: u8) {
        assert_eq!(fired, 1);
        RAN.fetch_add(context, Ordering::SeqCst);
    }
    let create_work = k32!("CreateThreadpoolWork": fn(usize, usize, usize) -> usize);
    let submit = k32!("SubmitThreadpoolWork": fn(usize));
    let wait_work = k32!("WaitForThreadpoolWorkCallbacks": fn(usize, i32));
    let close_work = k32!("CloseThreadpoolWork": fn(usize));
    let create_timer = k32!("CreateTimerQueueTimer": fn(*mut usize, usize, usize, usize, u32, u32, u32) -> i32);
    let delete_timer = k32!("DeleteTimerQueueTimer": fn(usize, usize, usize) -> i32);
    let (after_work, after_timer) = with_teb(move || {
        // SAFETY: our own callbacks and objects.
        unsafe {
            let w = create_work(work as *const () as usize, 1, 0);
            for _ in 0..50 {
                submit(w);
            }
            wait_work(w, 0);
            close_work(w);
            let after_work = RAN.load(Ordering::SeqCst);
            let mut timer = 0;
            assert_eq!(create_timer(&mut timer, 0, tick as *const () as usize, 1000, 1, 2, 0), 1);
            let start = Instant::now();
            while RAN.load(Ordering::SeqCst) < 3000 && start.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(1));
            }
            // INVALID_HANDLE_VALUE: wait for a running callback to end.
            assert_eq!(delete_timer(0, timer, super::INVALID_HANDLE_VALUE), 1);
            (after_work, RAN.load(Ordering::SeqCst))
        }
    });
    assert_eq!(after_work, 50);
    assert!(after_timer >= 3050, "the periodic timer fired 3 times or more: {after_timer}");
}

#[test]
fn alertable_waits_run_queued_apcs() {
    static GOT: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "win64" fn apc(data: usize) {
        GOT.store(data, Ordering::SeqCst);
    }
    let queue = k32!("QueueUserAPC": fn(usize, usize, usize) -> u32);
    let sleep_ex = k32!("SleepEx": fn(u32, i32) -> u32);
    let (plain, alertable) = with_teb(move || {
        // SAFETY: our own APC, queued for the calling thread.
        unsafe {
            assert_ne!(queue(apc as *const () as usize, super::CURRENT_THREAD, 77), 0);
            // A wait that is not alertable leaves it queued.
            let plain = sleep_ex(1, 0);
            let before = GOT.load(Ordering::SeqCst);
            (plain + before as u32, sleep_ex(u32::MAX, 1))
        }
    });
    assert_eq!(plain, 0, "not run by a plain wait");
    assert_eq!(alertable, 0xc0, "WAIT_IO_COMPLETION");
    assert_eq!(GOT.load(Ordering::SeqCst), 77);
}

/// Says it has started (its own class applied, at its start), waits to be let go, and sleeps once: where it sets
/// its own class again.
unsafe extern "win64" fn start_wait_sleep(events: usize) -> u32 {
    // SAFETY: on a thread CreateThread started; the test's two events, alive until the thread ends.
    unsafe {
        let [started, go] = *(events as *const [usize; 2]);
        k32!("SetEvent": fn(usize) -> i32)(started);
        k32!("WaitForSingleObject": fn(usize, u32) -> u32)(go, u32::MAX);
        k32!("Sleep": fn(u32))(1);
    }
    0
}

#[test]
fn open_thread_finds_threads_by_id_and_a_raise_from_outside_is_at_once_on_macos() {
    let _serial = crate::teb::tests::TLS_CALLBACKS.lock().unwrap_or_else(|e| e.into_inner());
    with_teb(|| {
        let open = k32!("OpenThread": fn(u32, i32, u32) -> usize);
        let thread_id = k32!("GetThreadId": fn(usize) -> u32);
        let current_id = k32!("GetCurrentThreadId": fn() -> u32);
        let close = k32!("CloseHandle": fn(usize) -> i32);
        let last_error = k32!("GetLastError": fn() -> u32);
        let create_event = k32!("CreateEventW": fn(usize, i32, i32, *const u16) -> usize);
        let set_event = k32!("SetEvent": fn(usize) -> i32);
        let create = k32!("CreateThread": fn(usize, usize, usize, usize, u32, *mut u32) -> usize);
        let wait = k32!("WaitForSingleObject": fn(usize, u32) -> u32);
        let set_priority = k32!("SetThreadPriority": fn(usize, i32) -> i32);
        let get_priority = k32!("GetThreadPriority": fn(usize) -> i32);
        let held = super::thread::overrides_held;
        // SAFETY: the thread runs `start_wait_sleep` on the events, which outlive it.
        unsafe {
            // Its own thread, by its id.
            let me = open(0x0200, 0, current_id());
            assert!(me != 0);
            assert_eq!(thread_id(me), current_id());
            assert_eq!(close(me), 1);
            // An id no thread has.
            assert_eq!(open(0x0200, 0, 0xFFFF_FFF0), 0);
            assert_eq!(last_error(), 87, "ERROR_INVALID_PARAMETER");

            let events = Box::new([create_event(0, 1, 0, std::ptr::null()), create_event(0, 1, 0, std::ptr::null())]);
            let mut id = 0;
            let started = create(0, 0, start_wait_sleep as *const () as usize, &*events as *const _ as usize, 0, &mut id);
            assert_eq!(wait(events[0], u32::MAX), 0);
            let other = open(0x0200, 0, id);
            assert!(other != 0 && other != started);
            assert_eq!(thread_id(other), id);
            // Lowered from outside: it lowers itself at its next wait, nothing at once.
            assert_eq!(set_priority(other, -2), 1);
            assert_eq!(held(other), 0);
            // Raised above the class it gave itself (normal, at its start): on macOS an override at once.
            assert_eq!(set_priority(other, 2), 1);
            assert_eq!(get_priority(other), 2);
            assert_eq!(held(other), usize::from(cfg!(target_os = "macos")));
            // Let go, it sets its own class (at its sleep) and ends the override itself.
            set_event(events[1]);
            assert_eq!(wait(other, u32::MAX), 0);
            assert_eq!(held(other), 0);
            close(other);
            close(started);
        }
    });
}
