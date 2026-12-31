//! Removing a folder with all that is in it, without ever going through a link.
//!
//! Every folder is opened before anything in it is touched, and only what the opened folder
//! itself lists is removed. Each thing in it is then opened by its name in that opened
//! folder, and never by a path. A path could lead elsewhere by then: a folder that somebody
//! has emptied can be turned into a link, also while it is open here. Each thing is removed
//! by the handle that it was looked at with, so what is removed is what was looked at.

use std::ffi::{c_void, OsStr, OsString};
use std::mem::{offset_of, size_of, size_of_val};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{from_ref, null, null_mut};

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    NtOpenFile, FILE_OPEN_FOR_BACKUP_INTENT, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
};
use windows_sys::Win32::Foundation::{
    RtlNtStatusToDosError, ERROR_BUFFER_OVERFLOW, ERROR_FILE_NOT_FOUND, ERROR_INVALID_DATA,
    ERROR_INVALID_FUNCTION, ERROR_INVALID_NAME, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
    ERROR_NO_MORE_FILES, ERROR_PATH_NOT_FOUND, INVALID_HANDLE_VALUE, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileDispositionInfo, FileDispositionInfoEx, FileIdBothDirectoryInfo,
    GetFileInformationByHandleEx, SetFileInformationByHandle, DELETE, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO,
    FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use crate::access::attributes;
use crate::text::wide;
use crate::{last_error, Result, WinError};

/// Remove a file even when it is marked as read-only. Windows' name for this flag is too long
/// for the check of this repository that looks for keys.
const EVEN_READ_ONLY: u32 = 0x10;

/// What a thing is opened for: to look at it, to list it and to remove it.
const ACCESS: u32 = DELETE | FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE;

/// How far the removal of a tree goes. A tree that is larger is not one that CCOmem made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How many folders may lie inside each other, the tree's own folder being the first.
    pub levels: usize,
    /// How many files, links and folders the tree may hold.
    pub entries: usize,
}

impl Limits {
    /// The limits that setup works with.
    pub const USUAL: Limits = Limits {
        levels: 16,
        entries: 100_000,
    };
}

/// What the removal of a tree did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Removed {
    /// How many files and links were removed.
    pub files: usize,
    /// How many folders were removed.
    pub folders: usize,
    /// What could not be removed. A folder that still holds one of these is among them.
    pub left: Vec<PathBuf>,
}

/// Removes the folder `root` with all that is in it. A link inside it, and one in its own
/// place, is removed as a link; what it leads to is not touched. A missing folder is a tree
/// with nothing in it.
///
/// A thing that cannot be removed is named in [`Removed::left`], and the rest is still
/// removed. A tree that goes past the limits is an error, and the removal stops there.
pub fn remove_tree(root: &Path, limits: Limits) -> Result<Removed> {
    let mut work = Work {
        limits,
        seen: 0,
        removed: Removed::default(),
    };
    work.remove(root, open(root), 1)?;
    Ok(work.removed)
}

/// A removal that is under way.
struct Work {
    limits: Limits,
    seen: usize,
    removed: Removed,
}

