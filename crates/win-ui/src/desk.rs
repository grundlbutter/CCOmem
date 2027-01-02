//! A desktop of their own for the tests that make windows.
//!
//! A window on it is a real one: it is shown, it takes the keyboard and its controls answer.
//! But no screen ever shows that desktop, so a person at this PC sees nothing of it, and none of
//! their windows loses the keyboard. It is gone with the test program.

use std::ptr::{null, null_mut};
use std::sync::{mpsc, OnceLock};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::System::StationsAndDesktops::{CreateDesktopW, SetThreadDesktop, HDESK};
use windows_sys::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

use crate::layout::wide;

/// All that a program may do on a desktop: `GENERIC_ALL`.
const ALL: u32 = 0x1000_0000;

/// The desktop of this test program.
fn desktop() -> HDESK {
    static MADE: OnceLock<usize> = OnceLock::new();
    let made = MADE.get_or_init(|| {
        let name = wide(&format!("CCOmem tests {}", std::process::id()));
        // SAFETY: the name ends with a zero and lives until the call returns. Everything else
        // may be left out. The handle is kept until the program ends.
        unsafe { CreateDesktopW(name.as_ptr(), null(), null(), 0, ALL, null()) }.addr()
    });
    assert_ne!(*made, 0, "Windows made no desktop for the tests");
    std::ptr::without_provenance_mut(*made)
}

/// Starts `work` on a new thread that stands on that desktop, and does not wait for it.
pub(crate) fn helper<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> thread::JoinHandle<T> {
    let desk = desktop().addr();
    thread::spawn(move || {
        // SAFETY: the thread is new and has no window yet, and the desktop is there until the
        // program ends.
        unsafe {
            let desk = std::ptr::without_provenance_mut(desk);
            assert_ne!(SetThreadDesktop(desk), 0, "the thread has its desktop");
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        work()
    })
}

/// Does `work` on a new thread that stands on that desktop, as a program that handles the
/// scaling of each screen itself. A test that is left waiting at a window fails after half a
/// minute.
pub(crate) fn on_a_desk<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, wait) = mpsc::channel();
    let thread = helper(move || {
        let _ = done.send(work());
    });
    match wait.recv_timeout(Duration::from_secs(30)) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Disconnected) => match thread.join() {
            Err(why) => std::panic::resume_unwind(why),
            Ok(()) => unreachable!("the work ended without a result"),
        },
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("a window is left open"),
    }
}

/// No window of a test ever comes to the desktop that the person at this PC sees.
#[test]
fn the_desk_is_not_the_one_of_the_person() {
    use windows_sys::Win32::System::StationsAndDesktops::{
        GetThreadDesktop, GetUserObjectInformationW, UOI_NAME,
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    let name = on_a_desk(|| {
        let mut name = [0u16; 128];
        // SAFETY: the call writes at most as many bytes as `name` has.
        unsafe {
            let desk = GetThreadDesktop(GetCurrentThreadId());
            let size = size_of_val(&name) as u32;
            GetUserObjectInformationW(desk, UOI_NAME, name.as_mut_ptr().cast(), size, null_mut());
        }
        String::from_utf16_lossy(&name)
    });

    assert!(name.starts_with("CCOmem tests "), "{name:?}");
}
