//! An access token: which user a process runs as, and whether with administrator rights.
//! A token is opened with the one right to ask about it.

use crate::{last_error, Result};
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::ptr::{from_mut, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TokenUser, PSID, SECURITY_MAX_SID_SIZE, TOKEN_ELEVATION,
    TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::System::Threading::{GetCurrentThread, OpenProcessToken, OpenThreadToken};

/// An open access token. Closing happens when the value is dropped.
pub(crate) struct Token(OwnedHandle);

/// The text of a security identifier.
///
/// # Safety
///
/// `identifier` leads to a security identifier that Windows wrote, and that stays there for
/// as long as this runs.
pub(crate) unsafe fn identifier_text(identifier: PSID) -> Result<String> {
    let mut text = null_mut();
    // SAFETY: the caller vouches for the identifier. `text` is a place for one pointer.
    let converted = unsafe { ConvertSidToStringSidW(identifier, &mut text) };
    if converted == 0 {
        return Err(last_error("ConvertSidToStringSidW"));
    }
    // SAFETY: Windows put a UTF-16 string that ends with a zero at `text`, so every unit up
    // to that zero may be read. Nothing else points at it.
    let user = unsafe {
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
    };
    // SAFETY: Windows gave this pointer out to be freed with this call, and it is freed
    // once: nothing uses it after this line.
    let freed = unsafe { LocalFree(text.cast()) }.is_null();
    // The call gives back nothing when it has freed the memory.
    if !freed {
        return Err(last_error("LocalFree"));
    }
    Ok(user)
}

/// Room for what Windows says about the user of a token: a fixed part, and after it the
/// security identifier that the fixed part points to.
#[repr(C)]
struct UserBuffer {
    user: TOKEN_USER,
    _identifier: [u8; SECURITY_MAX_SID_SIZE as usize],
}

impl Token {
    /// Opens the token of a process.
    pub(crate) fn open(process: BorrowedHandle<'_>) -> Result<Token> {
        let mut handle = null_mut();
        // SAFETY: the process handle is open for as long as it is borrowed, and `handle` is
        // a place for one handle.
        let opened = unsafe { OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &mut handle) };
        if opened == 0 {
            return Err(last_error("OpenProcessToken"));
        }
        // SAFETY: Windows just gave out this handle and nothing else holds it, so this
        // value alone closes it.
        Ok(Token(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    /// Opens the token that this thread acts with at the moment. A thread has one of its
    /// own only while it acts as somebody else, as it does for a moment to learn who is
    /// calling on a pipe.
    pub(crate) fn of_this_thread() -> Result<Token> {
        let mut handle = null_mut();
        // SAFETY: the first call takes nothing and gives a handle that always means this
        // thread and is never closed. `handle` is a place for one handle. The 1 asks
        // Windows to check the right to open the token against the program itself, and
        // not against whom the thread acts as.
        let opened = unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut handle) };
        if opened == 0 {
            return Err(last_error("OpenThreadToken"));
        }
        // SAFETY: Windows just gave out this handle and nothing else holds it, so this
        // value alone closes it.
        Ok(Token(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    /// The user the token stands for, as the text of a security identifier.
    pub(crate) fn user(&self) -> Result<String> {
        let mut buffer = UserBuffer {
            user: TOKEN_USER::default(),
            _identifier: [0; SECURITY_MAX_SID_SIZE as usize],
        };
        let mut filled = 0;
        // SAFETY: the token is open. `buffer` may be written, is as long as the length
        // given and is aligned for its fixed part. `filled` is a place for one number.
        let got = unsafe {
            GetTokenInformation(
                self.0.as_raw_handle(),
                TokenUser,
                from_mut(&mut buffer).cast(),
                size_of::<UserBuffer>() as u32,
                &mut filled,
            )
        };
        if got == 0 {
            return Err(last_error("GetTokenInformation"));
        }

        // SAFETY: Windows filled the fixed part, and its pointer leads to a security
        // identifier inside `buffer`, which lives to the end of this function.
        unsafe { identifier_text(buffer.user.User.Sid) }
    }

    /// Whether the token has administrator rights switched on.
    pub(crate) fn elevated(&self) -> Result<bool> {
        let mut elevation = TOKEN_ELEVATION::default();
        let mut filled = 0;
        // SAFETY: the token is open. `elevation` may be written and is as long as the
        // length given. `filled` is a place for one number.
        let got = unsafe {
            GetTokenInformation(
                self.0.as_raw_handle(),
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
}
