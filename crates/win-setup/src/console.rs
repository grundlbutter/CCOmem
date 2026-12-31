//! Printing at the console that the program was started from.

use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ACCESS_DENIED, ERROR_GEN_FAILURE, ERROR_INVALID_HANDLE,
    ERROR_INVALID_PARAMETER, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_UNKNOWN};
use windows_sys::Win32::System::Console::{
    AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_HANDLE,
    STD_OUTPUT_HANDLE,
};

use crate::{last_error, Result, WinError};

/// Lets a program that has no console of its own print at the console of the program that
/// started it. Afterwards its standard output and its error output go to that console.
///
/// An output that the program was given at its start, a pipe or a file, stays what it is:
/// only an output that leads nowhere is pointed at the console. So a person who sends the
/// output into a file gets it in the file, and still sees a refusal at the console.
///
/// Gives `true` when the program is at that console now. Gives `false` when nothing was
/// done: both outputs were given already, or there is no console to be had, because the
/// program that started this one has none or has ended.
pub fn attach_parent_console() -> Result<bool> {
    let outputs = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| (which, given(which)));
    if outputs.iter().all(|(_, handle)| handle.is_some()) {
        return Ok(false);
    }

    // SAFETY: the call takes one number and no memory.
    let attached = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    if attached == 0 {
        // SAFETY: the call takes nothing and reads a number that Windows keeps for this
        // thread.
        let code = unsafe { GetLastError() };
        return match code {
            // The program that started this one has no console, or is gone, or this program
            // is at a console already. None of these is a failure: there is nothing to do.
            ERROR_INVALID_HANDLE
            | ERROR_INVALID_PARAMETER
            | ERROR_GEN_FAILURE
            | ERROR_ACCESS_DENIED => Ok(false),
            code => Err(WinError {
                call: "AttachConsole",
                code,
            }),
        };
    }

    // Taking the console pointed both outputs at it. One that was given goes back to where
    // it led.
    for (which, handle) in outputs {
        if let Some(handle) = handle {
            // SAFETY: the handle is the one Windows named for this output a moment ago, and
            // nothing has closed it since.
            let set = unsafe { SetStdHandle(which, handle) };
            if set == 0 {
                return Err(last_error("SetStdHandle"));
            }
        }
    }
    Ok(true)
}

/// The handle of one of the outputs, when the program was given one that leads somewhere.
/// An output that Windows cannot name counts as not given.
fn given(which: STD_HANDLE) -> Option<HANDLE> {
    // SAFETY: the call takes one number and no memory.
    let handle = unsafe { GetStdHandle(which) };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: the call only asks what kind of thing a handle leads to, and says "unknown"
    // for a value that is no open handle.
    let kind = unsafe { GetFileType(handle) };
    (kind != FILE_TYPE_UNKNOWN).then_some(handle)
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};

    use super::{attach_parent_console, given};

    /// A test program gets both its outputs from the program that runs the tests. So there
    /// is nothing to do, and both stay what they were.
    #[test]
    fn outputs_that_were_given_stay() {
        let before = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| {
            // SAFETY: the call takes one number and no memory.
            unsafe { GetStdHandle(which) }
        });
        if given(STD_OUTPUT_HANDLE).is_none() || given(STD_ERROR_HANDLE).is_none() {
            println!("skipped: this test program was started without an output");
            return;
        }

        assert_eq!(attach_parent_console(), Ok(false));

        let after = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| {
            // SAFETY: the call takes one number and no memory.
            unsafe { GetStdHandle(which) }
        });
        assert_eq!(before, after);
    }
}
