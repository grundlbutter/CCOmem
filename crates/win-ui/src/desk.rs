//! A desktop of its own for each test that makes windows, and for who makes pictures of them.
//!
//! A window on it is a real one: it is shown, it takes the keyboard and its controls answer.
//! But no screen ever shows that desktop, so a person at this PC sees nothing of it, and none of
//! their windows loses the keyboard. It is gone when the work on it is done.

use std::ptr::{null, without_provenance_mut};
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, SetThreadDesktop, HDESK};
use windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext;

use crate::layout::wide;

#[link(name = "user32")]
unsafe extern "system" {
    /// `windows-sys` has this call only together with the types for the rights of users. Here
    /// that one place stays empty.
    fn CreateDesktopW(
        name: *const u16,
        device: *const u16,
        mode: *const u8,
        flags: u32,
        access: u32,
        rights: *const u8,
    ) -> HDESK;
}

/// All that a program may do on a desktop: `GENERIC_ALL`.
const ALL: u32 = 0x1000_0000;

/// Minus four: how Windows calls a program that handles the scaling of each screen itself, in
/// the second version of it.
const EACH_SCREEN: usize = usize::MAX - 3;

/// Starts `work` on a new thread that stands on this desktop, as a program that handles the
/// scaling of each screen itself.
fn start<T: Send + 'static>(
    desk: usize,
    work: impl FnOnce() -> T + Send + 'static,
) -> thread::JoinHandle<T> {
    thread::spawn(move || {
        // SAFETY: the thread is new and has no window yet, and the desktop is there until the
        // thread has ended.
        unsafe {
            assert_ne!(SetThreadDesktop(without_provenance_mut(desk)), 0);
            SetThreadDpiAwarenessContext(without_provenance_mut(EACH_SCREEN));
        }
        work()
    })
}

/// Does `work` on a new thread and a new desktop. Work that is left waiting at a window fails
/// after half a minute.
///
/// There is one such desktop at a time. Windows makes the windows of all programs one after
/// the other, so many at once would only wait for each other, and the person's own programs
/// with them.
pub(crate) fn on_a_desk<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    static NUMBER: Mutex<u32> = Mutex::new(0);
    let mut number = NUMBER.lock().unwrap_or_else(|broken| broken.into_inner());
    *number += 1;
    let name = wide(&format!("CCOmem {} {number}", std::process::id()));
    // SAFETY: the name ends with a zero and lives until the call returns. Everything else may
    // be left out.
    let desk = unsafe { CreateDesktopW(name.as_ptr(), null(), null(), 0, ALL, null()) };
    assert!(!desk.is_null(), "Windows made no desktop");

    let (done, wait) = mpsc::channel();
    let thread = start(desk.addr(), move || {
        let _ = done.send(work());
    });
    let result = wait.recv_timeout(Duration::from_secs(30));
    let waits = matches!(result, Err(mpsc::RecvTimeoutError::Timeout));
    assert!(!waits, "a window is left open");
    let ended = thread.join();
    // SAFETY: the thread that stood on the desktop has ended, and its windows with it.
    unsafe { CloseDesktop(desk) };
    match (result, ended) {
        (Ok(result), _) => result,
        (Err(_), Err(why)) => std::panic::resume_unwind(why),
        (Err(_), Ok(())) => unreachable!("the work ended without a result"),
    }
}

/// Starts `work` on another thread, which stands on the desktop of this one.
#[cfg(test)]
pub(crate) fn helper<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> thread::JoinHandle<T> {
    use windows_sys::Win32::System::StationsAndDesktops::GetThreadDesktop;

    // SAFETY: the calls take numbers. The desktop is the one of this thread, which waits for
    // the other one.
    let desk = unsafe { GetThreadDesktop(GetCurrentThreadId()) };
    start(desk.addr(), work)
}

#[cfg(test)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

/// No window of a test ever comes to the desktop that the person at this PC sees.
#[test]
fn the_desk_is_not_the_one_of_the_person() {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::StationsAndDesktops::{
        GetThreadDesktop, GetUserObjectInformationW, UOI_NAME,
    };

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

    assert!(name.starts_with("CCOmem "), "{name:?}");
}
