//! What this crate says about, and asks for, the program that calls it. Here that program is
//! this test, so these tests have a file, and a process, of their own: the second one changes
//! where the whole process finds libraries.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use ccomem_win_setup::{is_elevated, keep_memory_out_of_reports, limit_library_search};
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::ErrorReporting::{WerGetFlags, WER_FAULT_REPORTING_FLAG_NOHEAP};
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Windows' system folder, where its own programs and libraries are.
fn system_folder() -> PathBuf {
    let windows = std::env::var_os("SystemRoot").expect("Windows says where it is");
    PathBuf::from(windows).join("System32")
}

/// What Windows' own program `whoami` prints about this test's rights. It opens no window.
fn whoami(word: &str) -> String {
    /// Start the program without a console window of its own.
    const NO_WINDOW: u32 = 0x0800_0000;

    let output = Command::new(system_folder().join("whoami.exe"))
        .arg(word)
        .stdin(Stdio::null())
        .creation_flags(NO_WINDOW)
        .output()
        .expect("whoami can be started");
    assert!(output.status.success(), "whoami ended with an error");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn elevated_is_what_whoami_says() {
    // Windows marks a program that runs with administrator rights with one of these two
    // labels: "high" and "system".
    let groups = whoami("/groups");
    let high = groups.contains("S-1-16-12288") || groups.contains("S-1-16-16384");

    assert_eq!(is_elevated(), Ok(high));
}

#[test]
fn memory_is_kept_out_of_reports() {
    assert_eq!(keep_memory_out_of_reports(), Ok(()));

    let mut flags = 0;
    // SAFETY: the first call only gives the fixed value that means "this process", and `flags`
    // is a place for one number.
    let told = unsafe { WerGetFlags(GetCurrentProcess(), &mut flags) };
    assert_eq!(told, 0, "ask for the settings");
    assert_ne!(flags & WER_FAULT_REPORTING_FLAG_NOHEAP, 0);
    // Asking twice is fine.
    assert_eq!(keep_memory_out_of_reports(), Ok(()));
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

/// A copy of a small library of Windows, under a new name, next to this test program. It is
/// removed when the test ends, also when the test fails.
struct Planted(PathBuf);

impl Planted {
    fn new(name: &str) -> Planted {
        let here = std::env::current_exe().expect("the test knows its own file");
        let planted = Planted(here.with_file_name(name));
        std::fs::copy(system_folder().join("version.dll"), &planted.0)
            .expect("the library can be copied");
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

    assert_eq!(limit_library_search(), Ok(()));

    assert!(!loads(&name), "a library next to the program was loaded");
    assert!(
        loads("version.dll"),
        "a library of the system folder is not found"
    );
    // Asking twice is fine.
    assert_eq!(limit_library_search(), Ok(()));
    assert!(!loads(&name), "a library next to the program was loaded");

    let place = planted.0.clone();
    drop(planted);
    assert!(!place.exists());
}
