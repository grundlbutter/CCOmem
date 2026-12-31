//! What is known of the characters of each Windows account: one book for each, in memory and
//! in a file.
//!
//! A book is found by the security identifier of its account, and a function here that reads
//! or changes one takes that identifier. So nothing of one account's book can come to another.
//! Each account has locks of its own too: nobody waits for another account's file.
//!
//! The file is `<identifier>.book` in the reader's folder. It is read when the book is first
//! needed, and written when the book has changed, at most every 10 seconds. It is written
//! beside the old one and then takes its name, so there is always one whole file. A file that
//! is no book is put aside under the name `<identifier>.book.bad`.

use crate::store::{Sid, Store};
use crate::world::{lock, BookSource};
use crate::{note, Word};
use ccomem_core::book::{Book, Seen};
use ccomem_core::bookfile::{from_bytes, to_bytes, MAX_FILE};
use ccomem_core::builds::SERIAL;
use ccomem_core::kinds::Event;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// How long, in milliseconds, at least lies between two writes of one file that are only due
/// because the book changed.
pub const SAVE_EVERY: u64 = 10_000;

/// The books of all accounts.
#[derive(Debug)]
pub struct Books {
    folder: PathBuf,
    /// Says which characters each book has to leave out.
    store: Store,
    shelves: Mutex<BTreeMap<Sid, Arc<Shelf>>>,
}

/// The place of one account's book. Whoever takes both locks takes `file` first.
#[derive(Debug, Default)]
struct Shelf {
    /// Held while the file is written. In it: when the next write is due at the earliest.
    file: Mutex<u64>,
    open: Mutex<Open>,
}

#[derive(Debug, Default)]
struct Open {
    /// `None` until the file was read.
    book: Option<Book>,
    /// The change of the book that the file has.
    saved: u64,
    /// Whether anything was put into the book since the last write, a newer time too.
    touched: bool,
    /// Which character is read in which client.
    online: BTreeMap<u32, u64>,
}

