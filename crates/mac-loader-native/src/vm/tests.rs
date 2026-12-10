use super::*;

/// A range of address space for one test that reuses fixed addresses: high
/// enough that the kernel never hands it out unasked (it maps top-down from
/// near the end of user space), so other tests running at the same time
/// cannot take it.
pub(crate) fn region(n: usize) -> usize {
    0x3000_0000_0000 + n * 0x1_0000_0000
}

fn read(at: usize) -> u8 {
    // SAFETY: the tests read committed pages of their own allocations.
    unsafe { std::ptr::read_volatile(at as *const u8) }
}

fn write(at: usize, value: u8) {
    // SAFETY: the tests write committed, writable pages of their own allocations.
    unsafe { std::ptr::write_volatile(at as *mut u8, value) }
}

#[test]
fn reserve_commit_write_release() {
    let base = allocate(0, 0x3_0000, MEM_RESERVE, PAGE_READWRITE).unwrap();
    assert_eq!(base % GRANULARITY, 0);
    let info = query(base).unwrap();
    assert_eq!((info.state, info.size, info.allocation_base), (MEM_RESERVE, 0x3_0000, base));
    assert_eq!(info.protect, 0);

    commit(base + 0x1234, 0x10, PAGE_READWRITE).unwrap();
    let info = query(base).unwrap();
    assert_eq!((info.base, info.state, info.size), (base, MEM_RESERVE, 0x1000));
    let info = query(base + 0x1000).unwrap();
    assert_eq!((info.state, info.protect, info.size, info.kind), (MEM_COMMIT, PAGE_READWRITE, 0x1000, MEM_PRIVATE));

    write(base + 0x1234, 7);
    assert_eq!(read(base + 0x1234), 7);
    assert_eq!(read(base + 0x1fff), 0);

    release(base).unwrap();
}

#[test]
fn commit_at_zero_reserves_too() {
    let base = allocate(0, 0x2345, MEM_COMMIT, PAGE_READWRITE).unwrap();
    let info = query(base).unwrap();
    assert_eq!((info.state, info.size), (MEM_COMMIT, 0x3000));
    write(base + 0x2fff, 1);
    free(base, 0, MEM_RELEASE).unwrap();
}

#[test]
fn decommitted_pages_come_back_zeroed() {
    let base = allocate(0, 0x2_0000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).unwrap();
    write(base + 0x5000, 0xaa);
    free(base + 0x5000, 0x1000, MEM_DECOMMIT).unwrap();
    assert_eq!(query(base + 0x5000).unwrap().state, MEM_RESERVE);
    assert_eq!(query(base).unwrap().size, 0x5000);
    assert_eq!(protect(base + 0x5000, 1, PAGE_READONLY), Err(VmError::NotCommitted));
    commit(base + 0x5000, 0x1000, PAGE_READWRITE).unwrap();
    assert_eq!(read(base + 0x5000), 0);
    release(base).unwrap();
}

#[test]
fn protect_returns_the_old_protection() {
    let base = allocate(0, 0x1_0000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).unwrap();
    assert_eq!(protect(base, 0x2000, PAGE_READONLY), Ok(PAGE_READWRITE));
    assert_eq!(protect(base, 0x1000, PAGE_EXECUTE_READ), Ok(PAGE_READONLY));
    assert_eq!(query(base).unwrap().protect, PAGE_EXECUTE_READ);
    assert_eq!(query(base + 0x1000).unwrap(), BasicInfo {
        base: base + 0x1000,
        allocation_base: base,
        allocation_protect: PAGE_READWRITE,
        size: 0x1000,
        state: MEM_COMMIT,
        protect: PAGE_READONLY,
        kind: MEM_PRIVATE,
    });
    assert_eq!(query(base + 0x2000).unwrap().size, 0xe000);
    assert_eq!(read(base + 0x1000), 0);
    assert_eq!(protect(base, 0x1000, 0x3), Err(VmError::InvalidProtection));
    release(base).unwrap();
}

#[test]
fn fixed_reservations_take_their_range_or_fail() {
    let base = allocate(region(0), 0x4_0000, MEM_RESERVE, PAGE_NOACCESS).unwrap();
    assert_eq!(base, region(0));
    assert_eq!(allocate(base + 0x1_0000, 0x1_0000, MEM_RESERVE, PAGE_READWRITE), Err(VmError::Conflict));
    release(base).unwrap();
    // Free again: asked for exactly, it is given.
    let again = allocate(base + 0x1_0123, 0x1_0000, MEM_RESERVE, PAGE_READWRITE).unwrap();
    assert_eq!(again, base + 0x1_0000);
    assert_eq!(query(again).unwrap().size, 0x1_1000);
    release(again).unwrap();
    assert_eq!(release(base + 0x1_0000), Err(VmError::NotAllocated));
}

#[test]
fn release_needs_the_base() {
    let base = allocate(0, 0x2_0000, MEM_RESERVE, PAGE_READWRITE).unwrap();
    assert_eq!(release(base + 0x1000), Err(VmError::NotAtBase));
    assert_eq!(free(base, 0x1000, MEM_RELEASE), Err(VmError::InvalidParameter));
    free(base, 0x2_0000, MEM_RELEASE).unwrap();
}

#[test]
fn allocate_in_honours_the_range() {
    let lowest = 0x2000_0000_0000;
    let highest = 0x2fff_ffff_ffff;
    let base = allocate_in(lowest, highest, 0x10_0000, 0x5_0000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).unwrap();
    assert!(base >= lowest && base + 0x5_0000 <= highest + 1);
    assert_eq!(base % 0x10_0000, 0);
    write(base, 3);
    let next = allocate_in(lowest, highest, 0x10_0000, 0x5_0000, MEM_RESERVE, PAGE_READWRITE).unwrap();
    assert_ne!(next, base);
    assert!(next >= lowest);
    release(next).unwrap();
    release(base).unwrap();
}

