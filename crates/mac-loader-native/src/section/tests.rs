use super::*;
use crate::vm::{
    MEM_COMMIT, MEM_MAPPED, MEM_PRESERVE_PLACEHOLDER, MEM_RELEASE, MEM_RESERVE, MEM_RESERVE_PLACEHOLDER,
    PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY,
};

fn read(at: usize) -> u8 {
    // SAFETY: the tests read their own views.
    unsafe { std::ptr::read_volatile(at as *const u8) }
}

fn write(at: usize, value: u8) {
    // SAFETY: the tests write their own writable views.
    unsafe { std::ptr::write_volatile(at as *mut u8, value) }
}

#[test]
fn two_views_show_the_same_bytes() {
    let section = Section::new(0x4_0000, PAGE_READWRITE).unwrap();
    let a = section.map(None, 0, 0, PAGE_READWRITE, false).unwrap();
    let b = section.map(None, 0x1_0000, 0x1_0000, PAGE_READWRITE, false).unwrap();
    assert_eq!(a % GRANULARITY, 0);
    assert_eq!(b % GRANULARITY, 0);
    write(a + 0x1_0010, 42);
    assert_eq!(read(b + 0x10), 42);
    write(b + 0x20, 43);
    assert_eq!(read(a + 0x1_0020), 43);

    let info = vm::query(b).unwrap();
    assert_eq!((info.state, info.kind, info.size, info.protect), (MEM_COMMIT, MEM_MAPPED, 0x1_0000, PAGE_READWRITE));
    // Views go with unmap, not VirtualFree.
    assert_eq!(vm::free(b, 0, MEM_RELEASE), Err(VmError::InvalidParameter));

    drop(section); // the views keep the memory
    assert_eq!(read(a + 0x1_0010), 42);
    unmap(a, false).unwrap();
    unmap(b, false).unwrap();
}

#[test]
fn views_replace_placeholders_and_leave_them_behind() {
    let section = Section::new(0x10_0000, PAGE_READWRITE).unwrap();
    let base = vm::allocate(0, 0x8_0000, MEM_RESERVE | MEM_RESERVE_PLACEHOLDER, PAGE_NOACCESS).unwrap();
    vm::free(base + 0x2_0000, 0x2_0000, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER).unwrap();

    // Not exactly a placeholder: refused.
    assert_eq!(section.map(Some(base), 0, 0x1_0000, PAGE_READWRITE, true), Err(VmError::InvalidParameter));

    let view = section.map(Some(base + 0x2_0000), 0x3_0000, 0x2_0000, PAGE_READWRITE, true).unwrap();
    assert_eq!(view, base + 0x2_0000);
    write(view + 5, 9);
    let other = section.map(None, 0x3_0000, 0x1_0000, PAGE_READONLY, false).unwrap();
    assert_eq!(read(other + 5), 9);

    unmap(view, true).unwrap();
    assert!(vm::is_placeholder(view, 0x2_0000));
    // Mapped again, the same offset shows the same bytes.
    let again = section.map(Some(view), 0x3_0000, 0x2_0000, PAGE_READWRITE, true).unwrap();
    assert_eq!(read(again + 5), 9);
    unmap(again, true).unwrap();
    unmap(other, false).unwrap();

    vm::free(base, 0x8_0000, MEM_RELEASE | vm::MEM_COALESCE_PLACEHOLDERS).unwrap();
    vm::release(base).unwrap();
}

#[test]
fn copy_on_write_views_keep_their_writes() {
    let section = Section::new(0x1_0000, PAGE_WRITECOPY).unwrap();
    assert_eq!(section.map(None, 0, 0, PAGE_READWRITE, false), Err(VmError::InvalidProtection));
    let shared = section.map(None, 0, 0, PAGE_READONLY, false).unwrap();
    let private = section.map(None, 0, 0, PAGE_WRITECOPY, false).unwrap();
    write(private, 1);
    assert_eq!(read(shared), 0);
    unmap(private, false).unwrap();
    unmap(shared, false).unwrap();
}

