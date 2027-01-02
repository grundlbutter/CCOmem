//! What the program keeps about sending: the last bodies it sent, so the
//! person can see what left the PC; what the door accepted, so only changes
//! are sent; and its log, which holds the program's own words and whole
//! numbers and never a text from outside.

use crate::home_assistant::Tried;
use crate::proto::{self, Standing};
use crate::state::{failed, gone, Home, Keys, StateError, Trouble, LAST, SENT};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;

/// How many of the bodies that were sent are kept.
const SENT_KEPT: usize = 10;

pub(crate) const LOG: &str = "app.log";

/// What came of the last message to Home Assistant.
pub(crate) const HA_LAST: &str = "ha-last.json";

/// The most bytes of the log. Past that the older half is dropped.
const LOG_MOST: u64 = 1024 * 1024;

/// For each character and section, the hash of the section's text.
pub type Hashes = BTreeMap<u64, BTreeMap<String, String>>;

/// For each character, a moment in Unix seconds.
pub type Times = BTreeMap<u64, u64>;

/// What is kept about the batches of one key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Last {
    pub key_id: String,
    /// When the last batch was tried, in Unix seconds, or 0 for never.
    pub time: u64,
    /// What came of it, as one of the program's own words.
    pub result: String,
    /// How many characters were in it.
    pub characters: u64,
    /// Whether the site was reached and no secure connection came about.
    pub not_secure: bool,
    /// When the door last took a batch, in Unix seconds, or 0 when nobody knows.
    /// This one and the two before it are only shown to the person.
    pub taken_at: u64,
    /// Seconds to wait after it before the next one.
    pub wait: u64,
    /// The sections that the door has.
    pub accepted: Hashes,
    /// The sections of batches that the door could not take. They are not
    /// sent again as they are.
    pub refused: Hashes,
    /// For each character, when it was last in a batch that the door took, in
    /// Unix seconds. It is only shown to the person.
    pub sent_at: Times,
    /// Characters that the door said to skip and that are not in `link.json`
    /// yet, because that file could not be written.
    pub skip: Vec<u64>,
    /// The standing instructions of the last good answer: seconds between
    /// batches, the oldest version that the door takes, the newest version
    /// there is, and the serial of the newest build data. 0 or empty when
    /// there was no answer yet.
    pub interval: u64,
    pub program_min: String,
    pub program_latest: String,
    pub builds_serial: u64,
}

impl Last {
    fn read(keys: &Keys) -> Option<Last> {
        let text = |key: &str| Some(keys.get(key)?.as_str()?.to_owned());
        let number = |key: &str| proto::whole(keys.get(key)?).ok();
        // A newer program may send what the door did not take from an older one.
        let refused = match text("program")? == crate::version() {
            true => hashes(keys.get("refused")?)?,
            false => Hashes::new(),
        };
        Some(Last {
            key_id: text("key_id")?,
            time: number("time")?,
            result: text("result")?,
            // Version 0.1 wrote none of these three.
            characters: number("characters").unwrap_or(0),
            not_secure: keys.get("not_secure") == Some(&json!(true)),
            taken_at: number("taken_at").unwrap_or(0),
            wait: number("wait")?,
            accepted: hashes(keys.get("accepted")?)?,
            refused,
            // Version 0.1 did not write them, and nothing is decided by them.
            sent_at: keys.get("sent_at").and_then(times).unwrap_or_default(),
            skip: keys.get("skip").map_or(Some(Vec::new()), |ids| {
                let ids = ids.as_array()?.iter();
                ids.map(|id| proto::whole(id).ok()).collect()
            })?,
            interval: number("interval").unwrap_or(0),
            program_min: text("program_min").unwrap_or_default(),
            program_latest: text("program_latest").unwrap_or_default(),
            builds_serial: number("builds_serial").unwrap_or(0),
        })
    }

    /// Keeps the standing instructions of a good answer that hold on.
    pub fn told(&mut self, standing: &Standing) {
        self.interval = standing.interval;
        self.program_min.clone_from(&standing.program_min);
        self.program_latest.clone_from(&standing.program_latest);
        self.builds_serial = standing.builds_serial;
    }

