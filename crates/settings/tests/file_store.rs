//! The settings file as another crate uses it: through `FileStore` and the `Store` trait.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use ccomem_ports::{Store, StoreError};
use ccomem_settings::{FileStore, SettingsError, LARGEST_FILE};
use serde_json::{json, Map, Value};

/// A new folder under the system's temporary folder. It is removed with all that is in it
/// when the test ends, also when the test fails.
struct Folder {
    path: PathBuf,
}

impl Folder {
    fn new() -> Folder {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "ccomem-settings-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).expect("a new folder can be made");
        Folder { path }
    }

    /// Where the settings file of this folder is. Nothing is made here.
    fn file(&self) -> PathBuf {
        self.path.join("settings.json")
    }

    /// Where a write goes first, before it takes the place of the settings file.
    fn new_file(&self) -> PathBuf {
        self.path.join("settings.json.new")
    }

    /// The names of all that is in the folder, in order.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.path)
            .expect("the folder can be listed")
            .map(|entry| {
                let name = entry.expect("an entry can be read").file_name();
                name.to_string_lossy().into_owned()
            })
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn open(file: &Path) -> FileStore {
    FileStore::open(file).expect("the settings file opens")
}

/// The object that a file holds. The file must be UTF-8 and one JSON object.
fn object_in(file: &Path) -> Map<String, Value> {
    let bytes = fs::read(file).expect("the file can be read");
    let text = String::from_utf8(bytes).expect("the file is UTF-8");
    object(serde_json::from_str(&text).expect("the file is JSON"))
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        other => panic!("{other} is not an object"),
    }
}

#[test]
fn a_missing_file_is_an_empty_object() {
    let folder = Folder::new();

    let store = open(&folder.file());

    assert_eq!(store.get("start"), None);
    assert_eq!(store.get(""), None);
    // Looking makes nothing.
    assert_eq!(folder.names(), [""; 0]);
}

#[test]
fn a_missing_folder_is_an_empty_object() {
    let folder = Folder::new();
    let inside = folder.path.join("CCOmem");

    let store = open(&inside.join("settings.json"));

    assert_eq!(store.get("start"), None);
    assert!(!inside.exists());
}

#[test]
fn a_set_value_is_read_back() {
    let folder = Folder::new();
    let mut store = open(&folder.file());

    store
        .set("start", Some(json!("windows")))
        .expect("it is written");

    assert_eq!(store.get("start"), Some(json!("windows")));
    assert_eq!(store.get("Start"), None);
    assert_eq!(
        object_in(&folder.file()),
        object(json!({"start": "windows"}))
    );
    // Another program that opens the file reads the same.
    assert_eq!(open(&folder.file()).get("start"), Some(json!("windows")));
    assert_eq!(folder.names(), ["settings.json"]);
}

#[test]
fn a_set_value_takes_the_place_of_the_old() {
    let folder = Folder::new();
    let mut store = open(&folder.file());

    store
        .set("start", Some(json!("windows")))
        .expect("it is written");
    store
        .set("start", Some(json!("ask")))
        .expect("it is written");

    assert_eq!(store.get("start"), Some(json!("ask")));
    assert_eq!(object_in(&folder.file()), object(json!({"start": "ask"})));
}

/// The file is text that a person can read: one key on a line, and a line end at the end.
#[test]
fn the_file_is_written_as_plain_lines() {
    let folder = Folder::new();
    let mut store = open(&folder.file());

    store
        .set("start", Some(json!("ask")))
        .expect("it is written");
    store
        .set("consent", Some(json!({"agreed": true})))
        .expect("it is written");

    assert_eq!(
        fs::read_to_string(folder.file()).expect("the file can be read"),
        "{\n  \"consent\": {\n    \"agreed\": true\n  },\n  \"start\": \"ask\"\n}\n"
    );
}

