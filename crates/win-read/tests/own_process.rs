//! What this crate says about, and asks for, the program that calls it. Here that program
//! is this test, so these tests have a file, and a process, of their own.

mod common;

use ccomem_win_read::{
    is_elevated, is_local_system, keep_memory_out_of_reports, limit_library_search,
};
use common::{own_user, system_folder, whoami};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::ErrorReporting::{WerGetFlags, WER_FAULT_REPORTING_FLAG_NOHEAP};
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

#[test]
fn elevated_is_what_whoami_says() {
    // Windows marks a program that runs with administrator rights with one of these two
    // labels: "high" and "system".
    let groups = whoami("/groups");
    let high = groups.contains("S-1-16-12288") || groups.contains("S-1-16-16384");
    assert_eq!(is_elevated().unwrap(), high);
}

#[test]
fn local_system_is_what_whoami_says() {
    assert_eq!(is_local_system().unwrap(), own_user() == "S-1-5-18");
}

/// What Windows answers when no setting was ever made for a program.
const NOT_FOUND: i32 = 0x8007_0490_u32 as i32;

/// The settings of Windows' error reporting for this test program. None is 0.
fn report_flags() -> u32 {
    let mut flags = 0;
    // SAFETY: the first call only gives the fixed value that means "this process"; the
    // second is given that and a place for one number.
    let result = unsafe { WerGetFlags(GetCurrentProcess(), &mut flags) };
    if result == NOT_FOUND {
        return 0;
    }
    assert_eq!(result, 0, "ask for the settings");
    flags
}

#[test]
fn memory_is_kept_out_of_reports() {
    assert_eq!(report_flags() & WER_FAULT_REPORTING_FLAG_NOHEAP, 0);
    keep_memory_out_of_reports().unwrap();
    assert_ne!(report_flags() & WER_FAULT_REPORTING_FLAG_NOHEAP, 0);
    // Asking twice is fine.
    keep_memory_out_of_reports().unwrap();
    assert_ne!(report_flags() & WER_FAULT_REPORTING_FLAG_NOHEAP, 0);
}

/// Whether Windows finds and loads a library that is asked for by its bare file name.
fn loads(name: &str) -> bool {
    let name: Vec<u16> = OsStr::new(name).encode_wide().chain([0]).collect();
    // SAFETY: `name` is a UTF-16 string that ends with a zero.
    let library = unsafe { LoadLibraryW(name.as_ptr()) };
    if library.is_null() {
        return false;
    }
    // SAFETY: the handle is the one that was just loaded, and it is let go of once.
    assert_ne!(unsafe { FreeLibrary(library) }, 0);
    true
}

/// A copy of a small library of Windows, under a new name, next to this test program.
struct Planted(PathBuf);

impl Planted {
    fn new(name: &str) -> Planted {
        let here = std::env::current_exe().unwrap();
        let planted = Planted(here.with_file_name(name));
        std::fs::copy(system_folder().join("version.dll"), &planted.0).unwrap();
        planted
    }
}

impl Drop for Planted {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn libraries_come_from_the_system_folder() {
    let name = format!("ccomem-test-{}.dll", std::process::id());
    let planted = Planted::new(&name);
    assert!(
        loads(&name),
        "before, a library next to the program is found"
    );
    limit_library_search().unwrap();
    assert!(!loads(&name), "a library next to the program was loaded");
    assert!(
        loads("version.dll"),
        "a library of the system folder is not found"
    );
    drop(planted);
    assert!(!std::env::current_exe()
        .unwrap()
        .with_file_name(&name)
        .exists());
}