    fn write(&self) -> Keys {
        let hashes = |hashes: &Hashes| -> Value {
            let by_uid = hashes.iter().map(|(uid, of)| (uid.to_string(), json!(of)));
            Value::Object(by_uid.collect())
        };
        let mut keys = Keys::new();
        keys.insert(String::from("key_id"), json!(self.key_id));
        keys.insert(String::from("program"), json!(crate::version()));
        keys.insert(String::from("time"), json!(self.time));
        keys.insert(String::from("result"), json!(self.result));
        keys.insert(String::from("characters"), json!(self.characters));
        keys.insert(String::from("not_secure"), json!(self.not_secure));
        keys.insert(String::from("taken_at"), json!(self.taken_at));
        keys.insert(String::from("wait"), json!(self.wait));
        keys.insert(String::from("accepted"), hashes(&self.accepted));
        keys.insert(String::from("refused"), hashes(&self.refused));
        let times = self.sent_at.iter();
        let times = times.map(|(uid, time)| (uid.to_string(), json!(time)));
        keys.insert(String::from("sent_at"), Value::Object(times.collect()));
        keys.insert(String::from("skip"), json!(self.skip));
        keys.insert(String::from("interval"), json!(self.interval));
        keys.insert(String::from("program_min"), json!(self.program_min));
        keys.insert(String::from("program_latest"), json!(self.program_latest));
        keys.insert(String::from("builds_serial"), json!(self.builds_serial));
        keys
    }
}

fn hashes(value: &Value) -> Option<Hashes> {
    let of_one = |of: &Value| -> Option<BTreeMap<String, String>> {
        let pair = |(name, hash): (&String, &Value)| Some((name.clone(), hash.as_str()?.into()));
        of.as_object()?.iter().map(pair).collect()
    };
    let pair = |(uid, of): (&String, &Value)| Some((uid.parse().ok()?, of_one(of)?));
    value.as_object()?.iter().map(pair).collect()
}

fn times(value: &Value) -> Option<Times> {
    let pair = |(uid, time): (&String, &Value)| Some((uid.parse().ok()?, proto::whole(time).ok()?));
    value.as_object()?.iter().map(pair).collect()
}

impl Home {
    /// What is kept about the batches of this key. When there is no such file,
    /// or it is about another key, nothing was said to this key yet. One that
    /// a power cut broke says nothing either: everything is sent once more,
    /// and a site that has ended the link says so again. A file that cannot be
    /// read is an error, for it may be whole.
    pub fn last(&self, key_id: &str) -> Result<Last, StateError> {
        let last = match self.read(LAST) {
            Ok(keys) => keys.as_ref().and_then(Last::read),
            Err(error) if error.trouble == Trouble::Broken => None,
            Err(error) => return Err(error),
        };
        let same = last.filter(|last| last.key_id == key_id);
        Ok(same.unwrap_or_else(|| Last {
            key_id: key_id.to_owned(),
            ..Last::default()
        }))
    }

    /// Keeps it, as long as this PC is linked with this key.
    pub fn save_last(&self, last: &Last) -> Result<(), StateError> {
        self.write_last(&last.key_id, &last.write())
    }

    /// Keeps what came of a message to Home Assistant, for `ccomem status`.
    /// Nothing depends on it.
    pub(crate) fn keep_tried(&self, tried: Tried) {
        let mut keys = Keys::new();
        keys.insert(String::from("time"), json!(tried.time));
        keys.insert(String::from("result"), json!(tried.word));
        let _only_a_screen_shows_it = self.write(HA_LAST, &keys);
    }

    /// What came of the last message to Home Assistant, as far as it is known.
    pub fn tried(&self) -> Option<Tried> {
        let keys = self.read(HA_LAST).ok()??;
        let time = proto::whole(keys.get("time")?).ok()?;
        Tried::read(time, keys.get("result")?.as_str()?)
    }

