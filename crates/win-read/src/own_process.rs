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

#[cfg(test)]
mod tests {
    use super::LOCAL_SYSTEM;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, WinLocalServiceSid, WinLocalSystemSid, SECURITY_MAX_SID_SIZE,
        WELL_KNOWN_SID_TYPE,
    };

    /// The security identifier that Windows itself makes for one of its own accounts, as
    /// the text that Windows itself writes for it.
    fn identifier_of(account: WELL_KNOWN_SID_TYPE) -> String {
        let mut identifier = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
        let mut size = SECURITY_MAX_SID_SIZE;
        // SAFETY: `identifier` may be written, is as large as any security identifier and
        // aligned for one, and `size` says how many bytes it has.
        let made = unsafe {
            CreateWellKnownSid(
                account,
                null_mut(),
                identifier.as_mut_ptr().cast(),
                &mut size,
            )
        };
        assert_ne!(made, 0, "make the identifier");

        let mut text = null_mut();
        // SAFETY: Windows just wrote a whole security identifier into `identifier`, and
        // `text` is a place for one pointer.
        let converted =
            unsafe { ConvertSidToStringSidW(identifier.as_mut_ptr().cast(), &mut text) };
        assert_ne!(converted, 0, "write the identifier as text");
        // SAFETY: Windows put a UTF-16 string that ends with a zero at `text`, so every
        // unit up to that zero may be read.
        let written = unsafe {
            let mut len = 0;
            while *text.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
        };
        // SAFETY: Windows gave this pointer out to be freed with this call, and it is
        // freed once: nothing uses it after this line.
        let freed = unsafe { LocalFree(text.cast()) }.is_null();
        assert!(freed, "free the text");
        written
    }

    #[test]
    fn local_system_is_what_windows_calls_it() {
        assert_eq!(LOCAL_SYSTEM, identifier_of(WinLocalSystemSid));
        // And not the one of an account with a name much like it.
        assert_ne!(LOCAL_SYSTEM, identifier_of(WinLocalServiceSid));
    }
}
