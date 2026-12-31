//! Whose a folder or a file is.

use crate::token::identifier_text;
use crate::{last_error, Result, WinError};
use std::fs::{File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::OWNER_SECURITY_INFORMATION;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, READ_CONTROL,
};

/// The security identifiers of LocalSystem and of the group Administrators.
const TRUSTED: [&str; 2] = ["S-1-5-18", "S-1-5-32-544"];

/// Whether this is a real folder, not a link to one, that belongs to the system or to the
/// group Administrators. An ordinary user can make a folder in many places, but none that
/// belongs to either.
///
/// Both questions are asked of one open handle, so both answers are about the same folder.
/// The folder is opened for asking only, and an error says that it could not be asked.
pub fn is_administrators_folder(path: &Path) -> Result<bool> {
    let folder = OpenOptions::new()
        .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
        // The first lets a folder be opened at all. The second opens a link itself and not
        // what it leads to.
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(from_io("CreateFileW"))?;
    let about = folder.metadata();
    let kind = about.map_err(from_io("GetFileInformationByHandle"))?;
    let kind = kind.file_attributes() & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT);
    Ok(kind == FILE_ATTRIBUTE_DIRECTORY && owner_is_trusted(&folder)?)
}

/// The error value for a call that the standard library made.
pub(crate) fn from_io(call: &'static str) -> impl Fn(std::io::Error) -> WinError {
    move |error| WinError {
        call,
        code: error.raw_os_error().unwrap_or(0) as u32,
    }
}

/// Whether an open file or folder belongs to the system or to the group Administrators.
pub(crate) fn owner_is_trusted(file: &File) -> Result<bool> {
    Ok(TRUSTED.contains(&owner(file)?.as_str()))
}

/// The owner of an open file or folder, as the text of a security identifier.
fn owner(file: &File) -> Result<String> {
    let (mut owner, mut descriptor) = (null_mut(), null_mut());
    // SAFETY: the handle is open for as long as the file is borrowed. `owner` and
    // `descriptor` are places for one pointer each, and the pointers that are null say that
    // nothing else is asked for.
    let code = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    };
    if code != ERROR_SUCCESS {
        return Err(WinError {
            call: "GetSecurityInfo",
            code,
        });
    }
    let text = if owner.is_null() {
        Ok(String::new())
    } else {
        // SAFETY: Windows wrote this identifier into the descriptor, which is freed below.
        unsafe { identifier_text(owner) }
    };
    // SAFETY: Windows gave this pointer out to be freed with this call, and it is freed
    // once: neither it nor the owner inside it is used after this line.
    if !unsafe { LocalFree(descriptor) }.is_null() {
        return Err(last_error("LocalFree"));
    }
    text
}
