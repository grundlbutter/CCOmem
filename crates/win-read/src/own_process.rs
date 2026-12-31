//! About the program that calls: its rights, and two things it asks of Windows at its start.

use crate::token::Token;
use crate::{last_error, Result, WinError};
use std::os::windows::io::BorrowedHandle;
use windows_sys::Win32::System::ErrorReporting::{WerSetFlags, WER_FAULT_REPORTING_FLAG_NOHEAP};
use windows_sys::Win32::System::LibraryLoader::{
    SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// The security identifier of the Windows account LocalSystem.
const LOCAL_SYSTEM: &str = "S-1-5-18";

/// The access token of this program.
fn own_token() -> Result<Token> {
    // SAFETY: the call takes nothing and gives the fixed value that always means "this
    // process". It is valid for as long as the program runs and is never closed.
    let this_process = unsafe { BorrowedHandle::borrow_raw(GetCurrentProcess()) };
    Token::open(this_process)
}

/// Whether this program runs with administrator rights.
pub fn is_elevated() -> Result<bool> {
    own_token()?.elevated()
}

/// Whether this program runs as the Windows account LocalSystem, as a service does.
pub fn is_local_system() -> Result<bool> {
    Ok(own_token()?.user()? == LOCAL_SYSTEM)
}

/// Tells Windows to load libraries for this program from the system folder only, and not
/// from the folder the program is in or the one it was started in. Every program of this
/// project calls this first.
pub fn limit_library_search() -> Result<()> {
    // SAFETY: the call takes one number and no memory.
    let set = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if set == 0 {
        return Err(last_error("SetDefaultDllDirectories"));
    }
    Ok(())
}

/// Asks Windows' error reporting to leave this program's heap memory out of the report it
/// makes when the program fails. That is where the reader holds the bytes it read from the
/// game.
pub fn keep_memory_out_of_reports() -> Result<()> {
    // SAFETY: the call takes one number and no memory.
    let result = unsafe { WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP) };
    // Windows answers this call with a number that is negative when it failed.
    if result < 0 {
        return Err(WinError {
            call: "WerSetFlags",
            code: result as u32,
        });
    }
    Ok(())
}
