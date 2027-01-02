//! The Windows calls of the CCOmem setup program, each behind a safe function.
//!
//! Every function that changes something on the PC takes the place as a value: a path, a key
//! of the registry, the name of a service. The real program passes the real places, which it
//! asks Windows for, and a test passes a place of its own. No function reads the environment
//! and none starts a command shell.
//!
//! One function asks Windows for administrator rights: [`run_elevated`]. No test calls it.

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

mod access;
mod console;
mod files;
mod known;
mod own_process;
mod programs;
mod registry;
mod rights;
mod service;
#[cfg(feature = "testkit")]
pub mod testkit;
mod text;
mod tree;
mod working;

pub use access::{
    inspect, make_protected_folder, put_access_list, FolderOwner, Inspected, NewOwner, Who,
};
pub use console::attach_parent_console;
pub use files::{
    exists, holds_only, in_use, is_held, mark_for_removal_at_restart, read_whole,
    remove_empty_folder, remove_file, replace, same_file, stays_in_use, write_new, HeldFile,
};
pub use known::{
    local_app_data_folder, own_file, program_data_folder, program_folder, system_folder,
};
pub use own_process::{is_elevated, keep_memory_out_of_reports, limit_library_search};
pub use programs::{start_program, Started, Window};
pub use registry::{
    add_to_search_path, has_uninstall_entry, remove_from_search_path, remove_raw_key,
    remove_uninstall_entry, set_raw, set_sign_in_entry, write_uninstall_entry, Root,
    UninstallEntry,
};
pub use rights::{elevate_request, run_elevated, ElevateError, ElevateRequest};
pub use service::{
    create_or_change, remove, service_start, service_state, start_and_wait, stop_and_wait,
    ServiceConfig, ServiceStart, ServiceState, SERVICE_NUMBERS,
};
pub use tree::{remove_tree, Limits, Removed};
pub use working::Working;

use std::fmt;

use windows_sys::Win32::Foundation::{GetLastError, WIN32_ERROR};

/// A Windows call that failed: which call, and the error number Windows gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinError {
    /// The name of the Windows call.
    pub call: &'static str,
    /// The error number, as Windows gives it, or [`NO_NUMBER`].
    pub code: u32,
}

/// Stands for the number where no call failed: with what Windows gave, setup does not go on.
pub const NO_NUMBER: u32 = 0;

impl fmt::Display for WinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            NO_NUMBER => write!(f, "setup does not go on with {}", self.call),
            code => write!(f, "{} failed with Windows error {code}", self.call),
        }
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

/// The outcome of a Windows call that gives its error number back by itself.
fn check(call: &'static str, code: WIN32_ERROR) -> Result<()> {
    match code {
        0 => Ok(()),
        code => Err(WinError { call, code }),
    }
}

#[cfg(test)]
mod tests {
    use super::{WinError, NO_NUMBER};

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
        let held_back = WinError {
            call: "RegSetValueExW",
            code: NO_NUMBER,
        };
        assert_eq!(
            held_back.to_string(),
            "setup does not go on with RegSetValueExW"
        );
    }
}