#[test]
fn every_kind_of_value_is_kept() {
    let values = [
        Value::Null,
        json!(true),
        json!(false),
        json!(0),
        json!(u64::MAX),
        json!(i64::MIN),
        json!(0.5),
        json!(-1234.25),
        json!(""),
        json!("Alpha"),
        json!("a \"quoted\" word, a \\ and a line\nbreak"),
        json!("\u{0}\u{7}\u{1b}\u{7f}"),
        json!("\u{e9}\u{3042}\u{1f600}\u{feff}"),
        json!([]),
        json!({}),
        json!([1, "two", [3.5, null], {"four": 4}]),
        json!({"agreed": true, "share": false, "version": 1, "at": 1_767_225_600_u64}),
    ];
    let folder = Folder::new();
    let mut store = open(&folder.file());

    for (number, value) in values.iter().enumerate() {
        let key = format!("key {number}");
        store.set(&key, Some(value.clone())).expect("it is written");
        assert_eq!(store.get(&key).as_ref(), Some(value), "{value}");
    }

    let kept = object_in(&folder.file());
    assert_eq!(kept.len(), values.len());
    for (number, value) in values.iter().enumerate() {
        assert_eq!(kept.get(&format!("key {number}")), Some(value), "{value}");
    }
}

#[test]
fn every_kind_of_key_is_kept() {
    let long = "k".repeat(1_000);
    let keys = [
        "",
        " ",
        "a b",
        "\"",
        "\\",
        "a\nb",
        "\u{0}",
        "\u{e9}",
        "\u{1f600}",
        "{\"start\": 1}",
        long.as_str(),
    ];
    let folder = Folder::new();
    let mut store = open(&folder.file());

    for (number, key) in keys.iter().enumerate() {
        store.set(key, Some(json!(number))).expect("it is written");
    }

    for (number, key) in keys.iter().enumerate() {
        assert_eq!(store.get(key), Some(json!(number)), "{key:?}");
    }
    assert_eq!(object_in(&folder.file()).len(), keys.len());
}

/// The folder of the file is made at the first write, when only that one folder is missing.
#[test]
fn the_folder_is_made_at_the_first_write() {
    let folder = Folder::new();
    let inside = folder.path.join("CCOmem");
    let mut store = open(&inside.join("settings.json"));
    assert!(!inside.exists());

    store
        .set("start", Some(json!("ask")))
        .expect("it is written");

    assert_eq!(
        object_in(&inside.join("settings.json")),
        object(json!({"start": "ask"}))
    );
}

/// Only one level of folder is made: more than that is not this file's to make.
#[test]
fn two_missing_folders_are_not_made() {
    let folder = Folder::new();
    let outer = folder.path.join("outer");
    let mut store = open(&outer.join("CCOmem").join("settings.json"));

    let written = store.set("start", Some(json!("ask")));

    assert_eq!(written, Err(StoreError::CouldNotWrite));
    assert!(!outer.exists());
    assert_eq!(store.get("start"), None);
}

/// What other programs, or later versions of this one, keep in the file stays as it is.
#[test]
fn keys_it_does_not_know_are_kept() {
    let before = r#"{
        "zeta": [1, 2.5, "three", null, {"deep": {"deeper": [true, false]}}],
        "consent": {"agreed": true, "share": false, "version": 1, "at": 1767225600,
                    "site": "example.com"},
        "Alpha": "\u00e9\ud83d\ude00 \" \\ \n",
        "largest": 18446744073709551615,
        "smallest": -9223372036854775808,
        "half": 0.5,
        "nothing": null,
        "": "an empty key",
        "Start": "another key than start"
    }"#;
    let folder = Folder::new();
    fs::write(folder.file(), before).expect("the file can be written");
    let held_before = object(serde_json::from_str(before).expect("it is JSON"));
    let mut store = open(&folder.file());

    store
        .set("start", Some(json!("windows")))
        .expect("it is written");

    let mut expected = held_before.clone();
    expected.insert("start".to_string(), json!("windows"));
    assert_eq!(object_in(&folder.file()), expected);

    // Changing the key, and removing it, leaves the others alone as well.
    store
        .set("start", Some(json!("ask")))
        .expect("it is written");
    expected.insert("start".to_string(), json!("ask"));
    assert_eq!(object_in(&folder.file()), expected);
    store.set("start", None).expect("it is written");
    assert_eq!(object_in(&folder.file()), held_before);
}

#[test]
fn none_removes_a_key() {
    let folder = Folder::new();
    let mut store = open(&folder.file());
    store
        .set("start", Some(json!("ask")))
        .expect("it is written");
    store.set("other", Some(json!(1))).expect("it is written");

    store.set("start", None).expect("it is removed");

    assert_eq!(store.get("start"), None);
    assert_eq!(store.get("other"), Some(json!(1)));
    assert_eq!(object_in(&folder.file()), object(json!({"other": 1})));

    // Removing a key that is not there is not an error, and it changes nothing.
    store
        .set("start", None)
        .expect("there is nothing to remove");
    store
        .set("never set", None)
        .expect("there is nothing to remove");
    assert_eq!(object_in(&folder.file()), object(json!({"other": 1})));
}

