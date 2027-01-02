//! The file of an entry in the Start menu, as Windows lays it out.
//!
//! It is not there yet, and nothing calls it. Package E puts the real one in its place.

use crate::names::FolderPath;

/// The bytes of a Start menu entry that starts `file` in `folder` with this one word.
///
/// `None` when the path holds anything but plain ASCII signs: then there is no entry, and the
/// install stands without it.
pub fn shortcut(folder: &FolderPath, file: &str, word: &str) -> Option<Vec<u8>> {
    let _package_e = (folder, file, word);
    None
}