impl Books {
    /// The books that are kept in this folder. `store` says which characters to leave out.
    ///
    /// A new file that never took the place of the old one, because the reader failed in
    /// between, is removed. Only one reader at a time has the folder.
    pub fn new(folder: &Path, store: Store) -> Books {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().ends_with(".book.new") {
                // What stays is written over, or removed by a skip.
                let _ = fs::remove_file(entry.path());
            }
        }
        Books {
            folder: folder.to_path_buf(),
            store,
            shelves: Mutex::default(),
        }
    }

    /// Puts down what a look at a client showed. Says whether the book changed, or who is
    /// online. `client` is a number that no other client has.
    pub fn look(&self, user: &Sid, client: u32, seen: &Seen, now: u64) -> bool {
        let shelf = self.shelf(user);
        let mut open = self.open(user, &shelf);
        let came = open.online.insert(client, seen.uid) != Some(seen.uid);
        let Some(book) = &mut open.book else {
            return came;
        };
        let changed = book.look_from(client, seen, now);
        open.touched |= changed || book.character(seen.uid).is_some();
        came || changed
    }

    /// Puts down what a message to the character `uid` said. Says whether the book changed.
    pub fn heard(
        &self,
        user: &Sid,
        uid: u64,
        events: &[Event],
        now: u64,
        map: Option<u32>,
    ) -> bool {
        let shelf = self.shelf(user);
        let mut open = self.open(user, &shelf);
        let Some(book) = &mut open.book else {
            return false;
        };
        let changed = book.feed(uid, events, now, map, false);
        open.touched |= book.character(uid).is_some();
        changed
    }

    /// Messages to the character `uid` may have been missed.
    pub fn missed(&self, user: &Sid, uid: u64) {
        if let Some(book) = &mut self.open(user, &self.shelf(user)).book {
            book.messages_missed(uid);
        }
    }

    /// The character that this client showed is no longer in it.
    pub fn gone(&self, user: &Sid, client: u32) {
        let shelf = self.shelf(user);
        let mut open = self.open(user, &shelf);
        let Some(uid) = open.online.remove(&client) else {
            return;
        };
        // The same character may be in a second client.
        if open.online.values().any(|other| *other == uid) {
            return;
        }
        if let Some(book) = &mut open.book {
            book.client_gone(uid);
        }
    }

    /// Drops all that is kept of a character, in memory and on disk, and takes nothing more of
    /// it. A file that was put aside may hold it too, and so may one that was not finished.
    /// Both are removed.
    ///
    /// After an error the file may still have it. The same call tries again.
    pub fn skip(&self, user: &Sid, uid: u64) -> io::Result<()> {
        let shelf = self.shelf(user);
        let mut file = lock(&shelf.file);
        let unsaved = {
            let mut open = self.open(user, &shelf);
            let saved = open.saved;
            let book = open.book.as_mut().ok_or(ErrorKind::PermissionDenied)?;
            book.skip(uid);
            book.rev() != saved
        };
        if unsaved {
            self.write(user, &shelf, &mut file, 0)?;
        }
        let remove = |more| match fs::remove_file(self.path(user, more)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
        // One that stays does not keep the other.
        remove(".bad").and(remove(".new"))
    }

    /// Takes the character again, from the next looks on.
    pub fn unskip(&self, user: &Sid, uid: u64) {
        if let Some(book) = &mut self.open(user, &self.shelf(user)).book {
            book.unskip(uid);
        }
    }

    /// Writes every book that has changed and was not written within the last
    /// [`SAVE_EVERY`]. `now` counts milliseconds.
    pub fn save_due(&self, now: u64) {
        self.save(now, |open, next| {
            let changed = |book: &Book| book.rev() != open.saved;
            now >= next && open.book.as_ref().is_some_and(changed)
        });
    }

    /// Writes every book that something was put into since it was written. For the end of the
    /// program.
    pub fn save_all(&self) {
        self.save(0, |open, _| open.touched);
    }

    fn save(&self, now: u64, due: impl Fn(&Open, u64) -> bool) {
        let shelves: Vec<(Sid, Arc<Shelf>)> = lock(&self.shelves)
            .iter()
            .map(|(user, shelf)| (user.clone(), Arc::clone(shelf)))
            .collect();
        for (user, shelf) in shelves {
            let mut file = lock(&shelf.file);
            let due = due(&lock(&shelf.open), *file);
            if due && self.write(&user, &shelf, &mut file, now).is_err() {
                note(Word::BookNotSaved, &[]);
            }
        }
    }

    /// Writes the file of one book. Whoever calls this holds the lock of the file. The book is
    /// locked only while its bytes are made, so no look waits for the disk.
    fn write(&self, user: &Sid, shelf: &Shelf, next: &mut u64, now: u64) -> io::Result<()> {
        *next = now.saturating_add(SAVE_EVERY).max(*next);
        let (bytes, rev) = {
            let mut open = lock(&shelf.open);
            open.touched = false;
            match &open.book {
                Some(book) => (to_bytes(book), book.rev()),
                None => return Ok(()),
            }
        };
        let written = self.replace(user, &bytes);
        let mut open = lock(&shelf.open);
        match written {
            Ok(()) => open.saved = rev,
            Err(_) => open.touched = true,
        }
        written
    }

    fn replace(&self, user: &Sid, bytes: &[u8]) -> io::Result<()> {
        let new = self.path(user, ".new");
        let written = File::create(&new)
            .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
            .and_then(|()| fs::rename(&new, self.path(user, "")));
        if written.is_err() {
            let _ = fs::remove_file(&new);
        }
        written
    }

    fn path(&self, user: &Sid, more: &str) -> PathBuf {
        self.folder.join(format!("{}.book{more}", user.as_str()))
    }

    fn shelf(&self, user: &Sid) -> Arc<Shelf> {
        Arc::clone(lock(&self.shelves).entry(user.clone()).or_default())
    }

    /// The open book of an account. It is read from its file if it was not yet.
    fn open<'a>(&self, user: &Sid, shelf: &'a Shelf) -> MutexGuard<'a, Open> {
        let mut open = lock(&shelf.open);
        if open.book.is_none() {
            if let Some(mut book) = self.read(user) {
                open.saved = book.rev();
                for uid in self.store.skipped(user) {
                    book.skip(uid);
                }
                open.book = Some(book);
            }
        }
        open
    }

    /// Reads the file of an account. A book without a character when there is none, or when it
    /// is no book: then it is put aside. `None` when it cannot be read, or not be put aside.
    /// Then nothing is kept, because writing would destroy it, and the next call tries again.
    fn read(&self, user: &Sid) -> Option<Book> {
        let path = self.path(user, "");
        let bytes = File::open(&path).and_then(|file| {
            let mut bytes = Vec::new();
            // One byte more than is allowed shows that it is too long.
            file.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes)?;
            Ok(bytes)
        });
        let book = match bytes {
            Ok(bytes) => from_bytes(&bytes),
            Err(error) if error.kind() == ErrorKind::NotFound => return Some(Book::new()),
            Err(_) => {
                note(Word::BookRefused, &[]);
                return None;
            }
        };
        if book.is_some() {
            return book;
        }
        note(Word::BookRefused, &[]);
        let aside = fs::rename(&path, self.path(user, ".bad"));
        aside.is_ok().then(Book::new)
    }
}

impl BookSource for Arc<Books> {
    fn book_json(&self, user_sid: &str, _skip: &BTreeSet<u64>) -> String {
        // The book left out the skipped ones already.
        let book = |user: Sid| {
            let shelf = self.shelf(&user);
            let open = self.open(&user, &shelf);
            open.book.as_ref().map(Book::characters_json)
        };
        let known = Sid::parse(user_sid).and_then(book);
        known.unwrap_or_else(|| "[]".to_string())
    }

    fn online(&self, user_sid: &str) -> Vec<u64> {
        let online = |user: Sid| -> BTreeSet<u64> {
            let shelf = self.shelf(&user);
            let open = lock(&shelf.open);
            open.online.values().copied().collect()
        };
        let online = Sid::parse(user_sid).map(online).unwrap_or_default();
        online.into_iter().collect()
    }

    fn serial(&self) -> u64 {
        SERIAL
    }

    fn set_skip(&self, user_sid: &str, uid: u64, skip: bool) -> bool {
        let Some(user) = Sid::parse(user_sid) else {
            return false;
        };
        if skip {
            return self.skip(&user, uid).is_ok();
        }
        self.unskip(&user, uid);
        true
    }
}
