//! The Windows calls of the CCOmem reader, each behind a safe function.
//!
//! This is the only crate that may read another process's memory. It finds the running
//! clients of the game, opens one with the two rights to ask about it and to read its
//! memory, and reads. It has no call that writes to another process, starts a thread in
//! one, copies a handle, or switches a privilege on.
//!
//! It also makes the local pipes through which other programs on the same PC ask for data,
//! and learns from Windows who is calling on one. And it speaks with Windows' service
//! manager, asks where two of Windows' folders are and whose a folder or a file is, makes the
//! reader's own files, and reads one number of the registry.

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

mod descriptor;
mod folder;
mod game;
mod machine;
mod own_file;
mod own_process;
mod pipe;
mod service;
mod token;

pub use folder::is_administrators_folder;
pub use game::{
    clients, Found, GameProcess, OpenError, ReadError, Region, ACCESS_LIMITED_QUERY_AND_READ,
    ACCESS_QUERY_AND_READ, GAME_CLIENT, MAX_READ,
};
pub use machine::{machine_number, program_data, program_files};
pub use own_file::{make_file, open_file};
pub use own_process::{
    is_elevated, is_local_system, keep_memory_out_of_reports, limit_library_search,
};
pub use pipe::{
    Access, Caller, Connection, Kind, Owner, PipeError, PipeServer, StopFlag, MAX_ANSWER,
    MAX_CONNECTIONS, MAX_REQUEST,
};
pub use service::{run_as_service, Service, ServiceBody, NOT_STARTED_AS_A_SERVICE};

use std::fmt;
use windows_sys::Win32::Foundation::GetLastError;

/// A Windows call that failed: which call, and the error code Windows gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinError {
    /// The name of the Windows call.
    pub call: &'static str,
    /// The error code, as Windows gives it.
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

/// The error code of the Windows call that just failed on this thread.
fn last_code() -> u32 {
    // SAFETY: the call takes nothing and reads a number that Windows keeps for this thread.
    unsafe { GetLastError() }
}

/// The error value for the Windows call that just failed on this thread.
fn last_error(call: &'static str) -> WinError {
    WinError {
        call,
        code: last_code(),
    }
}

#[cfg(test)]
mod tests {
    use super::WinError;

    #[test]
    fn an_error_names_the_call_and_the_code() {
        let error = WinError {
            call: "OpenProcess",
            code: 5,
        };
        assert_eq!(error.to_string(), "OpenProcess failed with Windows error 5");
    }
}
