//! The Windows calls of the CCOmem app, each behind a safe function: hashing,
//! random bytes, the key of a PC, protected storage, the person's own folder
//! for application data, the machine's program folder, requests over HTTPS,
//! opening their browser, asking the reader over its pipe, asking about its
//! service and starting it, asking whether other programs may read through it,
//! starting this project's other programs, reading what is typed, and hearing
//! Ctrl+C.
//!
//! Nothing here needs administrator rights. No window opens but the browser
//! that [`open_browser`] is asked for, and Windows' own question that
//! [`start_reader_with_prompt`] leads to.
//! The return value of every call is checked. A call that Windows refuses
//! becomes an [`Error`] that names the call and carries the code Windows gave.
//! No error holds any of the data that was passed in.

#![deny(unsafe_op_in_unsafe_fn)]
#![deny(clippy::undocumented_unsafe_blocks)]

mod browser;
mod console;
mod folder;
mod hash;
mod http;
mod key;
mod local_time;
mod others;
mod own_process;
mod pipe;
mod programs;
mod protect;
mod random;
mod service;
mod sign_in;
#[cfg(feature = "stand-in")]
mod stand_in;
mod stop;

pub use browser::open_browser;
pub use console::{
    input_is_console, read_hidden_line, read_line, show_typing, window_closes_with_program,
};
pub use folder::{local_app_data, program_files};
pub use hash::sha256;
pub use http::{request, request_unless, Address, HttpError, Limits, Response, Step};
pub use key::{verify, Key};
pub use local_time::{local_time, LocalTime};
pub use others::others_may_read;
pub use own_process::{is_elevated, keep_memory_out_of_reports, limit_library_search};
pub use pipe::{connect, Pipe, PipeAnswer, PipeError, Trust};
pub use programs::{start_in_background, start_reader_with_prompt, start_setup, Line, SetupStep};
pub use protect::{protect, unprotect};
pub use random::random;
pub use service::{service_state, start_service, starts_with_windows, ServiceState};
pub use sign_in::{set_sign_in, sign_in_entry, SignIn};
#[cfg(feature = "stand-in")]
pub use stand_in::StandInPipe;
pub use stop::{listen_for_stop, stop_asked};

use std::fmt;

/// Why a function of this crate could not do its work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Windows refused the call. `code` is the number Windows gave for it:
    /// a status, a result code or a last-error number, whichever the call uses.
    Windows { call: &'static str, code: u32 },
    /// The call was not made, because it cannot take what it was given: data
    /// that is too long for it, or a name it has no way to carry.
    Input { call: &'static str },
    /// Windows reported success, but its answer does not have the form the
    /// call promises: a length or a marker is not the expected one.
    Answer { call: &'static str },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Windows { call, code } => write!(f, "{call} failed with code 0x{code:08X}"),
            Error::Input { call } => write!(f, "{call} cannot take what it was given"),
            Error::Answer { call } => write!(f, "{call} answered in a form it does not promise"),
        }
    }
}

impl std::error::Error for Error {}

/// What the functions of this crate give back.
pub type Result<T> = std::result::Result<T, Error>;

/// The error of a function that is not there yet: the one that Windows gives for a call it does
/// not have. Package B takes it away.
fn not_there_yet(call: &'static str) -> Error {
    const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;
    Error::Windows {
        call,
        code: ERROR_CALL_NOT_IMPLEMENTED,
    }
}

/// Turns the number a call returned into a result. For every call this crate
/// checks this way, zero is the one value that means success.
fn check(call: &'static str, status: i32) -> Result<()> {
    match status {
        0 => Ok(()),
        // The same 32 bits, read without a sign, are the code as Windows documents it.
        refused => Err(Error::Windows {
            call,
            code: refused as u32,
        }),
    }
}

/// A length as the 32-bit number that Windows calls take.
fn len32(call: &'static str, length: usize) -> Result<u32> {
    u32::try_from(length).map_err(|_| Error::Input { call })
}

/// The error for a call that reports failure through Windows' last-error
/// number. It must be asked for right after the call, before any other call.
fn last_error(call: &'static str) -> Error {
    let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
    Error::Windows {
        call,
        code: code as u32,
    }
}

/// Copies a string that Windows ended with a zero unit, without that zero.
///
/// # Safety
///
/// `start` must point to 16-bit units that are readable up to and including
/// the first zero unit, and nothing may change them while this function runs.
unsafe fn wide_text(start: *const u16) -> Vec<u16> {
    let mut length = 0;
    // SAFETY: every unit up to the first zero is readable, and the loop stops at that zero.
    while unsafe { *start.add(length) } != 0 {
        length += 1;
    }
    // SAFETY: the `length` units before the zero were just read one by one.
    unsafe { std::slice::from_raw_parts(start, length) }.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_is_success_and_the_rest_an_error() {
        assert_eq!(check("Call", 0), Ok(()));
        let refused = Error::Windows {
            call: "Call",
            code: 0x8009_0016,
        };
        assert_eq!(check("Call", 0x8009_0016_u32 as i32), Err(refused));
        assert_eq!(
            check("Call", 1),
            Err(Error::Windows {
                call: "Call",
                code: 1
            })
        );
    }

    #[test]
    fn a_length_must_fit_in_32_bits() {
        assert_eq!(len32("Call", 0), Ok(0));
        assert_eq!(len32("Call", u32::MAX as usize), Ok(u32::MAX));
        #[cfg(target_pointer_width = "64")]
        assert_eq!(
            len32("Call", u32::MAX as usize + 1),
            Err(Error::Input { call: "Call" })
        );
    }

    #[test]
    fn the_last_error_names_its_call() {
        assert!(matches!(
            last_error("Call"),
            Error::Windows { call: "Call", .. }
        ));
    }

    #[test]
    fn wide_text_stops_at_the_first_zero() {
        let units = [0x0041, 0x00e9, 0xd83d, 0xde00, 0, 0x0042, 0];
        // SAFETY: the array is readable and holds a zero.
        assert_eq!(unsafe { wide_text(units.as_ptr()) }, units[..4]);
        // SAFETY: the array is readable and starts with a zero.
        assert_eq!(unsafe { wide_text([0u16].as_ptr()) }, []);
    }

    #[test]
    fn an_error_says_which_call_and_which_code() {
        let refused = Error::Windows {
            call: "NCryptOpenKey",
            code: 0x8009_0016,
        };
        assert_eq!(
            refused.to_string(),
            "NCryptOpenKey failed with code 0x80090016"
        );
        let unfit = Error::Input { call: "BCryptHash" };
        assert_eq!(
            unfit.to_string(),
            "BCryptHash cannot take what it was given"
        );
        let odd = Error::Answer {
            call: "NCryptSignHash",
        };
        assert_eq!(
            odd.to_string(),
            "NCryptSignHash answered in a form it does not promise"
        );
    }
}
