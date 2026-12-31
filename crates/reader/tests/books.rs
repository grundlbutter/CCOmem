//! The books of the Windows accounts and their files.

#[path = "common/game.rs"]
mod game;

use ccomem_core::book::Seen;
use ccomem_core::kinds::Event;
use ccomem_reader::books::{Books, SAVE_EVERY};
use ccomem_reader::store::{Sid, Store};
use ccomem_reader::world::BookSource;
use ccomem_win_read::{is_elevated, Owner};
use game::Folder;
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::{symlink_file, OpenOptionsExt};
use std::sync::Arc;

const ALPHA: u64 = 1_000_101;
const BRAVO: u64 = 1_000_202;
const T: u64 = 1_900_000_000;

fn user(last: u32) -> Sid {
    Sid::parse(&format!("S-1-5-21-1-2-3-{last}")).unwrap()
}

fn books(folder: &Folder) -> Arc<Books> {
    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    Arc::new(Books::new(&folder.0, store))
}

fn seen(uid: u64, name: &str, level: u32) -> Seen {
    Seen {
        uid,
        name: name.to_string(),
        level,
        silver: Some(5),
        map_id: Some(1002),
        bag: Some(Vec::new()),
        bag_holes: 0,
        worn: None,
        worn_holes: [false; 8],
    }
}

/// Two equal looks, so that the character is in the book.
fn enter(books: &Books, user: &Sid, client: u32, uid: u64, name: &str) {
    books.look(user, client, &seen(uid, name, 70), T);
    books.look(user, client, &seen(uid, name, 70), T + 1);
}

fn json(books: &Arc<Books>, user: &Sid) -> String {
    books.book_json(user.as_str(), &BTreeSet::new())
}

fn file(folder: &Folder, user: &Sid) -> std::path::PathBuf {
    folder.0.join(format!("{}.book", user.as_str()))
}

fn holds(bytes: &[u8], name: &str) -> bool {
    bytes
        .windows(name.len())
        .any(|part| part == name.as_bytes())
}

#[test]
fn a_book_comes_back_from_its_file() {
    let folder = Folder::new();
    let first = books(&folder);
    let me = user(1);
    assert_eq!(json(&first, &me), "[]");
    first.save_all();
    assert_eq!(
        folder.names(),
        [""; 0],
        "a book without anything has no file"
    );
    enter(&first, &me, 1, ALPHA, "Alpha");
    first.save_due(0);
    assert_eq!(folder.names(), ["S-1-5-21-1-2-3-1.book"]);
    let again = books(&folder);
    assert!(json(&again, &me).contains("\"Alpha\""));
    assert_eq!(json(&again, &me), json(&first, &me));
    // Who is online is not in the file.
    assert_eq!(first.online(me.as_str()), [ALPHA]);
    assert_eq!(again.online(me.as_str()), []);
    // A time that moved on is written at the end only.
    let before = fs::read(file(&folder, &me)).unwrap();
    first.look(&me, 1, &seen(ALPHA, "Alpha", 70), T + 90);
    first.save_due(100_000);
    assert_eq!(fs::read(file(&folder, &me)).unwrap(), before);
    first.save_all();
    assert_ne!(fs::read(file(&folder, &me)).unwrap(), before);
}

#[test]
fn a_minute_of_changes_is_six_writes() {
    let folder = Folder::new();
    let books = books(&folder);
    let me = user(1);
    enter(&books, &me, 1, ALPHA, "Alpha");
    let mut writes = 0;
    let mut before = Vec::new();
    // Something changes with every look, and the books are saved every 2 seconds.
    for second in 0..60 {
        let level = 71 + second as u32;
        assert!(books.look(&me, 1, &seen(ALPHA, "Alpha", level), T + 2 + second));
        if second % 2 == 1 {
            books.save_due(second * 1_000);
            let now = fs::read(file(&folder, &me)).unwrap_or_default();
            writes += u32::from(now != before);
            before = now;
        }
    }
    assert_eq!(writes, 6);
    assert_eq!(SAVE_EVERY, 10_000);
}

/// Somebody put a file where a new book is written, and holds it open to read along. `sharing`
/// says what others may do with it meanwhile.
fn planted(path: &std::path::Path, sharing: u32) -> fs::File {
    fs::write(path, "planted").unwrap();
    let mut open = fs::OpenOptions::new();
    open.read(true).share_mode(sharing).open(path).unwrap()
}

fn read_along(held: &mut fs::File) -> Vec<u8> {
    let mut bytes = Vec::new();
    held.seek(SeekFrom::Start(0)).unwrap();
    held.read_to_end(&mut bytes).unwrap();
    bytes
}

