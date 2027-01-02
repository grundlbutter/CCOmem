//! The files that setup writes, reads back, puts in place and removes.
//!
//! A link is never followed: when there is one in the place of a file, it is the link itself
//! that is opened, and it is refused or removed as a link.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::OwnedHandle;
use std::path::Path;
use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    ERROR_CANT_ACCESS_FILE, ERROR_FILE_NOT_FOUND, ERROR_FILE_TOO_LARGE, ERROR_GEN_FAILURE,
    ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION, ERROR_USER_MAPPED_FILE,
};
use windows_sys::Win32::Storage::FileSystem::{
    DeleteFileW, GetFileAttributesW, MoveFileExW, RemoveDirectoryW, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, INVALID_FILE_ATTRIBUTES, MOVEFILE_DELAY_UNTIL_REBOOT,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

use crate::access::{about, attributes};
use crate::text::wide;
use crate::{last_error, Result, WinError};

/// The time between two looks at a file that is in use.
const BETWEEN_LOOKS: Duration = Duration::from_millis(50);

/// Whether there is anything in this place, a link included.
pub fn exists(path: &Path) -> Result<bool> {
    let path = wide(path)?;
    // SAFETY: the path ends with a zero.
    if unsafe { GetFileAttributesW(path.as_ptr()) } != INVALID_FILE_ATTRIBUTES {
        return Ok(true);
    }
    missing_is(last_error("GetFileAttributesW"), false)
}

/// Whether a file is in use: a program that is still running, or a file that another program
/// has open. A missing file is not. Nothing is changed.
pub fn in_use(path: &Path) -> Result<bool> {
    // Windows lets nobody open the file of a running program for writing.
    let opened = File::options()
        .write(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|error| from_io("CreateFileW", &error));
    match opened {
        Ok(_) => Ok(false),
        Err(error) if matches!(error.code, ERROR_SHARING_VIOLATION | ERROR_USER_MAPPED_FILE) => {
            Ok(true)
        }
        Err(error) => missing_is(error, false),
    }
}

/// Whether a program holds a file so that nobody else can write to it, as a program does to show
/// that it runs. A file that is there and that nobody holds says nothing. Nothing is changed, and
/// nobody is kept out meanwhile.
pub fn is_held(path: &Path) -> Result<bool> {
    let opened = File::options()
        .write(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|error| from_io("CreateFileW", &error));
    match opened {
        Ok(_) => Ok(false),
        Err(error) if error.code == ERROR_SHARING_VIOLATION => Ok(true),
        Err(error) => missing_is(error, false),
    }
}

/// Whether a file is still in use after a while of at most this length. A program that ends gives
/// back what it held a moment before Windows lets go of its file, so one look can come too early.
/// It comes back as soon as the file is free.
pub fn stays_in_use(path: &Path, longest: Duration) -> Result<bool> {
    let began = Instant::now();
    while in_use(path)? {
        if began.elapsed() >= longest {
            return Ok(true);
        }
        sleep(BETWEEN_LOOKS);
    }
    Ok(false)
}

/// Writes a new file and flushes it to the disk. Nobody else can open it meanwhile. A file
/// that is there already is an error and stays as it is. When the writing fails, what was
/// written is removed.
pub fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path)
        .map_err(|error| from_io("CreateFileW", &error))?;
    let written = file
        .write_all(bytes)
        .map_err(|error| from_io("WriteFile", &error))
        .and_then(|()| {
            file.sync_all()
                .map_err(|error| from_io("FlushFileBuffers", &error))
        });
    drop(file);
    if written.is_err() {
        // The first failure is the one to tell of.
        let _ = remove_file(path);
    }
    written
}

/// Reads a whole file of at most `limit` bytes. A larger file, a folder and a link are
/// errors.
pub fn read_whole(path: &Path, limit: u64) -> Result<Vec<u8>> {
    HeldFile::hold(path)?.read_whole(limit)
}

/// A file that is held open. Until this value is gone everybody can read the file and run
/// it, and nobody can write to it, rename it or remove it. So its path leads to this file
/// for that long.
#[derive(Debug)]
pub struct HeldFile(File);

impl HeldFile {
    /// Opens a file and holds it. A folder and a link are errors, and so is a file that
    /// another program has open to write to it.
    pub fn hold(path: &Path) -> Result<HeldFile> {
        open_to_read(path).map(HeldFile)
    }