/// A null is a value like any other. It is not the same as no value.
#[test]
fn a_null_is_kept_and_is_not_a_removal() {
    let folder = Folder::new();
    let mut store = open(&folder.file());

    store
        .set("start", Some(Value::Null))
        .expect("it is written");

    assert_eq!(store.get("start"), Some(Value::Null));
    assert_eq!(object_in(&folder.file()), object(json!({"start": null})));
}

/// Files that are not a settings file, each with a word for its kind.
fn damaged_files() -> Vec<(&'static str, Vec<u8>)> {
    // One JSON object that is one byte longer than the largest file that is read.
    let mut too_large = b"{\"start\": \"windows\"".to_vec();
    too_large.resize(LARGEST_FILE as usize, b' ');
    too_large.push(b'}');
    let too_deep = format!("{{\"a\": {}{}}}", "[".repeat(1_000), "]".repeat(1_000));

    vec![
        ("not UTF-8 at the start", vec![0xff, 0xfe, b'{', b'}']),
        ("not UTF-8 in a text", b"{\"start\": \"\xc3\x28\"}".to_vec()),
        ("half a character", b"{\"start\": \"\xe3\x81\"}".to_vec()),
        ("two bytes for each letter", vec![b'{', 0, b'}', 0]),
        ("empty", Vec::new()),
        ("only blanks", b"  \r\n".to_vec()),
        ("cut off", b"{\"start\": \"win".to_vec()),
        ("no value", b"{\"start\": }".to_vec()),
        ("more after the end", b"{\"start\": \"ask\"} {}".to_vec()),
        ("a comment", b"// settings\n{}".to_vec()),
        ("single quotes", b"{'start': 'ask'}".to_vec()),
        ("a list", b"[]".to_vec()),
        ("a list of objects", b"[{\"start\": \"ask\"}]".to_vec()),
        ("a text", b"\"start\"".to_vec()),
        ("a number", b"1".to_vec()),
        ("null", b"null".to_vec()),
        ("true", b"true".to_vec()),
        ("only a mark", b"\xef\xbb\xbf".to_vec()),
        ("two marks", b"\xef\xbb\xbf\xef\xbb\xbf{}".to_vec()),
        ("a zero byte", b"{}\0".to_vec()),
        ("nested too deep", too_deep.into_bytes()),
        ("one byte too large", too_large),
    ]
}

/// Some editors put a mark at the start of what they save.
#[test]
fn editors_mark_is_read_and_not_written() {
    let folder = Folder::new();
    fs::write(folder.file(), b"\xef\xbb\xbf{\"start\": \"windows\"}")
        .expect("the file can be written");

    let mut store = FileStore::open(&folder.file()).expect("the mark is read past");
    assert_eq!(store.get("start"), Some(json!("windows")));

    store
        .set("label", Some(json!("Desk")))
        .expect("the change is kept");
    let bytes = fs::read(folder.file()).expect("the file is there");
    assert_eq!(bytes.first(), Some(&b'{'));
    let again = FileStore::open(&folder.file()).expect("the file is whole");
    assert_eq!(again.get("start"), Some(json!("windows")));
    assert_eq!(again.get("label"), Some(json!("Desk")));
}

#[test]
fn a_damaged_file_is_left_untouched() {
    for (kind, bytes) in damaged_files() {
        let folder = Folder::new();
        fs::write(folder.file(), &bytes).expect("the file can be written");

        let opened = FileStore::open(&folder.file());

        assert_eq!(opened.err(), Some(SettingsError::Damaged), "{kind}");
        assert!(
            fs::read(folder.file()).expect("the file is still there") == bytes,
            "{kind}: the file was changed"
        );
        assert_eq!(folder.names(), ["settings.json"], "{kind}");
    }
}