/// To read and to write, but not to remove.
const NOT_REMOVED: u32 = 3;
/// All three.
const ALL: u32 = 7;

#[test]
fn a_file_that_somebody_holds_open_gets_no_book() {
    for (sharing, before_the_start) in [
        (NOT_REMOVED, true),
        (NOT_REMOVED, false),
        (ALL, true),
        (ALL, false),
    ] {
        let folder = Folder::new();
        let me = user(1);
        let new = file(&folder, &me).with_extension("book.new");
        let first = before_the_start.then(|| planted(&new, sharing));
        let books = books(&folder);
        let mut held = first.unwrap_or_else(|| planted(&new, sharing));

        enter(&books, &me, 1, ALPHA, "Alpha");
        books.save_all();

        assert_eq!(read_along(&mut held), b"planted", "{sharing}");
        if sharing == NOT_REMOVED {
            assert_eq!(folder.names(), ["S-1-5-21-1-2-3-1.book.new"]);
        }
        // Nothing is lost: once nobody holds that file, the book is saved.
        drop(held);
        books.save_all();
        assert_eq!(folder.names(), ["S-1-5-21-1-2-3-1.book"]);
        assert!(holds(&fs::read(file(&folder, &me)).unwrap(), "Alpha"));
    }
}

/// The real reader takes only files of administrators or the system for its own.
#[test]
fn a_planted_book_is_not_taken_for_the_readers_own() {
    if is_elevated() != Ok(false) {
        println!("skipped: what this process makes belongs to administrators");
        return;
    }
    let folder = Folder::new();
    let me = user(1);
    let forger = books(&folder);
    enter(&forger, &me, 1, ALPHA, "Alpha");
    forger.save_all();

    let store = Store::open(&folder.0, Owner::Administrators).unwrap();
    let real = Arc::new(Books::new(&folder.0, store));

    assert_eq!(json(&real, &me), "[]");
    assert_eq!(folder.names(), ["S-1-5-21-1-2-3-1.book.bad"]);
    // Nor does it write a book that would belong to somebody else.
    enter(&real, &me, 1, BRAVO, "Bravo");
    real.save_all();
    assert_eq!(folder.names(), ["S-1-5-21-1-2-3-1.book.bad"]);
}

/// A link in the place of one account's book would lead to the book of another.
#[test]
fn a_link_is_no_book() {
    let folder = Folder::new();
    let (me, other) = (user(1), user(2));
    let first = books(&folder);
    enter(&first, &other, 1, BRAVO, "Bravo");
    first.save_all();
    let link = file(&folder, &me);
    if symlink_file(file(&folder, &other), &link).is_err() {
        println!("skipped: this account may not make a link to a file");
        return;
    }

    let second = books(&folder);

    assert_eq!(json(&second, &me), "[]");
    assert!(json(&second, &other).contains("Bravo"));
}

#[test]
fn a_damaged_file_is_put_aside() {
    let folder = Folder::new();
    let me = user(1);
    fs::write(file(&folder, &me).with_extension("book.bad"), "older").unwrap();
    fs::write(file(&folder, &me), "no book").unwrap();
    let books = books(&folder);
    assert_eq!(json(&books, &me), "[]");
    assert_eq!(folder.names(), ["S-1-5-21-1-2-3-1.book.bad"]);
    let aside = folder.0.join("S-1-5-21-1-2-3-1.book.bad");
    assert_eq!(fs::read(&aside).unwrap(), b"no book");
    // A fresh book takes its place.
    enter(&books, &me, 1, ALPHA, "Alpha");
    books.save_due(0);
    assert!(json(&self::books(&folder), &me).contains("Alpha"));
}

#[test]
fn what_cannot_be_read_is_not_written_over() {
    let folder = Folder::new();
    let me = user(1);
    // Something that is no file, and that cannot be put aside.
    fs::create_dir(file(&folder, &me)).unwrap();
    fs::create_dir_all(folder.0.join("S-1-5-21-1-2-3-1.book.bad/more")).unwrap();
    let books = books(&folder);
    enter(&books, &me, 1, ALPHA, "Alpha");
    assert_eq!(json(&books, &me), "[]");
    books.save_all();
    assert!(file(&folder, &me).is_dir());
    assert!(!books.set_skip(me.as_str(), ALPHA, true));
    // Once the way is free, all goes on.
    fs::remove_dir(file(&folder, &me)).unwrap();
    enter(&books, &me, 1, ALPHA, "Alpha");
    assert!(json(&books, &me).contains("Alpha"));
}

