//! Reading and writing the reader's own files.
//!
//! The reader writes with the rights of the system into a folder that others may have had
//! before it. So a file that is there is never written into, because whoever made it may read
//! along, and one that somebody else made is not read.

use ccomem_win_read::{make_file, open_file, Owner, WinError};
use std::fs;
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;

/// Writes a new file beside another one and then gives it the other's name. So at every
/// moment there is one whole file under that name. What has the name `new` already is removed
/// first, and when it cannot be removed nothing is written.
pub(crate) fn replace(place: &Path, new: &Path, bytes: &[u8], owner: Owner) -> io::Result<()> {
    remove(new)?;
    let written = make_file(new, owner)
        .map_err(from_windows)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .and_then(|()| fs::rename(new, place));
    if written.is_err() {
        let _ = remove(new);
    }
    written
}

/// Reads a file, but not more than one byte past `most`: that byte shows that it is too long.
/// `None` when it is a link, or was not made by this owner.
pub(crate) fn read(path: &Path, most: u64, owner: Owner) -> io::Result<Option<Vec<u8>>> {
    let Some(file) = open_file(path, owner).map_err(from_windows)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take(most + 1).read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

/// Removes a file. One that is not there is no error.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn from_windows(error: WinError) -> io::Error {
    io::Error::from_raw_os_error(error.code as i32)
}
