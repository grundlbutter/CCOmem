//! Hearing that the person wants the program to end: Ctrl+C, Ctrl+Break, or
//! the console window being closed.

use crate::{last_error, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::core::BOOL;
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

/// Whether the person asked the program to end. It never becomes `false` again.
static ASKED: AtomicBool = AtomicBool::new(false);

/// What Windows calls, on a thread of its own, when one of these things
/// happens. It says "taken care of", so Ctrl+C does not end the program at
/// once and the program can finish what it is writing.
unsafe extern "system" fn heard(_which: u32) -> BOOL {
    ASKED.store(true, Ordering::Relaxed);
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