/// A file that was good when it was opened, and is damaged by the time of a write, is not
/// written over either: nothing is repaired without a person knowing.
#[test]
fn a_file_damaged_later_is_never_replaced() {
    for (kind, bytes) in damaged_files() {
        let folder = Folder::new();
        let mut store = open(&folder.file());
        store
            .set("start", Some(json!("ask")))
            .expect("it is written");
        fs::write(folder.file(), &bytes).expect("the file can be written");

        assert_eq!(store.get("start"), None, "{kind}");
        for (key, value) in [
            ("start", Some(json!("windows"))),
            ("start", None),
            ("other", Some(json!(1))),
        ] {
            assert_eq!(
                store.set(key, value),
                Err(StoreError::CouldNotRead),
                "{kind}"
            );
        }
        assert!(
            fs::read(folder.file()).expect("the file is still there") == bytes,
            "{kind}: the file was changed"
        );
        assert_eq!(folder.names(), ["settings.json"], "{kind}");
    }
}

/// The largest file that is read is 1 MiB, to the byte.
#[test]
fn a_file_of_the_largest_size_is_read() {
    let mut bytes = b"{\"start\": \"windows\"".to_vec();
    bytes.resize(LARGEST_FILE as usize - 1, b' ');
    bytes.push(b'}');
    assert_eq!(bytes.len(), 1024 * 1024);
    let folder = Folder::new();
    fs::write(folder.file(), &bytes).expect("the file can be written");

    let store = open(&folder.file());

    assert_eq!(store.get("start"), Some(json!("windows")));
}

/// A write that would make a file too large to be read again is refused.
#[test]
fn a_value_too_large_is_not_written() {
    let folder = Folder::new();
    let mut store = open(&folder.file());
    store
        .set("start", Some(json!("ask")))
        .expect("it is written");
    let before = fs::read(folder.file()).expect("the file can be read");

    let written = store.set("large", Some(json!("a".repeat(LARGEST_FILE as usize))));

    assert_eq!(written, Err(StoreError::CouldNotWrite));
    assert!(fs::read(folder.file()).expect("the file is still there") == before);
    assert_eq!(folder.names(), ["settings.json"]);
    assert_eq!(store.get("start"), Some(json!("ask")));
    store.set("small", Some(json!(1))).expect("it is written");
}

/// The file that a write goes to first cannot be made, because a folder has its name.
#[test]
fn a_failed_write_leaves_the_file_whole() {
    let folder = Folder::new();
    let mut store = open(&folder.file());
    store
        .set("start", Some(json!("ask")))
        .expect("it is written");
    let before = fs::read(folder.file()).expect("the file can be read");
    fs::create_dir(folder.new_file()).expect("a folder can be made");

    assert_eq!(
        store.set("start", Some(json!("windows"))),
        Err(StoreError::CouldNotWrite)
    );
    assert_eq!(store.set("start", None), Err(StoreError::CouldNotWrite));
    assert_eq!(
        store.set("other", Some(json!(1))),
        Err(StoreError::CouldNotWrite)
    );

    assert_eq!(
        fs::read(folder.file()).expect("the file is still there"),
        before
    );
    assert_eq!(store.get("start"), Some(json!("ask")));
    // What stood in the way is not this file's to remove.
    assert!(folder.new_file().is_dir());

    fs::remove_dir(folder.new_file()).expect("the folder can be removed");
    store
        .set("start", Some(json!("windows")))
        .expect("it is written");
    assert_eq!(store.get("start"), Some(json!("windows")));
}

/// Another program holds the file that a write goes to first, and does not let go.
#[cfg(windows)]
#[test]
fn a_held_new_file_fails_the_write() {
    use std::os::windows::fs::OpenOptionsExt;

    let folder = Folder::new();
    let mut store = open(&folder.file());
    store
        .set("start", Some(json!("ask")))
        .expect("it is written");
    let before = fs::read(folder.file()).expect("the file can be read");
    let held = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(folder.new_file())
        .expect("the file can be made");

    assert_eq!(
        store.set("start", Some(json!("windows"))),
        Err(StoreError::CouldNotWrite)
    );

    assert_eq!(
        fs::read(folder.file()).expect("the file is still there"),
        before
    );
    assert_eq!(store.get("start"), Some(json!("ask")));
    drop(held);
    store
        .set("start", Some(json!("windows")))
        .expect("it is written");
    assert_eq!(store.get("start"), Some(json!("windows")));
    assert_eq!(folder.names(), ["settings.json"]);
}

