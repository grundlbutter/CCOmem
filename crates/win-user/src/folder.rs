//! The person's own folder for application data and the machine's folder for
//! programs, as Windows gives them.

use crate::own_process::own_token;
use crate::{check, wide_text, Error, Result};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::core::GUID;
use windows_sys::Win32::Security::{TOKEN_IMPERSONATE, TOKEN_QUERY};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_ProgramFiles, FOLDERID_System, SHGetKnownFolderPath,
};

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
    known(&FOLDERID_LocalAppData)
}

/// The folder of this machine that programs are installed in (what
/// `%ProgramFiles%` usually names), asked from Windows as well.
pub fn program_files() -> Result<PathBuf> {
    known(&FOLDERID_ProgramFiles)
}

/// Windows' own folder for its programs and libraries.
pub(crate) fn system_folder() -> Result<PathBuf> {
    known(&FOLDERID_System)
}

/// Where Windows says one of its folders is.
///
/// Windows keeps a person's folder with the variable `USERPROFILE` in it. It
/// fills that in from the environment of the program, unless it is told whose
/// folder is meant. So the token of this process goes along, which names the
/// account.
fn known(folder: &GUID) -> Result<PathBuf> {
    const CALL: &str = "SHGetKnownFolderPath";
    let token = own_token(TOKEN_QUERY | TOKEN_IMPERSONATE)?;
    let mut text = TaskText(null_mut());
    // SAFETY: the folder's id is a whole value, the token is open, and `text.0` is a place for the one pointer the call writes, which `TaskText` frees.
    let status = unsafe { SHGetKnownFolderPath(folder, 0, token.as_raw_handle(), &mut text.0) };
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

    /// Set for the copy of this test program that the test below starts.
    const CHILD: &str = "CCOMEM_TEST_FOLDER";

    #[test]
    fn the_environment_moves_no_folder() {
        if std::env::var_os(CHILD).is_some() {
            let (person, machine) = (local_app_data().unwrap(), program_files().unwrap());
            println!(
                "person={}=\nmachine={}=",
                person.display(),
                machine.display()
            );
            return;
        }
        let nowhere = "X:\\nowhere";
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["the_environment_moves_no_folder", "--nocapture"])
            .env(CHILD, "1")
            .env("USERPROFILE", nowhere)
            .env("LOCALAPPDATA", nowhere)
            .env("ProgramFiles", nowhere)
            .env("ProgramW6432", nowhere)
            .output()
            .unwrap();
        let told = String::from_utf8_lossy(&output.stdout).into_owned();
        let person = format!("person={}=", local_app_data().unwrap().display());
        let machine = format!("machine={}=", program_files().unwrap().display());
        assert!(told.contains(&person) && told.contains(&machine), "{told}");
    }

    #[test]
    fn the_program_folder_is_a_real_one() {
        let folder = program_files().unwrap();
        assert!(folder.is_absolute() && folder.is_dir());
        assert_ne!(folder, local_app_data().unwrap());
    }
}