    /// Forgets it.
    pub(crate) fn forget_tried(&self) {
        let _only_a_screen_shows_it = gone(fs::remove_file(self.place(HA_LAST)));
    }

    /// Keeps a body before it is sent, under the number of its request.
    pub fn keep_sent(&self, number: u64, body: &[u8]) -> Result<(), StateError> {
        let write = || {
            fs::create_dir_all(self.sent())?;
            fs::write(self.sent().join(format!("{number}.json")), body)
        };
        write().map_err(failed(SENT, Trouble::Write))
    }

    /// The numbers of the bodies that are kept, the newest first.
    pub fn sent_numbers(&self) -> Vec<u64> {
        let Ok(entries) = fs::read_dir(self.sent()) else {
            return Vec::new();
        };
        let number = |name: &str| name.strip_suffix(".json")?.parse().ok();
        let mut numbers: Vec<u64> = entries
            .filter_map(|entry| number(entry.ok()?.file_name().to_str()?))
            .collect();
        numbers.sort_unstable_by(|one, other| other.cmp(one));
        numbers
    }

    /// The body that was sent with this number.
    pub fn sent_body(&self, number: u64) -> Result<Vec<u8>, StateError> {
        fs::read(self.sent().join(format!("{number}.json"))).map_err(failed(SENT, Trouble::Read))
    }

    /// Forgets a body that never left this PC.
    pub fn forget_sent(&self, number: u64) {
        let _it_may_not_be_there = fs::remove_file(self.sent().join(format!("{number}.json")));
    }

    /// Removes all but the newest ten bodies.
    pub fn prune_sent(&self) {
        for number in self.sent_numbers().into_iter().skip(SENT_KEPT) {
            self.forget_sent(number);
        }
    }

    /// What the log holds, or nothing where it cannot be read.
    pub(crate) fn log(&self) -> String {
        let log = fs::read(self.place(LOG)).unwrap_or_default();
        String::from_utf8_lossy(&log).into_owned()
    }

    /// Writes one line into the log: the time, what happened, and a number.
    /// That both words are the program's own is held by their type. A log
    /// that cannot be written stops nothing.
    pub fn note(&self, time: u64, event: &'static str, detail: &'static str, number: u64) {
        let line = format!("{time} {event} {detail} {number}\n");
        let write = || {
            fs::create_dir_all(self.place(""))?;
            let place = self.place(LOG);
            let length = fs::metadata(&place).map_or(0, |log| log.len());
            if length + line.len() as u64 > LOG_MOST {
                let text = fs::read(&place)?;
                let half = text.split_at(text.len() / 2).1;
                // The first line of the half is most likely cut, so it goes too.
                let start = half.iter().position(|&byte| byte == b'\n');
                fs::write(&place, half.split_at(start.map_or(0, |at| at + 1)).1)?;
            }
            let mut log = File::options().append(true).create(true).open(&place)?;
            log.write_all(line.as_bytes())
        };
        let _nothing_depends_on_it: std::io::Result<()> = write();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> (Folder, Home) {
            let random = ccomem_win_user::random(8).unwrap();
            let name = format!("ccomem-test-{}", proto::b64u_encode(&random));
            let folder = std::env::temp_dir().join(name);
            (Folder(folder.clone()), Home::new(folder))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _may_not_be_there = fs::remove_dir_all(&self.0);
        }
    }

    fn some_hashes(uid: u64) -> Hashes {
        let of = [(String::from("bag"), String::from("h"))];
        Hashes::from([(uid, BTreeMap::from(of))])
    }