/// Another program holds the file that a write goes to first, as it does while it writes a
/// setting of its own. On a busy disk that takes more than a moment. The write waits for it.
#[cfg(windows)]
#[test]
fn a_write_waits_for_another_writer() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Duration;

    let folder = Folder::new();
    let mut store = open(&folder.file());
    let held = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(folder.new_file())
        .expect("the file can be made");

    // The other writer has let go by the time this ends, also when the write fails: only then
    // can the folder be removed.
    thread::scope(|scope| {
        scope.spawn(move || {
            thread::sleep(Duration::from_millis(1500));
            drop(held);
        });
        store
            .set("start", Some(json!("ask")))
            .expect("it is written");
    });

    assert_eq!(store.get("start"), Some(json!("ask")));
    assert_eq!(folder.names(), ["settings.json"]);
}

/// Another program holds the settings file open in a way that does not let it be replaced.
#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_replaced_stays() {
    use std::os::windows::fs::OpenOptionsExt;

    /// Others may read the file while it is open, and nothing else.
    const SHARE_READ: u32 = 1;

    let folder = Folder::new();
    let mut store = open(&folder.file());
    store
        .set("start", Some(json!("ask")))
        .expect("it is written");
    let before = fs::read(folder.file()).expect("the file can be read");
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(folder.file())
        .expect("the file can be opened");

    assert_eq!(
        store.set("start", Some(json!("windows"))),
        Err(StoreError::CouldNotWrite)
    );

    assert_eq!(
        fs::read(folder.file()).expect("the file is still there"),
        before
    );
    assert_eq!(store.get("start"), Some(json!("ask")));
    // The half-done write is gone again.
    assert_eq!(folder.names(), ["settings.json"]);
    drop(held);
    store
        .set("start", Some(json!("windows")))
        .expect("it is written");
    assert_eq!(store.get("start"), Some(json!("windows")));
}

/// A program that ended in the middle of a write can leave its half-written file behind. The
/// next write is not stopped by it, and nothing of it gets into the settings.
#[test]
fn a_left_over_new_file_is_no_hindrance() {
    let folder = Folder::new();
    let mut store = open(&folder.file());
    store
        .set("start", Some(json!("ask")))
        .expect("it is written");
    fs::write(folder.new_file(), b"{\"start\": \"windows\", \"half\": tr")
        .expect("the file can be written");

    assert_eq!(store.get("start"), Some(json!("ask")));
    store.set("other", Some(json!(1))).expect("it is written");

    assert_eq!(
        object_in(&folder.file()),
        object(json!({"start": "ask", "other": 1}))
    );
    assert_eq!(folder.names(), ["settings.json"]);
}

/// Two programs have the file open. Each changes keys of its own, and each sees the other's.
#[test]
fn two_stores_keep_each_others_keys() {
    let folder = Folder::new();
    let mut first = open(&folder.file());
    let mut second = open(&folder.file());

    first
        .set("start", Some(json!("windows")))
        .expect("it is written");
    second
        .set("consent", Some(json!({"agreed": true})))
        .expect("it is written");
    first.set("first", Some(json!(1))).expect("it is written");
    second.set("second", Some(json!(2))).expect("it is written");
    second
        .set("start", Some(json!("ask")))
        .expect("it is written");
    first.set("first", None).expect("it is removed");

    let expected = object(json!({"start": "ask", "consent": {"agreed": true}, "second": 2}));
    assert_eq!(object_in(&folder.file()), expected);
    for key in ["start", "consent", "first", "second"] {
        assert_eq!(first.get(key), expected.get(key).cloned(), "{key}");
        assert_eq!(second.get(key), expected.get(key).cloned(), "{key}");
    }
}

/// Four writers at the same moment, each with a store of its own: no key of any is lost. One of
/// them can have to wait for all that the others write, so that is not much.
#[test]
fn stores_writing_at_once_lose_nothing() {
    const WRITERS: usize = 4;
    const STEPS: usize = 10;

    let folder = Folder::new();
    // Every writer has ended by the time this ends, also when one of them fails.
    thread::scope(|scope| {
        for writer in 0..WRITERS {
            let file = folder.file();
            scope.spawn(move || {
                let mut store = open(&file);
                for step in 0..STEPS {
                    let key = format!("writer {writer} step {step}");
                    store.set(&key, Some(json!(step))).expect("it is written");
                }
            });
        }
    });

    let kept = object_in(&folder.file());
    assert_eq!(kept.len(), WRITERS * STEPS);
    for writer in 0..WRITERS {
        for step in 0..STEPS {
            let key = format!("writer {writer} step {step}");
            assert_eq!(kept.get(&key), Some(&json!(step)), "{key}");
        }
    }
    assert_eq!(folder.names(), ["settings.json"]);
}

