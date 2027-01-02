//! The settings file: one JSON object in one file, read and changed one key at a time.
//!
//! More than one program keeps settings in the same file, and a later version of a program
//! can keep keys that this one does not know. So nothing here holds the settings in memory:
//! every read reads the file, and every change reads the file again, changes its one key, and
//! writes the whole object back. The values of all other keys are kept. Their layout is not:
//! the object is written afresh, with its keys in order.
//!
//! A change is written to a file beside the settings file, with `.new` after its name. Only
//! when that file is whole and flushed does it take the place of the settings file, in one
//! step. A change that fails on the way leaves the settings file as it was.
//!
//! A file that is there and is not a settings file is damaged. It is reported, and it is
//! never written over: what happens to it is for a person to decide.
//!
//! Two limits come from reading numbers the way the other crates read them: a whole number
//! too large for 64 bits is written back as a number with a fraction, and such a number can
//! differ from the one read in its last digit.

#![forbid(unsafe_code)]

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use ccomem_ports::{Store, StoreError};
use serde_json::{Map, Value};

/// The largest settings file that is read, in bytes: 1 MiB. A larger file is damaged, and a
/// change that would make a larger file is refused.
pub const LARGEST_FILE: u64 = 1024 * 1024;

/// How long a change waits for its turn while other programs write, and how long it waits
/// between two tries. Nobody gives out the turns in order, and on a busy disk one write can
/// take a good part of a second.
const PATIENCE: Duration = Duration::from_secs(5);
const WAIT: Duration = Duration::from_millis(10);

/// Why a settings file could not be opened. It says only that much: it never holds anything
/// that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    /// The file is there, but it is not a settings file: it is not UTF-8, it is not one JSON
    /// object, or it is larger than [`LARGEST_FILE`].
    Damaged,
    /// The file is there, but it could not be read.
    CouldNotRead,
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SettingsError::Damaged => "the settings file is damaged",
            SettingsError::CouldNotRead => "the settings file could not be read",
        })
    }
}

impl std::error::Error for SettingsError {}

/// A settings file. It is a [`Store`]: one key is read or changed at a time.
#[derive(Debug)]
pub struct FileStore {
    /// The settings file.
    path: PathBuf,
    /// The file beside it that a change is written to first.
    new_path: PathBuf,
}

impl FileStore {
    /// Opens the settings file at `path`. A file that is missing is an empty object, and so
    /// is one in a folder that is missing. Nothing is made or written here.
    ///
    /// A file that is there must be UTF-8, one JSON object, and no larger than
    /// [`LARGEST_FILE`]. Anything else is [`SettingsError::Damaged`].
    pub fn open(path: &Path) -> Result<FileStore, SettingsError> {
        read(path)?;
        let mut new_path = path.as_os_str().to_os_string();
        new_path.push(".new");
        Ok(FileStore {
            path: path.to_path_buf(),
            new_path: PathBuf::from(new_path),
        })
    }

    /// Makes the folder of the file when only that one folder is missing.
    fn make_folder(&self) -> io::Result<()> {
        match self.path.parent() {
            Some(folder) if !folder.as_os_str().is_empty() && !folder.is_dir() => {
                fs::create_dir(folder)
            }
            _ => Ok(()),
        }
    }

    /// Opens the file that a change is written to first, empty. While it is open no other
    /// program can write to it, so the program that has it open has the turn to change the
    /// settings. Another program's turn is waited for, for as long as [`PATIENCE`] says.
    fn take_turn(&self) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;

            // Others may read the file and give it another name, and may not write to it.
            const SHARE_READ: u32 = 1;
            const SHARE_DELETE: u32 = 4;
            options.share_mode(SHARE_READ | SHARE_DELETE);
        }

        let began = Instant::now();
        loop {
            match options.open(&self.new_path) {
                Err(error) if another_has_the_turn(&error) && began.elapsed() < PATIENCE => {
                    thread::sleep(WAIT);
                }
                opened => return opened,
            }
        }
    }

    /// Reads the settings, changes one key, and writes them whole into `new_file`, which then
    /// takes the place of the settings file.
    fn change(
        &self,
        new_file: &mut File,
        key: &str,
        value: Option<Value>,
    ) -> Result<(), StoreError> {
        let mut settings = read(&self.path).map_err(|_| StoreError::CouldNotRead)?;
        match value {
            Some(value) => settings.insert(key.to_string(), value),
            None => settings.remove(key),
        };

        let mut text = serde_json::to_vec_pretty(&Value::Object(settings))
            .map_err(|_| StoreError::CouldNotWrite)?;
        text.push(b'\n');
        if text.len() as u64 > LARGEST_FILE {
            return Err(StoreError::CouldNotWrite);
        }
        new_file
            .write_all(&text)
            .and_then(|()| new_file.sync_all())
            .and_then(|()| fs::rename(&self.new_path, &self.path))
            .map_err(|_| StoreError::CouldNotWrite)
    }
}

impl Store for FileStore {
    /// Reads the file and gives the value of one key. A file that cannot be read, or that is
    /// damaged, gives no value.
    fn get(&self, key: &str) -> Option<Value> {
        read(&self.path).ok()?.remove(key)
    }

    /// Reads the file again, changes one key, and writes the whole object back. A damaged
    /// file is not written over: that is [`StoreError::CouldNotRead`].
    fn set(&mut self, key: &str, value: Option<Value>) -> Result<(), StoreError> {
        self.make_folder().map_err(|_| StoreError::CouldNotWrite)?;
        let mut new_file = self.take_turn().map_err(|_| StoreError::CouldNotWrite)?;

        let changed = self.change(&mut new_file, key, value);
        if changed.is_err() {
            // The half-done file is of no use. The settings file itself was not touched.
            let _ = fs::remove_file(&self.new_path);
        }
        changed
    }
}

/// Reads a settings file. A missing file is an empty object.
fn read(path: &Path) -> Result<Map<String, Value>, SettingsError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(_) => return Err(SettingsError::CouldNotRead),
    };
    // One byte more than the limit is asked for, to see whether there is more.
    let mut bytes = Vec::new();
    file.take(LARGEST_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| SettingsError::CouldNotRead)?;
    if bytes.len() as u64 > LARGEST_FILE {
        return Err(SettingsError::Damaged);
    }

    // Some editors put this mark at the start of a file.
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| SettingsError::Damaged)?;
    match serde_json::from_str(text) {
        Ok(Value::Object(settings)) => Ok(settings),
        _ => Err(SettingsError::Damaged),
    }
}

/// Whether a file could not be opened because another program has it open for writing. Only
/// Windows says so. Elsewhere two programs that write at the same moment are not kept apart.
fn another_has_the_turn(error: &io::Error) -> bool {
    /// Windows' number for "another program is using the file".
    const SHARING_VIOLATION: i32 = 32;

    cfg!(windows) && error.raw_os_error() == Some(SHARING_VIOLATION)
}
