//! The files that the reader keeps for itself: making a new one, and opening one that is
//! there.

use crate::descriptor::Descriptor;
use crate::folder::{from_io, owner_is_trusted};
use crate::{last_error, Owner, Result};
use std::fs::{File, OpenOptions};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, CREATE_NEW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_WRITE,
};

/// The file belongs to the group Administrators (`BA`). They and the system (`SY`) may do
/// everything with it, and nobody else anything. `P`: nothing is taken over from the folder,
/// so whoever changes the folder's list does not open the files that are made in it later.
const ADMINISTRATORS_ONLY: &str = "O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)";

/// Makes a new file and opens it to be written. Something that has the name already is an
/// error, a link too: somebody else may have made it, and may hold it open.
///
/// A file of [`Owner::Administrators`] can be opened by them and the system only. One of
/// [`Owner::ThisAccount`] gets what Windows gives every new file in its folder. While it is
/// open here nobody else can open it.
pub fn make_file(path: &Path, owner: Owner) -> Result<File> {
    let descriptor = match owner {
        Owner::Administrators => Some(Descriptor::new(ADMINISTRATORS_ONLY)?),
        Owner::ThisAccount => None,
    };
    let attributes = descriptor.as_ref().map(Descriptor::attributes);
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `path` ends with a zero. `attributes`, and the descriptor it points to, live
    // until the call has returned, and where there are none the pointer is null, which the
    // call allows, as it does for the last one. The rest are numbers.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            FILE_GENERIC_WRITE,
            0,
            attributes.as_ref().map_or(null(), std::ptr::from_ref),
            CREATE_NEW,
            FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(last_error("CreateFileW"));
    }
    // SAFETY: Windows just gave out this handle and nothing else holds it, so this value
    // alone closes it.
    Ok(File::from(unsafe { OwnedHandle::from_raw_handle(handle) }))
}

/// Opens a file to be read. `None` when it is a link, or when the files here are those of
/// [`Owner::Administrators`] and this one belongs neither to them nor to the system.
///
/// All is asked of the one open handle that is given back.
pub fn open_file(path: &Path, owner: Owner) -> Result<Option<File>> {
    let file = OpenOptions::new()
        .read(true)
        // A link itself is opened, and not what it leads to.
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(from_io("CreateFileW"))?;
    let about = file.metadata();
    let kind = about.map_err(from_io("GetFileInformationByHandle"))?;
    let other = FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT;
    let own = kind.file_attributes() & other == 0
        && (owner == Owner::ThisAccount || owner_is_trusted(&file)?);
    Ok(own.then_some(file))
}
