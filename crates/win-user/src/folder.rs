//! The person's own folder for application data, as Windows gives it.

use crate::{check, wide_text, Error, Result};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath};

/// A string that Windows allocated for the caller. Dropping this frees it.
struct TaskText(*mut u16);

impl Drop for TaskText {
    fn drop(&mut self) {
        // SAFETY: the pointer is null or what the call below allocated, it is freed only here, and freeing null does nothing.
        unsafe { CoTaskMemFree(self.0.cast()) };
    }
}

/// The local application data folder of the person who runs the program
/// (what `%LOCALAPPDATA%` usually names). It is asked from Windows and not
/// read from the environment, which whoever started the program could have
/// set to anything.
pub fn local_app_data() -> Result<PathBuf> {
    const CALL: &str = "SHGetKnownFolderPath";
    let mut text = TaskText(null_mut());
    // SAFETY: the folder's id is a constant, and `text.0` is a place for the one pointer the call writes, which `TaskText` frees.
    let status =
        unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, null_mut(), &mut text.0) };
    check(CALL, status)?;
    if text.0.is_null() {
        return Err(Error::Answer { call: CALL });
    }
    // SAFETY: after a success the call has given a string ended by a zero, and it lives until `text` is dropped.
    let units = unsafe { wide_text(text.0) };
    let folder = PathBuf::from(OsString::from_wide(&units));
    // Files put under a path that is not a full one would land wherever the program was started.
    if !folder.is_absolute() {
        return Err(Error::Answer { call: CALL });
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_a_full_path_to_a_real_folder() {
        let folder = local_app_data().unwrap();
        assert!(folder.is_absolute());
        assert!(folder.is_dir());
    }

    #[test]
    fn gives_the_folder_the_environment_names() {
        // Windows fills this variable from the same folder when a person
        // signs in, and a test run does not change it. So here the two must
        // agree, although the program itself never trusts the variable.
        let named = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
        let given = local_app_data().unwrap();
        assert_eq!(given.canonicalize().unwrap(), named.canonicalize().unwrap());
    }

    #[test]
    fn gives_the_same_folder_every_time() {
        assert_eq!(local_app_data().unwrap(), local_app_data().unwrap());
    }
}