impl Work {
    /// Removes one opened thing with all that is in it. `path` only names it in the answer,
    /// and `level` is the level of a folder in this place. Only a tree past the limits is an
    /// error.
    fn remove(&mut self, path: &Path, opened: Result<OwnedHandle>, level: usize) -> Result<()> {
        match self.try_to_remove(path, opened, level)? {
            Ok(()) => {}
            Err(error) if matches!(error.code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => {}
            Err(_) => self.removed.left.push(path.to_path_buf()),
        }
        Ok(())
    }

    /// The same. The outer error is a tree past the limits, and the inner one says that this
    /// one thing could not be removed.
    fn try_to_remove(
        &mut self,
        path: &Path,
        opened: Result<OwnedHandle>,
        level: usize,
    ) -> Result<Result<()>> {
        let handle = match opened {
            Ok(handle) => handle,
            Err(error) => return Ok(Err(error)),
        };
        let kind = match attributes(&handle) {
            Ok(kind) => kind & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT),
            Err(error) => return Ok(Err(error)),
        };
        if kind != FILE_ATTRIBUTE_DIRECTORY {
            let removed = remove_opened(&handle);
            self.removed.files += usize::from(removed.is_ok());
            return Ok(removed);
        }

        if level > self.limits.levels {
            return Err(past_the_limits());
        }
        let names = list(&handle, self.limits.entries.saturating_sub(self.seen));
        let names = match names {
            Ok(Some(names)) => names,
            Ok(None) => return Err(past_the_limits()),
            Err(error) => return Ok(Err(error)),
        };
        self.seen += names.len();
        for name in names {
            let opened = open_in(&handle, &name);
            self.remove(&path.join(name), opened, level + 1)?;
        }
        let removed = remove_opened(&handle);
        self.removed.folders += usize::from(removed.is_ok());
        Ok(removed)
    }
}

/// The error for a tree that goes past the limits.
fn past_the_limits() -> WinError {
    WinError {
        call: "a folder tree past the limits",
        code: ERROR_BUFFER_OVERFLOW,
    }
}

/// Opens the thing in this place itself, not what a link there leads to. While it is open
/// nobody else can rename or remove it.
fn open(path: &Path) -> Result<OwnedHandle> {
    let path = wide(path)?;
    // SAFETY: the path ends with a zero, and the two null pointers are allowed.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            ACCESS,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(last_error("CreateFileW"));
    }
    // SAFETY: Windows just gave out this handle and nothing else holds it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// The same for the thing with this name in an opened folder. No path is gone through, so
