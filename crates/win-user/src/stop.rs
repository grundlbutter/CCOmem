//! Hearing that the person wants the program to end: Ctrl+C, Ctrl+Break, or
//! the console window being closed.

use crate::{last_error, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows_sys::core::BOOL;
use windows_sys::Win32::System::Console::{SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_C_EVENT};

/// Whether the person asked the program to end. It never becomes `false` again.
static ASKED: AtomicBool = AtomicBool::new(false);

/// What Windows calls, on a thread of its own, when one of these things
/// happens. It says "taken care of", so Ctrl+C does not end the program at
/// once and the program can finish what it is writing. When the console closes,
/// Windows ends the program as soon as this comes back, and after 5 seconds in
/// any case. So this does not come back before the program had that time.
unsafe extern "system" fn heard(which: u32) -> BOOL {
    ASKED.store(true, Ordering::Relaxed);
    if !matches!(which, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
        std::thread::sleep(Duration::from_secs(5));
    }
    1
}

/// From now on Ctrl+C only makes [`stop_asked`] say `true`.
pub fn listen_for_stop() -> Result<()> {
    // SAFETY: the handler is a function of this program that lives as long as it, and it touches one atomic flag only.
    if unsafe { SetConsoleCtrlHandler(Some(heard), 1) } == 0 {
        return Err(last_error("SetConsoleCtrlHandler"));
    }
    Ok(())
}

/// Whether the person asked the program to end.
pub fn stop_asked() -> bool {
    ASKED.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_is_heard_and_kept() {
        assert_eq!(listen_for_stop(), Ok(()));
        assert!(!stop_asked());
        // SAFETY: the handler takes any number and touches one flag.
        assert_eq!(unsafe { heard(0) }, 1);
        assert!(stop_asked());
    }
}