/// A source of made-up keys and values. It gives the same ones on every run, so a test that
/// fails once fails the same way the next time.
struct Made {
    state: u64,
}

impl Made {
    /// A few keys, so that a key is often set again and often removed.
    const KEYS: [&'static str; 6] = ["start", "consent", "site", "", "a b", "\u{e9}\"\\"];

    /// Characters for texts: plain ones, and ones that JSON has to write in another way.
    const CHARACTERS: [char; 12] = [
        'a',
        'B',
        '7',
        ' ',
        '"',
        '\\',
        '\n',
        '\u{0}',
        '\u{7f}',
        '\u{e9}',
        '\u{3042}',
        '\u{1f600}',
    ];

    fn new(seed: u64) -> Made {
        // The steps below never leave zero, so the start must not be zero.
        Made { state: seed | 1 }
    }

    /// The next number (xorshift, 64 bits).
    fn number(&mut self) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state
    }

    /// A number from 0 up to, and not including, `limit`.
    fn below(&mut self, limit: usize) -> usize {
        (self.number() % limit as u64) as usize
    }

    fn key(&mut self) -> &'static str {
        Self::KEYS[self.below(Self::KEYS.len())]
    }

    fn text(&mut self) -> String {
        (0..self.below(12))
            .map(|_| Self::CHARACTERS[self.below(Self::CHARACTERS.len())])
            .collect()
    }

    /// A value of any kind. `depth` is how many more levels of lists and objects it may have.
    fn value(&mut self, depth: u32) -> Value {
        match self.below(if depth == 0 { 6 } else { 8 }) {
            0 => Value::Null,
            1 => json!(self.below(2) == 0),
            2 => json!(self.number()),
            3 => json!(self.number() as i64),
            // Eighths: numbers with a fraction that are the same as text and read back.
            4 => json!(self.below(2_001) as f64 / 8.0 - 125.0),
            5 => json!(self.text()),
            6 => (0..self.below(4))
                .map(|_| self.value(depth - 1))
                .collect::<Vec<Value>>()
                .into(),
            _ => (0..self.below(4))
                .map(|_| (self.key().to_string(), self.value(depth - 1)))
                .collect::<Map<String, Value>>()
                .into(),
        }
    }
}

/// 200 made-up sets and removes. After every one of them the file on disk is one JSON object,
/// and it holds exactly what was set and not removed.
#[test]
fn the_file_is_valid_json_after_every_step() {
    let folder = Folder::new();
    let mut store = open(&folder.file());
    let mut made = Made::new(1);
    let mut expected = Map::new();
    let (mut sets, mut removes) = (0, 0);

    for step in 0..200 {
        let key = made.key();
        if made.below(4) == 0 {
            store.set(key, None).expect("it is removed");
            expected.remove(key);
            removes += 1;
        } else {
            let value = made.value(3);
            store.set(key, Some(value.clone())).expect("it is written");
            expected.insert(key.to_string(), value);
            sets += 1;
        }

        assert_eq!(object_in(&folder.file()), expected, "after step {step}");
        for key in Made::KEYS {
            assert_eq!(store.get(key), expected.get(key).cloned(), "step {step}");
        }
        assert_eq!(folder.names(), ["settings.json"], "after step {step}");
    }

    // The steps were of both kinds, and the file was not empty all the time.
    assert!(sets > 100 && removes > 20, "{sets} sets, {removes} removes");
    assert!(!expected.is_empty());
}

/// A folder where the file should be is not a missing file.
#[test]
fn a_folder_in_its_place_cannot_be_read() {
    let folder = Folder::new();
    fs::create_dir(folder.file()).expect("a folder can be made");

    let opened = FileStore::open(&folder.file());

    assert_eq!(opened.err(), Some(SettingsError::CouldNotRead));
    assert!(folder.file().is_dir());
}

#[test]
fn each_error_says_what_is_wrong() {
    assert_eq!(
        SettingsError::Damaged.to_string(),
        "the settings file is damaged"
    );
    assert_eq!(
        SettingsError::CouldNotRead.to_string(),
        "the settings file could not be read"
    );
}