    /// Reads the file from its beginning. One of more than `limit` bytes is an error.
    pub fn read_whole(&self, limit: u64) -> Result<Vec<u8>> {
        let mut file = &self.0;
        file.seek(SeekFrom::Start(0))
            .map_err(|error| from_io("SetFilePointerEx", &error))?;
        // One byte more than the limit is asked for, to see whether there is more.
        let mut bytes = Vec::new();
        file.take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| from_io("ReadFile", &error))?;
        if bytes.len() as u64 > limit {
            return Err(WinError {
                call: "a file that is too large",
                code: ERROR_FILE_TOO_LARGE,
            });
        }
        Ok(bytes)
    }
}

/// Opens a file to read it, and lets others only read it meanwhile.
fn open_to_read(path: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|error| from_io("CreateFileW", &error))?;
    let handle = OwnedHandle::from(file);
    if attributes(&handle)? & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(WinError {
            call: "a link or a folder in the place of a file",
            code: ERROR_CANT_ACCESS_FILE,
        });
    }
    Ok(File::from(handle))
}

/// Puts the file `from` in the place of `to`, in one step, whether there is a file or not.
/// It comes back when the change is on the disk.
pub fn replace(from: &Path, to: &Path) -> Result<()> {
    let (from, to) = (wide(from)?, wide(to)?);
    let how = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
    // SAFETY: both paths end with a zero.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), how) } == 0 {
        return Err(last_error("MoveFileExW"));
    }
    Ok(())
}

/// Removes a file, or a link in its place. One that is not there is no error.
pub fn remove_file(path: &Path) -> Result<()> {
    let path = wide(path)?;
    // SAFETY: the path ends with a zero.
    if unsafe { DeleteFileW(path.as_ptr()) } == 0 {
        return missing_is(last_error("DeleteFileW"), ());
    }
    Ok(())
}

/// Removes a folder that is empty. One that is not there is no error.
pub fn remove_empty_folder(path: &Path) -> Result<()> {
    let path = wide(path)?;
    // SAFETY: the path ends with a zero.
    if unsafe { RemoveDirectoryW(path.as_ptr()) } == 0 {
        return missing_is(last_error("RemoveDirectoryW"), ());
    }
    Ok(())
}

/// Whether two paths lead to one and the same file. A path that leads to nothing is not the
/// same as any other.
pub fn same_file(one: &Path, other: &Path) -> Result<bool> {
    let (one, other) = (identity(one)?, identity(other)?);
    Ok(one.is_some() && one == other)
}

/// The number of the drive that a file is on, and its number there.
fn identity(path: &Path) -> Result<Option<(u32, u32, u32)>> {
    let opened = File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .map_err(|error| from_io("CreateFileW", &error));
    match opened {
        Ok(file) => {
            let about = about(&OwnedHandle::from(file))?;
            Ok(Some((
                about.dwVolumeSerialNumber,
                about.nFileIndexHigh,
                about.nFileIndexLow,
            )))
        }
        Err(error) => missing_is(error, None),
    }
}