#[test]
fn write_watch_records_the_pages_written() {
    let base = allocate(0, 0x1_0000, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE).unwrap();
    // Fresh pages have not been written.
    assert!(written(base, 0x1_0000, false).unwrap().is_empty());

    // The page is mapped read-only now: the fault handler would see this.
    assert_eq!(fault(base + 0x3010, true), Fault::Watched);
    assert_eq!(fault(base + 0x3010, true), Fault::Violation); // already dirty: not ours
    write(base + 0x3010, 9);
    assert_eq!(fault(base + 0x7000, false), Fault::Violation);
    assert_eq!(fault(base + 0x9000, true), Fault::Watched);

    assert_eq!(written(base, 0x1_0000, false).unwrap(), vec![base + 0x3000, base + 0x9000]);
    assert_eq!(written(base + 0x4000, 0x8000, true).unwrap(), vec![base + 0x9000]);
    assert_eq!(written(base, 0x1_0000, false).unwrap(), vec![base + 0x3000]);
    reset_written(base, 0x1_0000).unwrap();
    assert!(written(base, 0x1_0000, false).unwrap().is_empty());
    assert_eq!(read(base + 0x3010), 9);
    release(base).unwrap();

    let plain = allocate(0, 0x1_0000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).unwrap();
    assert_eq!(written(plain, 0x1000, false), Err(VmError::InvalidParameter));
    release(plain).unwrap();
}

#[test]
fn guard_pages_fire_once() {
    let base = allocate(0, 0x1_0000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).unwrap();
    protect(base + 0x2000, 0x1000, PAGE_READWRITE | PAGE_GUARD).unwrap();
    assert_eq!(query(base + 0x2000).unwrap().protect, PAGE_READWRITE | PAGE_GUARD);
    assert_eq!(fault(base + 0x2800, false), Fault::Guard);
    assert_eq!(query(base + 0x2000).unwrap().protect, PAGE_READWRITE);
    write(base + 0x2800, 1);
    assert_eq!(fault(base + 0x2800, false), Fault::Violation);
    assert_eq!(fault(base - 0x1000, false), Fault::Violation);
    release(base).unwrap();
}

#[test]
fn placeholders_split_join_and_replace() {
    let base = allocate(0, 0x8_0000, MEM_RESERVE | MEM_RESERVE_PLACEHOLDER, PAGE_NOACCESS).unwrap();
    assert!(is_placeholder(base, 0x8_0000));
    assert_eq!(commit(base, 0x1000, PAGE_READWRITE), Err(VmError::InvalidParameter));

    // Split [base + 0x2_0000, + 0x2_0000) out: three placeholders.
    free(base + 0x2_0000, 0x2_0000, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER).unwrap();
    assert!(is_placeholder(base, 0x2_0000));
    assert!(is_placeholder(base + 0x2_0000, 0x2_0000));
    assert!(is_placeholder(base + 0x4_0000, 0x4_0000));

    // Private memory in the middle one.
    let middle = allocate(base + 0x2_0000, 0x2_0000, MEM_RESERVE | MEM_REPLACE_PLACEHOLDER | MEM_COMMIT, PAGE_READWRITE)
        .unwrap();
    assert_eq!(middle, base + 0x2_0000);
    write(middle + 0x10, 5);
    assert_eq!(query(middle).unwrap().state, MEM_COMMIT);

    // Back to a placeholder, then joined with its neighbours.
    free(middle, 0x2_0000, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER).unwrap();
    assert!(is_placeholder(middle, 0x2_0000));
    free(base, 0x8_0000, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS).unwrap();
    assert!(is_placeholder(base, 0x8_0000));

    // Not exactly a placeholder: refused.
    assert_eq!(
        allocate(base, 0x1_0000, MEM_RESERVE | MEM_REPLACE_PLACEHOLDER, PAGE_READWRITE),
        Err(VmError::InvalidParameter)
    );
    release(base).unwrap();
}

#[test]
fn reset_keeps_pages_committed() {
    let base = allocate(0, 0x1_0000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).unwrap();
    write(base, 4);
    assert_eq!(allocate(base, 0x1000, MEM_RESET, PAGE_NOACCESS), Ok(base));
    assert_eq!(query(base).unwrap().state, MEM_COMMIT);
    write(base, 5);
    assert_eq!(read(base), 5);
    release(base).unwrap();
}

#[test]
fn free_space_reads_up_to_the_next_allocation() {
    let base = region(1);
    let second = allocate(base + 0x1_0000, 0x1_0000, MEM_RESERVE, PAGE_READWRITE).unwrap();
    let info = query(base).unwrap();
    assert_eq!((info.state, info.kind, info.allocation_base), (MEM_FREE, 0, 0));
    assert_eq!(info.size, 0x1_0000, "the free run ends at the next allocation");
    release(second).unwrap();
}

#[test]
fn error_codes() {
    assert_eq!(VmError::Conflict.ntstatus(), 0xC000_0018);
    assert_eq!(VmError::NotCommitted.win32(), 487);
    assert_eq!(VmError::NoMemory.win32(), 8);
    assert!(valid_protection(PAGE_READWRITE | PAGE_GUARD));
    assert!(!valid_protection(PAGE_READWRITE | PAGE_READONLY));
    assert!(!valid_protection(0));
}
