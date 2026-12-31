//! The Windows calls of the CCOmem setup program, each behind a safe function.
//!
//! So far there are three: what the program asks of Windows first of all, whether it runs
//! with administrator rights, and how a program without a console of its own comes to print
//! at the console it was started from.
//!
//! Nothing here asks Windows for administrator rights, and nothing here changes anything on
//! the PC outside the program that calls.

#![warn(missing_docs)]
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod console;
mod own_process;
#[cfg(feature = "testkit")]
pub mod testkit;

pub use console::attach_parent_console;
pub use own_process::{is_elevated, limit_library_search};

use std::fmt;

use windows_sys::Win32::Foundation::GetLastError;

/// A Windows call that failed: which call, and the error number Windows gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinError {
    /// The name of the Windows call.
    pub call: &'static str,
    /// The error number, as Windows gives it.
    pub code: u32,
}

impl fmt::Display for WinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed with Windows error {}", self.call, self.code)
    }
}

impl std::error::Error for WinError {}

/// What most functions of this crate give back.
pub type Result<T> = std::result::Result<T, WinError>;

/// The error value for the Windows call that just failed on this thread.
fn last_error(call: &'static str) -> WinError {
    // SAFETY: the call takes nothing and reads a number that Windows keeps for this thread.
    let code = unsafe { GetLastError() };
    WinError { call, code }
}

#[cfg(test)]
mod tests {
    use super::WinError;

    #[test]
    fn an_error_names_the_call_and_the_number() {
        let error = WinError {
            call: "OpenProcessToken",
            code: 5,
        };

        assert_eq!(
            error.to_string(),
            "OpenProcessToken failed with Windows error 5"
        );
    }
}