/// Whether a folder holds nothing, or nothing but files with these names.
pub fn holds_only(folder: &Path, names: &[&str]) -> Result<bool> {
    let error = |error: io::Error| from_io("FindFirstFileW", &error);
    for entry in fs::read_dir(folder).map_err(error)? {
        let found = entry.map_err(error)?.file_name();
        if !names.iter().any(|name| found.eq_ignore_ascii_case(name)) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Has Windows remove a file, or a folder that is empty by then, at the next restart of the
/// PC. Windows allows this only to a program with administrator rights.
pub fn mark_for_removal_at_restart(path: &Path) -> Result<()> {
    let path = wide(path)?;
    // SAFETY: the path ends with a zero. No second path means: remove it.
    if unsafe { MoveFileExW(path.as_ptr(), null(), MOVEFILE_DELAY_UNTIL_REBOOT) } == 0 {
        return Err(last_error("MoveFileExW"));
    }
    Ok(())
}

/// Gives `value` when the error only says that the thing is not there.
fn missing_is<T>(error: WinError, value: T) -> Result<T> {
    match error.code {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(value),
        _ => Err(error),
    }
}

/// The error of a call that the standard library made.
fn from_io(call: &'static str, error: &io::Error) -> WinError {
    let code = error
        .raw_os_error()
        .map_or(ERROR_GEN_FAILURE, |code| code as u32);
    WinError { call, code }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::{
        exists, holds_only, in_use, is_held, mark_for_removal_at_restart, read_whole,
        remove_empty_folder, remove_file, replace, same_file, stays_in_use, write_new, HeldFile,
    };
    use crate::{is_elevated, own_file, system_folder};

    /// A new folder under the system's temporary folder. It is removed when the test ends,
    /// also when the test fails.
    pub(crate) struct TestFolder(pub(crate) PathBuf);

    impl TestFolder {
        pub(crate) fn new() -> TestFolder {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("CCOmem-test-win-{}-{count}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir(&folder).expect("a new folder for the test");
            TestFolder(folder)
        }
    }

    impl Drop for TestFolder {
        fn drop(&mut self) {
            // The standard library removes a link as a link, too.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Makes a junction: a link in the place of a folder, which needs no rights to make.
    pub(crate) fn junction(link: &Path, target: &Path) {
        /// Start the shell without a console window.
        const NO_WINDOW: u32 = 0x0800_0000;

        let shell = system_folder().expect("the system folder").join("cmd.exe");
        let status = Command::new(shell)
            .args(["/c", "mklink", "/J"])
            .args([link, target])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .creation_flags(NO_WINDOW)
            .status()
            .expect("the shell starts");
        assert!(status.success(), "the junction was not made");
    }

    #[test]
    fn a_file_is_written_read_and_put_in_place() {
        let test = TestFolder::new();
        let (new, place) = (test.0.join("a.exe.new"), test.0.join("a.exe"));
        fs::write(&place, b"the old one").expect("an old file");

        write_new(&new, b"the new one").expect("it is written");
        assert_eq!(read_whole(&new, 11), Ok(b"the new one".to_vec()));
        assert_eq!(read_whole(&new, 10).map_err(|e| e.code), Err(223));
        // A file that is there is never written over.
        assert_eq!(write_new(&new, b"other").map_err(|e| e.code), Err(80));
        assert_eq!(read_whole(&new, 99), Ok(b"the new one".to_vec()));

        replace(&new, &place).expect("it is put in place");
        assert_eq!(read_whole(&place, 99), Ok(b"the new one".to_vec()));
        assert_eq!(exists(&new), Ok(false));
        // And where nothing was before.
        replace(&place, &new).expect("it is put in place");
        assert_eq!(exists(&place), Ok(false));
        assert_eq!(exists(&new), Ok(true));

        assert_eq!(remove_file(&new), Ok(()));
        assert_eq!(remove_file(&new), Ok(()), "a missing file is no error");
        assert_eq!(remove_empty_folder(&new), Ok(()));
        assert!(read_whole(&new, 99).is_err());
        assert!(replace(&new, &place).is_err());
    }

    #[test]
    fn a_file_is_the_same_by_any_path() {
        let test = TestFolder::new();
        let file = test.0.join("alpha.exe");
        fs::write(&file, b"x").expect("a file");
        fs::write(test.0.join("bravo.exe"), b"x").expect("a file");

        assert_eq!(same_file(&file, &test.0.join("ALPHA.EXE")), Ok(true));
        assert_eq!(same_file(&file, &test.0.join("bravo.exe")), Ok(false));
        assert_eq!(same_file(&file, &test.0.join("none")), Ok(false));
        let none = test.0.join("none");
        assert_eq!(same_file(&none, &none), Ok(false));

        assert_eq!(holds_only(&test.0, &["alpha.exe"]), Ok(false));
        fs::remove_file(test.0.join("bravo.exe")).expect("it goes");
        assert_eq!(holds_only(&test.0, &["none", "Alpha.exe"]), Ok(true));
        fs::remove_file(&file).expect("it goes");
        assert_eq!(holds_only(&test.0, &["alpha.exe"]), Ok(true));
        assert!(holds_only(&none, &["alpha.exe"]).is_err());
    }

    /// While a file is held, nobody can put another one in its place, and it can still be
    /// read by others.
    #[test]
    fn a_held_file_stays_what_it_is() {
        let test = TestFolder::new();
        let (file, other) = (test.0.join("a.exe"), test.0.join("b.exe"));
        fs::write(&file, b"the real one").expect("a file");
        fs::write(&other, b"planted").expect("a file");

        let held = HeldFile::hold(&file).expect("it is held");
        assert!(fs::rename(&file, test.0.join("c.exe")).is_err());
        assert!(fs::write(&file, b"planted").is_err());
        assert!(fs::remove_file(&file).is_err());
        assert!(replace(&other, &file).is_err());
        assert_eq!(read_whole(&file, 99), Ok(b"the real one".to_vec()));
        for _ in 0..2 {
            assert_eq!(held.read_whole(99), Ok(b"the real one".to_vec()));
        }
        assert_eq!(held.read_whole(5).map_err(|e| e.code), Err(223));

        drop(held);
        assert_eq!(replace(&other, &file), Ok(()));
        // One that somebody is writing to cannot be held.
        let _open = fs::File::options().write(true).open(&file).expect("open");
        assert!(HeldFile::hold(&file).is_err());
    }

    #[test]
    fn a_running_program_is_in_use() {
        let test = TestFolder::new();
        let file = test.0.join("a.exe");
        assert_eq!(in_use(&file), Ok(false), "a missing file");
        fs::write(&file, b"MZ").expect("a file");
        assert_eq!(in_use(&file), Ok(false));

        let held = fs::File::open(&file).expect("it opens");
        assert_eq!(in_use(&file), Ok(true));
        drop(held);
        assert_eq!(in_use(&file), Ok(false));
        assert_eq!(fs::read(&file).expect("it is there"), b"MZ");

        let own = own_file().expect("this program's file");
        assert_eq!(in_use(&own), Ok(true), "a program that is running");
    }

    /// Only a program that keeps others from writing holds a file.
    #[test]
    fn a_file_that_is_held_shows_it() {
        let test = TestFolder::new();
        let file = test.0.join("run.lock");
        assert_eq!(is_held(&file), Ok(false), "a missing file");
        assert!(!file.exists(), "looking makes none");
        assert_eq!(is_held(&test.0.join("none").join("run.lock")), Ok(false));
        fs::write(&file, b"").expect("a file");
        assert_eq!(is_held(&file), Ok(false), "one that was left");

        for (share, held) in [(0, true), (1, true), (2, false), (7, false)] {
            let holder = fs::File::options()
                .write(true)
                .share_mode(share)
                .open(&file)
                .expect("it opens");
            assert_eq!(is_held(&file), Ok(held), "{share}");
            drop(holder);
            assert_eq!(is_held(&file), Ok(false));
        }
    }

    /// The wait ends when the file is free, and after its limit when it is not.
    #[test]
    fn a_file_has_a_while_to_become_free() {
        let test = TestFolder::new();
        let file = test.0.join("a.exe");
        fs::write(&file, b"MZ").expect("a file");
        let long = Duration::from_secs(60);
        assert_eq!(stays_in_use(&file, Duration::ZERO), Ok(false));

        let held = fs::File::open(&file).expect("it opens");
        let began = Instant::now();
        assert_eq!(stays_in_use(&file, Duration::from_millis(300)), Ok(true));
        assert!(began.elapsed() >= Duration::from_millis(300));

        let holder = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        let began = Instant::now();
        assert_eq!(stays_in_use(&file, long), Ok(false));
        assert!(began.elapsed() < long / 2, "it did not wait to its limit");
        holder.join().expect("it ended");
    }

    #[test]
    fn a_link_or_a_folder_is_not_read() {
        let test = TestFolder::new();
        let folder = test.0.join("folder");
        fs::create_dir(&folder).expect("a folder");
        fs::write(folder.join("file"), b"x").expect("a file");
        junction(&test.0.join("link"), &folder);

        assert!(read_whole(&folder, 99).is_err());
        assert!(read_whole(&test.0.join("link"), 99).is_err());
        assert!(remove_file(&folder).is_err());
        assert!(remove_empty_folder(&folder).is_err(), "it is not empty");
        assert!(folder.join("file").exists());
    }

    /// Windows keeps the list of what goes at a restart in the machine's half of the
    /// registry, and refuses to write there without administrator rights.
    #[test]
    fn marking_for_a_restart_needs_rights() {
        if is_elevated() != Ok(false) {
            println!("skipped: this test process has administrator rights");
            return;
        }
        let test = TestFolder::new();
        let file = test.0.join("a");
        fs::write(&file, b"x").expect("a file");

        let marked = mark_for_removal_at_restart(&file);

        assert_eq!(marked.map_err(|error| error.code), Err(5));
    }
}