#[test]
fn hand_made_copy_on_write_views_start_as_the_section() {
    // The path macOS takes for shared-memory sections, tried everywhere.
    let section = Section::new(0x2_0000, PAGE_READWRITE).unwrap();
    let shared = section.map(None, 0, 0, PAGE_READWRITE, false).unwrap();
    write(shared + 0x1_0010, 7);
    // SAFETY: a hinted (not fixed) mapping of our own section.
    let copy = unsafe {
        super::map_copy(0, 0x2_0000, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE, section.raw_fd(), 0)
    }
    .unwrap();
    assert_eq!(read(copy + 0x1_0010), 7);
    write(copy + 0x1_0010, 8);
    assert_eq!(read(shared + 0x1_0010), 7);
    // SAFETY: the copy just made, outside the table.
    unsafe { libc::munmap(copy as *mut libc::c_void, 0x2_0000) };
    unmap(shared, false).unwrap();
}

#[test]
fn protection_of_views_changes_like_memory() {
    let section = Section::new(0x2_0000, PAGE_READWRITE).unwrap();
    let view = section.map(None, 0, 0, PAGE_READWRITE, false).unwrap();
    assert_eq!(vm::protect(view, 0x1000, PAGE_READONLY), Ok(PAGE_READWRITE));
    assert_eq!(vm::query(view).unwrap().protect, PAGE_READONLY);
    write(view + 0x1000, 2);
    unmap(view, false).unwrap();
}

#[test]
fn fixed_views_need_free_room() {
    let section = Section::new(0x1_0000, PAGE_READWRITE).unwrap();
    let base = vm::allocate(crate::vm::tests::region(2), 0x2_0000, MEM_RESERVE, PAGE_READWRITE).unwrap();
    assert_eq!(section.map(Some(base), 0, 0, PAGE_READWRITE, false), Err(VmError::Conflict));
    vm::release(base).unwrap();
    let view = section.map(Some(base), 0, 0, PAGE_READWRITE, false).unwrap();
    assert_eq!(view, base);
    unmap(view, false).unwrap();
}

#[test]
fn bad_parameters() {
    assert_eq!(Section::new(0, PAGE_READWRITE).unwrap_err(), VmError::InvalidParameter);
    assert_eq!(Section::new(0x1000, PAGE_NOACCESS).unwrap_err(), VmError::InvalidParameter);
    let section = Section::new(0x2_0000, PAGE_READONLY).unwrap();
    assert_eq!(section.size(), 0x2_0000);
    assert_eq!(section.map(None, 0x1000, 0, PAGE_READONLY, false), Err(VmError::InvalidParameter));
    assert_eq!(section.map(None, 0x2_0000, 0, PAGE_READONLY, false), Err(VmError::InvalidParameter));
    assert_eq!(section.map(None, 0, 0x3_0000, PAGE_READONLY, false), Err(VmError::InvalidParameter));
    assert_eq!(section.map(None, 0, 0, PAGE_READWRITE, false), Err(VmError::InvalidProtection));
}

#[test]
fn file_sections_show_the_file() {
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("mac-loader-native-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("section.bin");
    std::fs::File::create(&path).unwrap().write_all(&[7u8; 0x2000]).unwrap();
    let file = std::fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
    let section = Section::from_file(file.into(), 0, PAGE_READWRITE).unwrap();
    assert_eq!(section.size(), 0x2000);
    let view = section.map(None, 0, 0, PAGE_READWRITE, false).unwrap();
    assert_eq!(read(view + 0x1fff), 7);
    write(view, 1);
    unmap(view, false).unwrap();
    drop(section);
    assert_eq!(std::fs::read(&path).unwrap()[0], 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn anonymous_shared_memory_is_available() {
    use std::os::fd::AsRawFd;
    // The OS error, if any, is in the message: what CI on a Mac shows.
    let fd = super::anonymous().expect("anonymous shared memory");
    // SAFETY: our descriptor.
    let sized = unsafe { libc::ftruncate(fd.as_raw_fd(), 0x10_0000) };
    assert_eq!(sized, 0, "ftruncate: {}", std::io::Error::last_os_error());
}