#[test]
fn a_skipped_character_leaves_the_file() {
    let folder = Folder::new();
    let me = user(1);
    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    let books = Arc::new(Books::new(&folder.0, store.clone()));
    enter(&books, &me, 1, ALPHA, "Alpha");
    enter(&books, &me, 2, BRAVO, "Bravo");
    books.save_due(0);
    let read = || fs::read(file(&folder, &me)).unwrap();
    assert!(holds(&read(), "Alpha") && holds(&read(), "Bravo"));
    // Another one that was put aside may hold it as well.
    fs::copy(
        file(&folder, &me),
        folder.0.join("S-1-5-21-1-2-3-1.book.bad"),
    )
    .unwrap();

    // At once, although the last write was a moment ago.
    store.skip(&me, ALPHA).unwrap();
    assert!(books.set_skip(me.as_str(), ALPHA, true));
    assert!(!holds(&read(), "Alpha") && holds(&read(), "Bravo"));
    let names = ["S-1-5-21-1-2-3-1.book", "skip-S-1-5-21-1-2-3-1.txt"];
    assert_eq!(folder.names(), names);
    enter(&books, &me, 1, ALPHA, "Alpha");
    assert!(!json(&books, &me).contains("Alpha"));

    // Also after a start with a file that still has it.
    store.unskip(&me, ALPHA).unwrap();
    books.set_skip(me.as_str(), ALPHA, false);
    enter(&books, &me, 1, ALPHA, "Alpha");
    assert!(json(&books, &me).contains("Alpha"));
    books.save_all();
    store.skip(&me, ALPHA).unwrap();
    let again = self::books(&folder);
    assert!(!json(&again, &me).contains("Alpha"));
    again.save_due(0);
    assert!(!holds(&read(), "Alpha"));
}

#[test]
fn two_accounts_have_nothing_in_common() {
    let folder = Folder::new();
    let books = books(&folder);
    let (me, other) = (user(1), user(2));
    enter(&books, &me, 1, ALPHA, "Alpha");
    enter(&books, &other, 2, BRAVO, "Bravo");
    let gold = [Event::WarehouseGold { amount: 777_001 }];
    // A message to a character of the other account is nobody's.
    assert!(!books.heard(&me, BRAVO, &gold, T + 2, None));
    assert!(books.heard(&me, ALPHA, &gold, T + 2, None));
    // Nor does one account's skip or end change the other's.
    assert!(books.set_skip(other.as_str(), ALPHA, true));
    books.gone(&other, 1);
    books.missed(&other, ALPHA);
    assert_eq!(books.online(me.as_str()), [ALPHA]);
    assert_eq!(books.online(other.as_str()), [BRAVO]);
    let (mine, theirs) = (json(&books, &me), json(&books, &other));
    assert!(mine.contains("Alpha") && mine.contains("777001") && !mine.contains("Bravo"));
    assert!(theirs.contains("Bravo") && !theirs.contains("Alpha") && !theirs.contains("777001"));
    books.save_all();
    let read = |user| fs::read(file(&folder, user)).unwrap();
    assert!(!holds(&read(&me), "Bravo") && !holds(&read(&other), "Alpha"));
    // A text that is no identifier leads to no file.
    for text in ["", "..", "S-1-5-18/../x", "S-1-"] {
        assert_eq!(books.book_json(text, &BTreeSet::new()), "[]");
        assert_eq!(books.online(text), []);
        assert!(!books.set_skip(text, ALPHA, true));
    }
    assert_eq!(folder.names().len(), 2);
}

#[test]
fn one_in_two_clients_is_online_once() {
    let folder = Folder::new();
    let books = books(&folder);
    let me = user(1);
    enter(&books, &me, 1, ALPHA, "Alpha");
    enter(&books, &me, 2, ALPHA, "Alpha");
    assert_eq!(books.online(me.as_str()), [ALPHA]);
    books.gone(&me, 1);
    assert_eq!(books.online(me.as_str()), [ALPHA]);
    books.gone(&me, 2);
    assert_eq!(books.online(me.as_str()), []);
}

#[test]
fn an_unfinished_file_is_removed() {
    let folder = Folder::new();
    let me = user(1);
    let new = folder.0.join("S-1-5-21-1-2-3-1.book.new");
    // At the start, whoever's it is.
    fs::write(&new, "Alpha").unwrap();
    let books = books(&folder);
    assert_eq!(folder.names(), [""; 0]);
    // One that was left later goes with the skip, and so does the one put aside.
    fs::write(&new, "Alpha").unwrap();
    fs::write(folder.0.join("S-1-5-21-1-2-3-1.book.bad"), "Alpha").unwrap();
    assert!(books.set_skip(me.as_str(), ALPHA, true));
    assert!(folder.names().iter().all(|name| name.ends_with(".book")));
}