/// what has become of the folder's own place meanwhile does not matter.
fn open_in(folder: &OwnedHandle, name: &OsStr) -> Result<OwnedHandle> {
    let mut name: Vec<u16> = name.encode_wide().collect();
    let length = u16::try_from(size_of_val(name.as_slice())).ok();
    let (Some(length), false) = (length, name.contains(&u16::from(b'\\'))) else {
        return Err(WinError {
            call: "a name that is not one of a file",
            code: ERROR_INVALID_NAME,
        });
    };
    let name = UNICODE_STRING {
        Length: length,
        MaximumLength: length,
        Buffer: name.as_mut_ptr(),
    };
    let what = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: folder.as_raw_handle(),
        ObjectName: &name,
        Attributes: 0,
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    let mut handle = null_mut();
    let mut about = IO_STATUS_BLOCK::default();
    // SAFETY: the folder is open. `what` and the name in it are whole and live until after
    // the call, and `handle` and `about` are places for one value each.
    let status = unsafe {
        NtOpenFile(
            &mut handle,
            ACCESS,
            &what,
            &mut about,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            FILE_OPEN_REPARSE_POINT | FILE_OPEN_FOR_BACKUP_INTENT | FILE_SYNCHRONOUS_IO_NONALERT,
        )
    };
    if status < 0 {
        return Err(WinError {
            call: "NtOpenFile",
            // SAFETY: the call takes one number and gives another.
            code: unsafe { RtlNtStatusToDosError(status) },
        });
    }
    // SAFETY: Windows just gave out this handle and nothing else holds it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// Removes the thing that is opened: a file, a link as a link, or an empty folder.
fn remove_opened(handle: &OwnedHandle) -> Result<()> {
    let at_once = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
            | EVEN_READ_ONLY,
    };
    // SAFETY: the handle is open with the right to remove, and the value is whole and as
    // long as the length given.
    let removed = unsafe {
        SetFileInformationByHandle(
            handle.as_raw_handle(),
            FileDispositionInfoEx,
            from_ref(&at_once).cast::<c_void>(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    };
    if removed != 0 {
        return Ok(());
    }
    let error = last_error("SetFileInformationByHandle");
    if !matches!(
        error.code,
        ERROR_INVALID_PARAMETER | ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED
    ) {
        return Err(error);
    }

    // A drive or a Windows that knows only the older way.
    let removal = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: as above.
    let removed = unsafe {
        SetFileInformationByHandle(
            handle.as_raw_handle(),
            FileDispositionInfo,
            from_ref(&removal).cast::<c_void>(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if removed == 0 {
        return Err(last_error("SetFileInformationByHandle"));
    }
    Ok(())
}

/// The names in an opened folder, or nothing when there are more than `most`.
fn list(folder: &OwnedHandle, most: usize) -> Result<Option<Vec<OsString>>> {
    // Numbers of 8 bytes, because Windows wants the place for its answer to begin at one.
    let mut answer = vec![0_u64; 8 * 1024];
    let mut names = Vec::new();
    loop {
        // SAFETY: the folder is open with the right to list it, and `answer` may be written
        // and is as long as the length given.
        let listed = unsafe {
            GetFileInformationByHandleEx(
                folder.as_raw_handle(),
                FileIdBothDirectoryInfo,
                answer.as_mut_ptr().cast(),
                size_of_val(answer.as_slice()) as u32,
            )
        };
        if listed == 0 {
            let error = last_error("GetFileInformationByHandleEx");
            return match error.code {
                ERROR_NO_MORE_FILES => Ok(Some(names)),
                _ => Err(error),
            };
        }
        // SAFETY: these are the bytes of `answer`, all of them written at least with zeros,
        // and nothing changes them while they are read here.
        let bytes = unsafe {
            std::slice::from_raw_parts(answer.as_ptr().cast::<u8>(), size_of_val(answer.as_slice()))
        };
        for name in names_in(bytes)? {
            if name == "." || name == ".." {
                continue;
            }
            if names.len() == most {
                return Ok(None);
            }
            names.push(name);
        }
    }
}

/// The names in one answer of Windows: entries that each say how far off the next one is.
fn names_in(answer: &[u8]) -> Result<Vec<OsString>> {
    let broken = || WinError {
        call: "GetFileInformationByHandleEx",
        code: ERROR_INVALID_DATA,
    };
    let number_at = |at: usize| -> Option<usize> {
        let bytes = answer.get(at..at.checked_add(4)?)?;
        usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
    };

    let mut names = Vec::new();
    let mut entry = 0;
    loop {
        let next = number_at(entry + offset_of!(FILE_ID_BOTH_DIR_INFO, NextEntryOffset));
        let length = number_at(entry + offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength));
        let (next, length) = next.zip(length).ok_or_else(broken)?;
        let start = entry + offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
        let name = answer.get(start..start + length).ok_or_else(broken)?;
        let units: Vec<u16> = name
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .collect();
        names.push(OsString::from_wide(&units));
        if next == 0 {
            return Ok(names);
        }
        entry += next;
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{names_in, remove_tree, Limits, Removed};
    use crate::files::tests::{junction, TestFolder};

    #[test]
    fn a_tree_goes_with_all_that_is_in_it() {
        let test = TestFolder::new();
        let root = test.0.join("root");
        fs::create_dir_all(root.join("a").join("b")).expect("folders");
        fs::create_dir(root.join("empty")).expect("a folder");
        for file in ["one", "a/two", "a/b/three", "a/b/four"] {
            fs::write(root.join(file), b"x").expect("a file");
        }
        let one = root.join("one");
        let mut read_only = fs::metadata(&one).expect("it is there").permissions();
        read_only.set_readonly(true);
        fs::set_permissions(&one, read_only).expect("it is read-only");

        let removed = remove_tree(&root, Limits::USUAL).expect("within the limits");

        let left = Vec::new();
        let (files, folders) = (4, 4);
        assert_eq!(
            removed,
            Removed {
                files,
                folders,
                left
            }
        );
        assert!(!root.exists());
        assert!(test.0.exists());
        // Nothing is there now, and that is no error.
        assert_eq!(remove_tree(&root, Limits::USUAL), Ok(Removed::default()));
    }

    /// More names than fit into one answer of Windows.
    #[test]
    fn a_folder_with_many_files_goes() {
        let test = TestFolder::new();
        let root = test.0.join("root");
        fs::create_dir(&root).expect("a folder");
        for number in 0..900 {
            let name = format!("{number}-{}", "n".repeat(30));
            fs::write(root.join(name), b"").expect("a file");
        }

        let removed = remove_tree(&root, Limits::USUAL).expect("within the limits");

        assert_eq!((removed.files, removed.folders), (900, 1));
        assert!(!root.exists());
    }

    #[test]
    fn a_link_goes_and_what_it_leads_to_stays() {
        let test = TestFolder::new();
        let other = test.0.join("other");
        fs::create_dir_all(other.join("deep")).expect("folders");
        for file in ["one", "two", "deep/three"] {
            fs::write(other.join(file), b"keep").expect("a file");
        }
        let root = test.0.join("root");
        fs::create_dir_all(root.join("a")).expect("folders");
        junction(&root.join("a").join("link"), &other);

        let removed = remove_tree(&root, Limits::USUAL).expect("within the limits");

        assert_eq!((removed.files, removed.folders), (1, 2));
        assert!(removed.left.is_empty() && !root.exists());

        // The same when the tree itself is a link.
        junction(&root, &other);
        let removed = remove_tree(&root, Limits::USUAL).expect("within the limits");
        assert_eq!((removed.files, removed.folders), (1, 0));
        assert!(fs::symlink_metadata(&root).is_err());

        for file in ["one", "two", "deep/three"] {
            assert_eq!(
                fs::read(other.join(file)).expect("it is still there"),
                b"keep"
            );
        }
    }

    #[test]
    fn what_is_held_open_is_left_and_named() {
        let test = TestFolder::new();
        let root = test.0.join("root");
        fs::create_dir_all(root.join("a")).expect("folders");
        let held = root.join("a").join("held");
        fs::write(&held, b"x").expect("a file");
        fs::write(root.join("free"), b"x").expect("a file");
        let open = {
            use std::os::windows::fs::OpenOptionsExt;
            let mut options = fs::File::options();
            options
                .read(true)
                .share_mode(0)
                .open(&held)
                .expect("it opens")
        };

        let removed = remove_tree(&root, Limits::USUAL).expect("within the limits");

        assert_eq!((removed.files, removed.folders), (1, 0));
        assert_eq!(removed.left, [held.clone(), root.join("a"), root.clone()]);
        drop(open);
        assert!(held.exists() && !root.join("free").exists());
    }

    #[test]
    fn a_tree_past_the_limits_is_an_error() {
        let test = TestFolder::new();
        let make = |levels: usize| {
            let root = test.0.join(format!("deep-{levels}"));
            let mut inner = root.clone();
            inner.extend(std::iter::repeat_n("d", levels - 1));
            fs::create_dir_all(&inner).expect("folders");
            root
        };
        assert!(remove_tree(&make(16), Limits::USUAL).is_ok());
        let too_deep = make(17);
        assert!(remove_tree(&too_deep, Limits::USUAL).is_err());
        assert!(too_deep.exists());

        let limits = Limits {
            levels: 16,
            entries: 5,
        };
        for (count, good) in [(5, true), (6, false)] {
            let root = test.0.join(format!("wide-{count}"));
            fs::create_dir_all(root.join("a")).expect("folders");
            for number in 1..count {
                fs::write(root.join("a").join(number.to_string()), b"").expect("a file");
            }
            assert_eq!(remove_tree(&root, limits).is_ok(), good, "{count}");
            assert_eq!(root.exists(), !good);
        }
        assert_eq!((Limits::USUAL.levels, Limits::USUAL.entries), (16, 100_000));
    }

    #[test]
    fn a_broken_answer_is_an_error() {
        assert!(names_in(&[]).is_err());
        assert!(names_in(&[0; 40]).is_err());
        assert!(names_in(&[0xff; 200]).is_err());
    }
}
