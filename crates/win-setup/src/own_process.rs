//! About the program that calls: what it asks of Windows first, and its rights.

use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{from_mut, null_mut};

use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::ErrorReporting::{WerSetFlags, WER_FAULT_REPORTING_FLAG_NOHEAP};
use windows_sys::Win32::System::LibraryLoader::{
    SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::{last_error, Result, WinError};

/// Tells Windows to load libraries for this program from the system folder only, and not
/// from the folder the program is in or the one it was started in. The setup program calls
/// this first, before any other call.
pub fn limit_library_search() -> Result<()> {
    // SAFETY: the call takes one number and no memory.
    let set = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if set == 0 {
        return Err(last_error("SetDefaultDllDirectories"));
    }
    Ok(())
}

/// Asks Windows' error reporting to leave this program's heap memory out of the report it may
/// make when the program fails. That is where the setup program holds what it read from the
/// person's settings.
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

/// The token of this process: Windows' record of who runs it, and with which rights.
pub(crate) fn own_token(access: u32) -> Result<OwnedHandle> {
    let mut handle = null_mut();
    // SAFETY: the first call takes nothing and gives the fixed value that always means "this
    // process", which is never closed. `handle` is a place for one handle.
    let opened = unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut handle) };
    if opened == 0 {
        return Err(last_error("OpenProcessToken"));
    }
    // SAFETY: Windows just gave out this handle and nothing else holds it, so this value
    // alone closes it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// Whether this program runs with administrator rights.
pub fn is_elevated() -> Result<bool> {
    let token = own_token(TOKEN_QUERY)?;

    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut filled = 0;
    // SAFETY: the token is open. `elevation` may be written and is as long as the length
    // given. `filled` is a place for one number.
    let got = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            from_mut(&mut elevation).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut filled,
        )
    };
    if got == 0 {
        return Err(last_error("GetTokenInformation"));
    }
    Ok(elevation.TokenIsElevated != 0)
}
