//! What the reader asks Windows about the PC: where two of its folders are, and a number
//! from the registry. Nothing here changes anything.

use crate::{Result, WinError};
use std::ffi::OsString;
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::{from_mut, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_ProgramData, FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
};

/// The folder where programs for all users of the PC are installed. Windows is asked, and
/// not the environment, which whoever starts a program can change.
pub fn program_files() -> Result<PathBuf> {
    known_folder(&FOLDERID_ProgramFiles)
}

/// The folder where programs keep data that belongs to no one user. Windows is asked here
/// too.
pub fn program_data() -> Result<PathBuf> {
    known_folder(&FOLDERID_ProgramData)
}

fn known_folder(folder: &GUID) -> Result<PathBuf> {
    let mut text = null_mut();
    // SAFETY: `folder` is a whole identifier, no other user is named, and `text` is a place
    // for one pointer.
    let result =
        unsafe { SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT as u32, null_mut(), &mut text) };
    // Windows answers this call with a number that is negative when it failed.
    let path = if result < 0 || text.is_null() {
        Err(WinError {
            call: "SHGetKnownFolderPath",
            code: result as u32,
        })
    } else {
        // SAFETY: Windows put a UTF-16 string that ends with a zero at `text`, so every
        // unit up to that zero may be read. Nothing else points at it.
        let units = unsafe {
            let mut len = 0;
            while *text.add(len) != 0 {
                len += 1;
            }
            std::slice::from_raw_parts(text, len)
        };
        Ok(PathBuf::from(OsString::from_wide(units)))
    };
    // SAFETY: Windows gave this pointer out to be freed with this call, also when the call
    // above failed. It may be null, and nothing uses it after this line.
    unsafe { CoTaskMemFree(text.cast()) };
    path
}

/// A number from the part of the registry that holds the settings of the whole PC, or
/// `None` when there is no such key or no such value. A value of another kind is an error.
/// It is opened for reading only.
pub fn machine_number(key: &str, value: &str) -> Result<Option<u32>> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (key, value) = (wide(key), wide(value));
    let mut number: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `key` and `value` are UTF-16 strings that end with a zero. `number` may be
    // written and is as long as `size` says, and `size` is a place for one number. The kind
    // of the value is not asked for.
    let code = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            from_mut(&mut number).cast(),
            &mut size,
        )
    };
    match code {
        ERROR_SUCCESS => Ok(Some(number)),
        ERROR_FILE_NOT_FOUND => Ok(None),
        code => Err(WinError {
            call: "RegGetValueW",
            code,
        }),
    }
}
