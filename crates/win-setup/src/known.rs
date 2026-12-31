//! The folders that setup works in, asked of Windows. The environment is never read.
//!
//! Windows itself keeps some of these folders with a variable in them, and fills it in from
//! the environment of the program that asks: `USERPROFILE` in a person's folder, and
//! `SystemDrive` in the machine's program-data folder. Whoever starts a program can put
//! another value there. So a person's folder is asked for by the token of this process, which
//! names the account, and the drive of Windows is set anew before anything is asked.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::ptr::null_mut;

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{ERROR_BAD_PATHNAME, ERROR_FILE_NOT_FOUND};
use windows_sys::Win32::Security::{TOKEN_IMPERSONATE, TOKEN_QUERY};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_System,
    SHGetKnownFolderPath, KF_FLAG_DEFAULT,
};

use crate::own_process::own_token;
use crate::{last_error, Result, WinError};

/// The machine's program folder.
pub fn program_folder() -> Result<PathBuf> {
    known(&FOLDERID_ProgramFiles)
}

/// The machine's program-data folder.
pub fn program_data_folder() -> Result<PathBuf> {
    known(&FOLDERID_ProgramData)
}

/// The local application-data folder of the person who runs this program.
pub fn local_app_data_folder() -> Result<PathBuf> {
    known(&FOLDERID_LocalAppData)
}

/// Windows' system folder.
pub fn system_folder() -> Result<PathBuf> {
    known(&FOLDERID_System)
}

/// The file of this program. Windows knows where it started it from.
pub fn own_file() -> Result<PathBuf> {
    let file = std::env::current_exe().map_err(|error| WinError {
        call: "GetModuleFileNameW",
        code: error
            .raw_os_error()
            .map_or(ERROR_FILE_NOT_FOUND, |code| code as u32),
    })?;
    if file.is_absolute() {
        Ok(file)
    } else {
        Err(WinError {
            call: "GetModuleFileNameW",
            code: ERROR_BAD_PATHNAME,
        })
    }
}

/// Text that Windows gave out and that must be given back to it.
struct Given(*mut u16);

impl Drop for Given {
    fn drop(&mut self) {
        // SAFETY: the pointer is the one that Windows gave out for this text, or null, which
        // the call allows. It is given back once, here.
        unsafe { CoTaskMemFree(self.0.cast()) }
    }
}

/// Sets the two variables that say where Windows is to what Windows itself says. This call
/// does not look at the environment.
fn set_the_drive_of_windows() -> Result<()> {
    let mut path = [0_u16; 300];
    // SAFETY: `path` may be written and is as long as the length given.
    let length = unsafe { GetSystemWindowsDirectoryW(path.as_mut_ptr(), path.len() as u32) };
    let windows = match path.get(..length as usize) {
        Some(units) if length > 0 => OsString::from_wide(units),
        _ => return Err(last_error("GetSystemWindowsDirectoryW")),
    };
    // The drive is what stands before the first backslash: `C:`.
    let text = windows.to_string_lossy();
    let drive = text.split('\\').next().unwrap_or_default();
    std::env::set_var("SystemDrive", drive);
    std::env::set_var("SystemRoot", &windows);
    Ok(())
}

/// Where Windows says one of its folders is.
fn known(folder: &GUID) -> Result<PathBuf> {
    let mut path = Given(null_mut());
    set_the_drive_of_windows()?;
    let token = own_token(TOKEN_QUERY | TOKEN_IMPERSONATE)?;
    let how = KF_FLAG_DEFAULT as u32;
    // SAFETY: `folder` is a whole value, the token is open, and `path.0` is a place for one
    // pointer.
    let answer = unsafe { SHGetKnownFolderPath(folder, how, token.as_raw_handle(), &mut path.0) };
    if answer != 0 || path.0.is_null() {
        // Windows packs its error numbers into the lower half of this kind of answer.
        return Err(WinError {
            call: "SHGetKnownFolderPath",
            code: answer as u32 & 0xffff,
        });
    }

    let mut length = 0;
    // SAFETY: the text ends with a zero, and nothing after that zero is read.
    while unsafe { *path.0.add(length) } != 0 {
        length += 1;
    }
    // SAFETY: that many units were just read, and the text lives until `path` is dropped.
    let units = unsafe { std::slice::from_raw_parts(path.0, length) };
    Ok(PathBuf::from(OsString::from_wide(units)))
}

#[cfg(test)]
mod tests {
    use super::{local_app_data_folder, own_file, program_data_folder, program_folder};
    use super::{system_folder, PathBuf};

    /// Only this test looks at the environment, to have something to compare with.
    #[test]
    fn they_are_the_folders_windows_names() {
        for (found, variable, below) in [
            (program_folder(), "ProgramFiles", None),
            (program_data_folder(), "ProgramData", None),
            (local_app_data_folder(), "LOCALAPPDATA", None),
            (system_folder(), "SystemRoot", Some("System32")),
        ] {
            let found = found.expect("Windows names the folder");
            assert!(found.is_absolute() && found.is_dir(), "{variable}");
            let Some(named) = std::env::var_os(variable) else {
                println!("skipped: {variable} is not set");
                continue;
            };
            let mut named = PathBuf::from(named);
            named.extend(below);
            let lower = |path: &PathBuf| path.to_string_lossy().to_lowercase();
            assert_eq!(lower(&found), lower(&named), "{variable}");
        }
    }

    #[test]
    fn the_own_file_is_this_test() {
        let file = own_file().expect("Windows names the file");

        assert!(file.is_absolute() && file.is_file());
        let name = file.file_name().expect("a name").to_string_lossy();
        assert!(name.starts_with("ccomem_win_setup"), "{name}");
    }
}