    #[test]
    fn what_the_door_has_is_kept_per_key() {
        let (folder, home) = Folder::new();
        let last = Last {
            key_id: String::from("one"),
            time: 5,
            result: String::from("accepted"),
            characters: 2,
            not_secure: true,
            taken_at: 4,
            wait: 60,
            accepted: some_hashes(1),
            refused: some_hashes(2),
            sent_at: Times::from([(1, 5)]),
            skip: vec![3],
            interval: 60,
            program_min: String::from("0.1"),
            program_latest: String::from("0.2"),
            builds_serial: 4,
        };
        // A PC without a link keeps nothing of the kind.
        home.save_last(&last).unwrap();
        assert!(!folder.0.join(LAST).exists());
        home.write(LAST, &last.write()).unwrap();
        assert_eq!(home.last("one"), Ok(last));
        let none = Last {
            key_id: String::from("two"),
            ..Last::default()
        };
        assert_eq!(home.last("two"), Ok(none.clone()));
        // What an older program was refused may be sent by this one.
        let file = folder.0.join(LAST);
        let text = fs::read_to_string(&file).unwrap();
        fs::write(&file, text.replace(crate::version(), "0.0.1")).unwrap();
        assert_eq!(home.last("one").unwrap().refused, Hashes::new());
        assert_eq!(home.last("one").unwrap().accepted, some_hashes(1));
        // What a power cut left of it says nothing. One that cannot be opened may be whole.
        for text in ["", "{", "{}", r#"{"key_id": "two"}"#, "\0\0\0"] {
            fs::write(&file, text).unwrap();
            assert_eq!(home.last("two"), Ok(none.clone()), "{text}");
        }
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert_eq!(home.last("two").unwrap_err().trouble, Trouble::Read);
        fs::remove_dir(&file).unwrap();
        assert_eq!(home.last("two"), Ok(none));
        fs::write(&file, "{").unwrap();
        home.remove_sent().unwrap();
        assert!(!file.exists());
    }

    /// The file of version 0.1 has no times, and one that cannot be read stops
    /// no sending.
    #[test]
    fn a_file_without_times_is_read() {
        let (_folder, home) = Folder::new();
        let last = Last {
            key_id: String::from("one"),
            accepted: some_hashes(1),
            sent_at: Times::from([(1, 5)]),
            ..Last::default()
        };
        let none = Last {
            sent_at: Times::new(),
            ..last.clone()
        };
        let mut keys = last.write();
        home.write(LAST, &keys).unwrap();
        assert_eq!(home.last("one"), Ok(last));
        for odd in [json!([1]), json!({"1": "x"}), json!({"x": 1}), json!(null)] {
            keys.insert(String::from("sent_at"), odd);
            home.write(LAST, &keys).unwrap();
            assert_eq!(home.last("one"), Ok(none.clone()));
        }
        keys.remove("sent_at").unwrap();
        home.write(LAST, &keys).unwrap();
        assert_eq!(home.last("one"), Ok(none));
    }

    #[test]
    fn the_newest_ten_bodies_are_kept() {
        let (folder, home) = Folder::new();
        assert!(home.sent_numbers().is_empty());
        for number in 5..17 {
            home.keep_sent(number, number.to_string().as_bytes())
                .unwrap();
        }
        fs::write(folder.0.join("sent").join("notes.txt"), "mine").unwrap();
        home.prune_sent();
        assert_eq!(home.sent_numbers(), (7..17).rev().collect::<Vec<u64>>());
        assert_eq!(home.sent_body(16), Ok(b"16".to_vec()));
        assert!(home.sent_body(5).is_err());
        home.forget_sent(16);
        assert_eq!(home.sent_numbers()[0], 15);
        assert!(folder.0.join("sent").join("notes.txt").exists());
    }

    #[test]
    fn the_log_drops_its_older_half() {
        let (folder, home) = Folder::new();
        home.note(7, "sent", "", 12);
        let log = folder.0.join(LOG);
        assert_eq!(fs::read_to_string(&log).unwrap(), "7 sent  12\n");
        let old = "1 old  0\n".repeat(LOG_MOST as usize / 9);
        fs::write(&log, old).unwrap();
        home.note(8, "bad-request", "bag", 0);
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.len() as u64 <= LOG_MOST / 2 + 100);
        assert!(text.starts_with("1 old  0\n"));
        assert!(text.ends_with("1 old  0\n8 bad-request bag 0\n"));
    }
}
