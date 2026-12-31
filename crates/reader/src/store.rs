//! What the reader keeps on disk for each Windows user: the ids of the characters they
//! said to skip.
//!
//! Each user has a file of their own in one folder. Its name holds the security identifier
//! of the user, which is checked before it is used ([`Sid`]). The file is plain text: a
//! first line that says what it is, and then one id on each line.

use crate::world::lock;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The most ids that are kept for one user.
pub const MAX_SKIPPED: usize = 1024;

/// The most bytes that are read from a file. A full list is shorter than this.
const MAX_FILE: u64 = 64 * 1024;

/// The first line of a file.
const FIRST_LINE: &str = "ccomem skip 1\n";

/// The most characters that a security identifier may have.
const LONGEST_SID: usize = 184;

/// The text of a security identifier, which Windows names a user by. It is well formed:
/// `S-1-` and then numbers with one dash between each two. So nothing in it can lead a
/// path elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Sid(String);

impl Sid {
    /// The identifier that this text is, if it is well formed.
    pub fn parse(text: &str) -> Option<Sid> {
        let number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        let numbers = text.strip_prefix("S-1-")?;
        let good = text.len() <= LONGEST_SID && numbers.split('-').all(number);
        good.then(|| Sid(text.to_string()))
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Why a list was not changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    /// It holds [`MAX_SKIPPED`] ids already.
    Full,
    /// The file could not be written.
    File(io::ErrorKind),
}

/// The skip lists of all users.
#[derive(Debug)]
pub struct Store {
    folder: PathBuf,
    lists: Mutex<BTreeMap<Sid, BTreeSet<u64>>>,
}

impl Store {
    /// Reads the lists that are kept in this folder. The folder must be there.
    ///
    /// A file that is not what this program writes is renamed, with `.broken` after its
    /// name, and that user's list is empty. Files with other names are left alone.
    pub fn open(folder: &Path) -> io::Result<Store> {
        let mut lists = BTreeMap::new();
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(sid) = name.to_str().and_then(user_of) else {
                continue;
            };
            let path = entry.path();
            let mut bytes = Vec::new();
            // One byte more than is allowed shows that a file is too long.
            File::open(&path)?
                .take(MAX_FILE + 1)
                .read_to_end(&mut bytes)?;
            match read_list(&bytes) {
                Some(list) => {
                    lists.insert(sid, list);
                }
                None => fs::rename(&path, folder.join(format!("{}.broken", file_name(&sid))))?,
            }
        }
        Ok(Store {
            folder: folder.to_path_buf(),
            lists: Mutex::new(lists),
        })
    }

    /// The ids that this user said to skip.
    pub fn skipped(&self, user: &Sid) -> BTreeSet<u64> {
        lock(&self.lists).get(user).cloned().unwrap_or_default()
    }

    /// Puts an id on the user's list. Says whether that changed anything.
    pub fn skip(&self, user: &Sid, uid: u64) -> Result<bool, StoreError> {
        self.change(user, |list| list.insert(uid))
    }

    /// Takes an id off the user's list. Says whether that changed anything.
    pub fn unskip(&self, user: &Sid, uid: u64) -> Result<bool, StoreError> {
        self.change(user, |list| list.remove(&uid))
    }

    /// Changes a list on disk first, and then here. So what a caller was told is kept.
    fn change(
        &self,
        user: &Sid,
        change: impl FnOnce(&mut BTreeSet<u64>) -> bool,
    ) -> Result<bool, StoreError> {
        let mut lists = lock(&self.lists);
        let mut list = lists.get(user).cloned().unwrap_or_default();
        if !change(&mut list) {
            return Ok(false);
        }
        if list.len() > MAX_SKIPPED {
            return Err(StoreError::Full);
        }
        self.write(user, &list)
            .map_err(|error| StoreError::File(error.kind()))?;
        lists.insert(user.clone(), list);
        Ok(true)
    }

    /// Writes a new file and then gives it the name of the old one. So at every moment
    /// there is one whole file under that name.
    fn write(&self, user: &Sid, list: &BTreeSet<u64>) -> io::Result<()> {
        let mut text = FIRST_LINE.to_string();
        for uid in list {
            text.push_str(&format!("{uid}\n"));
        }
        let new = self.folder.join(format!("skip-{}.new", user.as_str()));
        let mut file = File::create(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&new, self.folder.join(file_name(user)))
    }
}

/// The name of a user's file.
fn file_name(user: &Sid) -> String {
    format!("skip-{}.txt", user.as_str())
}

/// The user whose file has this name, if it is the name of such a file.
fn user_of(name: &str) -> Option<Sid> {
    Sid::parse(name.strip_prefix("skip-")?.strip_suffix(".txt")?)
}

/// The ids in a file, or `None` when it is not what [`Store::write`] writes.
fn read_list(bytes: &[u8]) -> Option<BTreeSet<u64>> {
    if bytes.len() as u64 > MAX_FILE {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let lines = text.strip_prefix(FIRST_LINE)?;
    let mut list = BTreeSet::new();
    for line in lines.split_inclusive('\n') {
        // A last line without its end was cut off, and may be a part of a number.
        let digits = line.strip_suffix('\n')?;
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        list.insert(digits.parse().ok()?);
    }
    (list.len() <= MAX_SKIPPED).then_some(list)
}
