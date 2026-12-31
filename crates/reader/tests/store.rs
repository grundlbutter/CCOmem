//! The skip lists on disk.

#[path = "common/game.rs"]
mod game;

use ccomem_reader::store::{Sid, Store, StoreError, MAX_SKIPPED};
use ccomem_win_read::{is_elevated, Owner};
use game::{Folder, SOMEBODY_ELSE};
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

fn sid(text: &str) -> Sid {
    Sid::parse(text).unwrap()
}

fn ids(store: &Store, user: &str) -> Vec<u64> {
    store.skipped(&sid(user)).into_iter().collect()
}

#[test]
fn an_ill_formed_identifier_is_none() {
    let longest = format!("S-1-5{}", "-1234567890".repeat(16));
    let longest = format!("{longest}-12");
    assert_eq!(longest.len(), 184);
    for good in ["S-1-5-18", SOMEBODY_ELSE, &longest] {
        assert_eq!(sid(good).as_str(), good);
    }
    let too_long = format!("{longest}3");
    for bad in [
        "",
        "S-1-",
        "S-1-5-",
        "S-1--5",
        "S-1-5--18",
        "s-1-5-18",
        "S-2-5-18",
        "S-1-5-18 ",
        " S-1-5-18",
        "S-1-5-18\0",
        "S-1-5/18",
        "S-1-..",
        "S-1-5-18/../x",
        "S-1-5\\18",
        "S-1-5-1a",
        "S-1-5:18",
        "S-1-5-\u{0661}",
        &too_long,
    ] {
        assert!(Sid::parse(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn a_list_survives_a_restart() {
    let folder = Folder::new();
    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    let user = sid(SOMEBODY_ELSE);
    assert_eq!(store.skipped(&user), BTreeSet::new());
    // Whether anything changed is the answer.
    assert_eq!(store.skip(&user, 1002), Ok(true));
    assert_eq!(store.skip(&user, 1002), Ok(false));
    assert_eq!(store.skip(&user, 1001), Ok(true));
    assert_eq!(store.skip(&sid("S-1-5-18"), 7), Ok(true));
    assert_eq!(store.unskip(&user, 5), Ok(false));
    drop(store);

    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    assert_eq!(ids(&store, SOMEBODY_ELSE), [1001, 1002]);
    assert_eq!(ids(&store, "S-1-5-18"), [7]);
    assert_eq!(store.unskip(&user, 1001), Ok(true));
    assert_eq!(store.unskip(&user, 1002), Ok(true));
    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    assert_eq!(ids(&store, SOMEBODY_ELSE), [0; 0]);
    // The temporary files are gone.
    assert_eq!(
        folder.names(),
        ["skip-S-1-5-18.txt", "skip-S-1-5-21-1-2-3-1001.txt"]
    );
}

#[test]
fn a_broken_file_is_moved_aside() {
    let name = "skip-S-1-5-18.txt";
    let good = "ccomem skip 1\n1001\n1002\n";
    let many: String = (1..=MAX_SKIPPED + 1).map(|id| format!("{id}\n")).collect();
    let broken: Vec<Vec<u8>> = vec![
        b"".to_vec(),
        b"ccomem skip 1".to_vec(),
        b"ccomem skip 2\n1\n".to_vec(),
        good.as_bytes()[..good.len() - 1].to_vec(),
        b"ccomem skip 1\n\n".to_vec(),
        b"ccomem skip 1\n+1\n".to_vec(),
        b"ccomem skip 1\n-1\n".to_vec(),
        b"ccomem skip 1\nAlpha\n".to_vec(),
        b"ccomem skip 1\n99999999999999999999999\n".to_vec(),
        b"ccomem skip 1\n\xff\xfe\n".to_vec(),
        format!("ccomem skip 1\n{many}").into_bytes(),
        vec![b'1'; 1 << 20],
    ];
    for content in broken {
        let folder = Folder::new();
        fs::write(folder.0.join(name), &content).unwrap();
        let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
        let shown = String::from_utf8_lossy(&content[..content.len().min(40)]).into_owned();
        assert_eq!(ids(&store, "S-1-5-18"), [0; 0], "{shown:?}");
        assert_eq!(folder.names(), ["skip-S-1-5-18.txt.broken"], "{shown:?}");
        let kept = fs::read(folder.0.join("skip-S-1-5-18.txt.broken")).unwrap();
        assert_eq!(kept, content);
        // The list works again.
        assert_eq!(store.skip(&sid("S-1-5-18"), 3), Ok(true));
        let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
        assert_eq!(ids(&store, "S-1-5-18"), [3]);
    }
    let folder = Folder::new();
    fs::write(folder.0.join(name), good).unwrap();
    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    assert_eq!(ids(&store, "S-1-5-18"), [1001, 1002]);
}

#[test]
fn other_files_are_left_alone() {
    let folder = Folder::new();
    // The last of them is what a write that was cut off leaves behind.
    let names = ["notes.txt", "skip-S-1-.txt", "skip-S-1-5-18.new"];
    for name in names {
        fs::write(folder.0.join(name), "1").unwrap();
    }
    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    assert_eq!(folder.names(), names);
    assert_eq!(store.skip(&sid("S-1-5-18"), 3), Ok(true));
    assert_eq!(
        ids(
            &Store::open(&folder.0, Owner::ThisAccount).unwrap(),
            "S-1-5-18"
        ),
        [3]
    );
}

#[test]
fn a_list_has_an_end() {
    let folder = Folder::new();
    let mut text = "ccomem skip 1\n".to_string();
    (1..=MAX_SKIPPED).for_each(|id| text.push_str(&format!("{id}\n")));
    fs::write(folder.0.join("skip-S-1-5-18.txt"), text).unwrap();
    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    let user = sid("S-1-5-18");
    assert_eq!(store.skipped(&user).len(), MAX_SKIPPED);
    assert_eq!(store.skip(&user, 900_000), Err(StoreError::Full));
    // One that is in it already is no more.
    assert_eq!(store.skip(&user, 1), Ok(false));
    assert_eq!(store.unskip(&user, 1), Ok(true));
    assert_eq!(store.skip(&user, 900_000), Ok(true));
}

#[test]
fn a_failed_write_changes_nothing() {
    let folder = Folder::new();
    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    // A folder stands where the temporary file goes.
    fs::create_dir(folder.0.join("skip-S-1-5-18.new")).unwrap();
    let user = sid("S-1-5-18");
    assert!(matches!(store.skip(&user, 3), Err(StoreError::File(_))));
    assert_eq!(store.skipped(&user), BTreeSet::new());
}

/// Somebody put a file where a new list is written, and holds it open to read along.
#[test]
fn a_file_that_somebody_holds_open_gets_no_list() {
    let folder = Folder::new();
    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    let new = folder.0.join("skip-S-1-5-18.new");
    fs::write(&new, "planted").unwrap();
    let mut open = fs::OpenOptions::new();
    // Others may read it and write to it, but not remove it.
    let mut held = open.read(true).share_mode(3).open(&new).unwrap();
    let user = sid("S-1-5-18");

    assert!(matches!(store.skip(&user, 3), Err(StoreError::File(_))));

    let mut text = String::new();
    held.read_to_string(&mut text).unwrap();
    assert_eq!(text, "planted");
    drop(held);
    assert_eq!(store.skip(&user, 3), Ok(true));
    assert_eq!(folder.names(), ["skip-S-1-5-18.txt"]);
}

/// The real reader takes only files of administrators or the system for its own.
#[test]
fn a_planted_list_is_put_aside() {
    if is_elevated() != Ok(false) {
        println!("skipped: what this process makes belongs to administrators");
        return;
    }
    let folder = Folder::new();
    fs::write(folder.0.join("skip-S-1-5-18.txt"), "ccomem skip 1\n7\n").unwrap();

    let store = Store::open(&folder.0, Owner::Administrators).unwrap();

    assert_eq!(ids(&store, "S-1-5-18"), [0; 0]);
    assert_eq!(folder.names(), ["skip-S-1-5-18.txt.broken"]);
}

#[test]
fn a_folder_that_is_not_there_is_an_error() {
    let folder = Folder::new();
    assert!(Store::open(&folder.0.join("none"), Owner::ThisAccount).is_err());
    assert_eq!(folder.names(), [""; 0]);
}

/// One user who changes their list without a pause keeps the disk busy, but not the others.
#[test]
fn nobody_waits_for_the_disk_of_another() {
    let folder = Folder::new();
    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    let (user, other) = (sid(SOMEBODY_ELSE), sid("S-1-5-18"));
    assert_eq!(store.skip(&other, 7), Ok(true));
    let done = AtomicBool::new(false);
    let time = thread::scope(|scope| {
        for uid in 1..=16 {
            let (store, user, done) = (&store, &user, &done);
            scope.spawn(move || {
                let give_up = Instant::now() + Duration::from_secs(3);
                while !done.load(Ordering::SeqCst) && Instant::now() < give_up {
                    let _ = store.skip(user, uid);
                    let _ = store.unskip(user, uid);
                }
            });
        }
        thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        for _ in 0..200 {
            let _ = (store.skipped(&other), store.skipped(&user));
        }
        done.store(true, Ordering::SeqCst);
        started.elapsed()
    });
    assert!(time < Duration::from_millis(500), "{time:?}");
}
