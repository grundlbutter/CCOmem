//! About the program that calls: where it takes libraries from, and its rights.

use crate::{check, last_error, len32, Result};
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{from_mut, null_mut};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TokenElevationType, TokenElevationTypeFull,
    TOKEN_ELEVATION, TOKEN_ELEVATION_TYPE, TOKEN_INFORMATION_CLASS, TOKEN_QUERY,
};
use windows_sys::Win32::System::ErrorReporting::{WerSetFlags, WER_FAULT_REPORTING_FLAG_NOHEAP};
use windows_sys::Win32::System::LibraryLoader::{
    SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// From now on Windows looks for a library that is loaded by its name in its
/// own system folder only, and not in the folder of the program or in the one
/// it was started from. A program calls this before anything else.
pub fn limit_library_search() -> Result<()> {
    // SAFETY: the call takes one number and no memory.
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        return Err(last_error("SetDefaultDllDirectories"));
    }
    Ok(())
}

/// Asks Windows' error reporting to leave this program's heap memory out of
/// the report it may make when the program fails. That is where the app holds
/// the lists of the person's characters and the key of Home Assistant.
pub fn keep_memory_out_of_reports() -> Result<()> {
    // SAFETY: the call takes one number and no memory.
    let result = unsafe { WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP) };
    // Windows answers this call with a number that is negative when it failed.
    if result < 0 {
        return check("WerSetFlags", result);
    }
    Ok(())
}

/// The token of this process: Windows' record of who runs it, and with which
/// rights.
pub(crate) fn own_token(access: u32) -> Result<OwnedHandle> {
    let mut token = null_mut();
    // SAFETY: the first call gives a fixed value that means "this process" and is never closed, and `token` is a place for one handle.
    if unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut token) } == 0 {
        return Err(last_error("OpenProcessToken"));
    }
    // SAFETY: Windows just gave out this handle, and nothing else holds or closes it.
    Ok(unsafe { OwnedHandle::from_raw_handle(token) })
}

/// Whether this program runs with administrator rights.
pub fn is_elevated() -> Result<bool> {
    const { assert!(size_of::<TOKEN_ELEVATION>() == size_of::<u32>()) };
    Ok(own_number(TokenElevation)? != 0)
}

/// Whether this program runs with administrator rights that Windows gave after a question: the
/// person has ordinary rights otherwise. It is `false` where Windows does not ask at all, for
/// every program of an administrator has those rights there.
pub fn rights_were_asked_for() -> Result<bool> {
    const { assert!(size_of::<TOKEN_ELEVATION_TYPE>() == size_of::<u32>()) };
    Ok(own_number(TokenElevationType)? == TokenElevationTypeFull as u32)
}

/// What Windows' record of this process says of `what`, which is one number.
fn own_number(what: TOKEN_INFORMATION_CLASS) -> Result<u32> {
    const CALL: &str = "GetTokenInformation";
    let token = own_token(TOKEN_QUERY)?;
    let mut number: u32 = 0;
    let length = len32(CALL, size_of::<u32>())?;
    let mut filled = 0;
    // SAFETY: the token is open, `number` is writable for the length given, and `filled` is a place for one number.
    let told = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            what,
            from_mut(&mut number).cast(),
            length,
            &mut filled,
        )
    };
    if told == 0 {
        return Err(last_error(CALL));
    }
    Ok(number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::ErrorReporting::WerGetFlags;

    #[test]
    fn the_library_search_can_be_limited() {
        assert_eq!(limit_library_search(), Ok(()));
        // What is loaded by name after that still comes from Windows' folder.
        assert!(crate::protect(b"made up").is_ok());
    }

    #[test]
    fn memory_is_kept_out_of_reports() {
        assert_eq!(keep_memory_out_of_reports(), Ok(()));
        let mut flags = 0;
        // SAFETY: the first call gives a fixed value that means "this process", and `flags` is a place for one number.
        let told = unsafe { WerGetFlags(GetCurrentProcess(), &mut flags) };
        assert_eq!(told, 0);
        assert_ne!(flags & WER_FAULT_REPORTING_FLAG_NOHEAP, 0);
        // Asking twice is fine.
        assert_eq!(keep_memory_out_of_reports(), Ok(()));
    }

    #[test]
    fn the_rights_are_told() {
        // Which it is depends on who runs the tests, and it does not change.
        assert_eq!(is_elevated().unwrap(), is_elevated().unwrap());
        // Who was asked for rights has them.
        assert!(is_elevated().unwrap() || !rights_were_asked_for().unwrap());
    }
}
