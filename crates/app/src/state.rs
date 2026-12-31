//! The app's two files in the person's own folder: `settings.json`, what the
//! person chose, and `link.json`, what the program keeps about its link
//! (PROTOCOL 9). There is no secret in either.
//!
//! A file is written beside its old self and then put in its place, so it is
//! never half written. A file that cannot be understood is an error that
//! names it, and is left as it is. Keys that this version does not know stay
//! in the file when it is written again.

use crate::address::{site_address, upload_address, Door, Site};
use crate::proto::{self, MAX_WHOLE};
use serde_json::{json, Map, Value};
use std::fmt;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::Duration;

const SETTINGS: &str = "settings.json";
const LINK: &str = "link.json";

/// The folder of the bodies that were sent.
pub(crate) const SENT: &str = "sent";

/// What the program keeps about the last batch.
pub(crate) const LAST: &str = "last.json";

/// The file that is open while a program changes `link.json`.
const LOCK: &str = "link.lock";

/// The file that is open while an app of this Windows account runs.
const APP: &str = "run.lock";

/// The file that is there while a command wants the running app to end.
const APP_END: &str = "run.stop";

/// How many times [`APP`] is tried. Windows takes a moment to remove it.
const APP_TRIES: u32 = 10;

/// Windows' error number for a file that somebody else holds.
const HELD: i32 = 32;

/// How many times the lock is tried, and the pause between two tries.
const LOCK_TRIES: u32 = 200;
const LOCK_PAUSE: Duration = Duration::from_millis(10);

/// The site that the program is built with.
pub const USUAL_SITE: &str = "https://cco.ccoverwatch.com";

/// How the name of every key begins that the program makes.
pub const KEY_NAME_START: &str = "ccomem-device-";

/// The most ids of skipped characters that are kept.
const SKIP_KEPT: usize = 1000;

/// The most bytes that one of the two files may have.
const FILE_MOST: u64 = 1024 * 1024;

/// What went wrong with a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// It is there and could not be read.
    Read,
    /// It was read, and does not hold what it should.
    Broken,
    /// It could not be written.
    Write,
    /// It could not be removed.
    Remove,
}

/// Something of the program's own folder that could not be used. `code` is
/// the error number Windows gave, or 0 where it gave none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateError {
    /// The name of the file or folder, without the path to it.
    pub name: &'static str,
    pub trouble: Trouble,
    pub code: i32,
}

impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let StateError { name, code, .. } = self;
        match self.trouble {
            Trouble::Read => write!(f, "{name} could not be read (Windows error {code})"),
            Trouble::Broken => write!(
                f,
                "{name} is broken: it does not hold what it should. It was left as it is"
            ),
            Trouble::Write => write!(f, "{name} could not be written (Windows error {code})"),
            Trouble::Remove => write!(f, "{name} could not be removed (Windows error {code})"),
        }
    }
}

impl std::error::Error for StateError {}

/// The error for a file that Windows did not let the program use.
pub(crate) fn failed(
    name: &'static str,
    trouble: Trouble,
) -> impl Fn(std::io::Error) -> StateError {
    move |error| StateError {
        name,
        trouble,
        code: error.raw_os_error().unwrap_or(0),
    }
}

/// The error for a file that does not hold what it should.
fn broken(name: &'static str) -> StateError {
    StateError {
        name,
        trouble: Trouble::Broken,
        code: 0,
    }
}

pub(crate) type Keys = Map<String, Value>;

/// What the person chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    site: Site,
    label: String,
    keys: Keys,
}

impl Settings {
    fn read(keys: Keys) -> Option<Settings> {
        let text = |key: &str, usual: &'static str| match keys.get(key) {
            None => Some(usual),
            Some(value) => value.as_str(),
        };
        let site = site_address(text("site", USUAL_SITE)?).ok()?;
        let label = proto::label_clean(text("label", proto::USUAL_LABEL)?);
        Some(Settings { site, label, keys })
    }

    /// The site that this PC links to.
    pub fn site(&self) -> &Site {
        &self.site
    }

    pub fn set_site(&mut self, site: &Site) {
        self.site = site.clone();
        self.set("site", json!(site.to_string()));
    }

    /// What the site calls this PC: 1 to 32 characters, none of them a
    /// control character.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// A choice that another part of the program keeps here.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.keys.get(key)
    }

    /// Keeps a choice of another part of the program.
    pub fn set(&mut self, key: &str, value: Value) {
        self.keys.insert(key.to_owned(), value);
    }
}

/// What the program keeps about its link (PROTOCOL 9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub site: Site,
    /// What the site calls itself, fit to be shown.
    pub site_name: String,
    pub upload: Door,
    /// The key's name in Windows' key store.
    pub key_name: String,
    pub key_id: String,
    /// The account's name as the site answered it, fit to be shown.
    pub account: String,
    /// The number of the last request.
    pub number: u64,
    /// The last `resend` token.
    pub resend: String,
    /// Characters that the service said to skip, the newest last.
    pub skip: Vec<u64>,
    /// Characters that the person allowed to be sent.
    pub allowed: Vec<u64>,
    /// Characters that the person said never to send.
    pub refused: Vec<u64>,
    /// The person's yes or no to sightings of other players. It is kept here
    /// only to be seen: the choice itself is in `settings.json`.
    pub sightings: bool,
    /// Keys of the file that this version does not know.
    pub other: Keys,
}

/// What becomes of one character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// The person allowed it to be sent.
    Send,
    /// The person said never to send it.
    Never,
    /// The person was not asked yet. It is not sent.
    NotAsked,
    /// The service said to skip it. It is not sent, whatever the person
    /// allowed before.
    Skipped,
}

/// Whether a text is the name of a key that this program made. The name is
/// used to delete a key, so nothing else will do.
fn is_key_name(name: &str) -> bool {
    let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    name.strip_prefix(KEY_NAME_START)
        .is_some_and(|rest| rest.len() == 8 && rest.bytes().all(hex))
}

impl Link {
    fn read(mut keys: Keys) -> Option<Link> {
        let mut take = |key: &str| keys.remove(key);
        let text = |value: Option<Value>| match value {
            Some(Value::String(text)) => Some(text),
            _ => None,
        };
        let whole = |value: &Value| value.as_u64().filter(|&number| number <= MAX_WHOLE);
        let ids = |value: Option<Value>| -> Option<Vec<u64>> {
            value?.as_array()?.iter().map(whole).collect()
        };
        if take("format")? != json!(1) {
            return None;
        }
        let site = site_address(&text(take("site"))?).ok()?;
        let upload = upload_address(&text(take("upload"))?, &site).ok()?;
        let key_name = text(take("key_name")).filter(|name| is_key_name(name))?;
        let hash = |id: &String| proto::b64u_decode(id).is_some_and(|hash| hash.len() == 32);
        Some(Link {
            upload,
            site,
            site_name: proto::shown(&text(take("site_name"))?),
            key_name,
            key_id: text(take("key_id")).filter(hash)?,
            account: proto::shown(&text(take("account"))?),
            number: whole(&take("number")?)?,
            resend: text(take("resend")).filter(|token| proto::token_fits(token))?,
            skip: ids(take("skip"))?,
            allowed: ids(take("allowed"))?,
            refused: ids(take("refused"))?,
            sightings: take("sightings")?.as_bool()?,
            other: keys,
        })
    }

    fn write(&self) -> Keys {
        let own = json!({
            "format": 1,
            "site": self.site.to_string(),
            "site_name": self.site_name,
            "upload": self.upload.to_string(),
            "key_name": self.key_name,
            "key_id": self.key_id,
            "account": self.account,
            "number": self.number,
            "resend": self.resend,
            "skip": self.skip,
            "allowed": self.allowed,
            "refused": self.refused,
            "sightings": self.sightings,
        });
        let mut keys = self.other.clone();
        if let Value::Object(own) = own {
            keys.extend(own);
        }
        keys
    }

    /// What becomes of the character with this id.
    pub fn choice(&self, uid: u64) -> Choice {
        if self.skip.contains(&uid) {
            Choice::Skipped
        } else if self.refused.contains(&uid) {
            Choice::Never
        } else if self.allowed.contains(&uid) {
            Choice::Send
        } else {
            Choice::NotAsked
        }
    }

    /// Keeps the person's yes or never for a character. Only a yes that is
    /// given here takes it off the list of the skipped ones.
    pub fn choose(&mut self, uid: u64, send: bool) {
        self.allowed.retain(|&kept| kept != uid);
        self.refused.retain(|&kept| kept != uid);
        if send {
            self.skip.retain(|&kept| kept != uid);
            self.allowed.push(uid);
        } else {
            self.refused.push(uid);
        }
    }

    /// Remembers ids that the service said to skip. The newest 1,000 are
    /// kept, and one that is named again counts as new. The person's earlier
    /// yes to such a character ends here, so one that drops off this list is
    /// not sent either before the person is asked again.
    pub fn remember_skip(&mut self, ids: &[u64]) {
        for &id in ids {
            self.allowed.retain(|&kept| kept != id);
            self.skip.retain(|&kept| kept != id);
            self.skip.push(id);
        }
        let over = self.skip.len().saturating_sub(SKIP_KEPT);
        self.skip.drain(..over);
    }
}

/// The program's own folder.
pub struct Home {
    folder: PathBuf,
}

impl Home {
    /// The folder need not be there yet: the first file that is written
    /// makes it.
    pub fn new(folder: PathBuf) -> Home {
        Home { folder }
    }

    /// The person's settings. A PC that has none yet has the usual ones.
    pub fn settings(&self) -> Result<Settings, StateError> {
        let keys = self.read(SETTINGS)?.unwrap_or_default();
        Settings::read(keys).ok_or(broken(SETTINGS))
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<(), StateError> {
        self.write(SETTINGS, &settings.keys)
    }

    /// What is kept about the link. `None` when this PC is not linked.
    pub fn link(&self) -> Result<Option<Link>, StateError> {
        let Some(keys) = self.read(LINK)? else {
            return Ok(None);
        };
        Link::read(keys).map(Some).ok_or(broken(LINK))
    }

    pub fn save_link(&self, link: &Link) -> Result<(), StateError> {
        let _held = self.lock()?;
        self.write(LINK, &link.write())
    }

    /// Changes what is kept about the link of this key, and gives back what
    /// `change` gave. The file is read again first, for another command may
    /// have changed it since. `None`, and nothing is written, when this PC
    /// has no link any more or one with another key.
    pub fn change_link<T>(
        &self,
        key_id: &str,
        change: impl FnOnce(&mut Link) -> T,
    ) -> Result<Option<T>, StateError> {
        let same = |link: &Link| link.key_id == key_id;
        if self.link()?.filter(same).is_none() {
            return Ok(None);
        }
        let _held = self.lock()?;
        let Some(mut link) = self.link()?.filter(same) else {
            return Ok(None);
        };
        let given = change(&mut link);
        self.write(LINK, &link.write())?;
        Ok(Some(given))
    }

    /// Keeps other commands from changing `link.json` for as long as the
    /// file it gives back is open. Windows removes that file when it closes,
    /// also when the program ends in the middle.
    fn lock(&self) -> Result<File, StateError> {
        self.held(LOCK, LOCK_TRIES)
            .map_err(failed(LINK, Trouble::Write))
    }

    /// Makes this program the one running app of this Windows account, for
    /// as long as the file it gives back is open. `None` while there is
    /// another one.
    pub fn only_app(&self) -> Result<Option<File>, StateError> {
        match self.held(APP, APP_TRIES) {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.raw_os_error() == Some(HELD) => Ok(None),
            Err(error) => Err(failed(APP, Trouble::Write)(error)),
        }
    }

    /// Asks the running app to end, for as long as the file it gives back is
    /// open.
    pub fn ask_end(&self) -> Result<File, StateError> {
        self.held(APP_END, 1)
            .map_err(failed(APP_END, Trouble::Write))
    }

    /// Whether another command wants the running app to end.
    pub fn end_asked(&self) -> bool {
        self.place(APP_END).exists()
    }

    /// Opens a file that nobody else can open meanwhile, and that Windows
    /// removes when it closes.
    fn held(&self, name: &str, most: u32) -> std::io::Result<File> {
        const WRITE_AND_DELETE: u32 = 0x4000_0000 | 0x0001_0000;
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;
        fs::create_dir_all(&self.folder)?;
        let mut tries = 1;
        loop {
            let opened = File::options()
                .write(true)
                .create(true)
                .truncate(false)
                .access_mode(WRITE_AND_DELETE)
                .share_mode(0)
                .custom_flags(DELETE_ON_CLOSE)
                .open(self.folder.join(name));
            match opened {
                Ok(file) => return Ok(file),
                Err(_) if tries < most => {
                    tries += 1;
                    std::thread::sleep(LOCK_PAUSE);
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Writes what is kept about the last batch of this key. When this PC is
    /// not linked with that key any more, nothing is written: unlinking
    /// removed the file for good.
    pub(crate) fn write_last(&self, key_id: &str, keys: &Keys) -> Result<(), StateError> {
        // Without the lock it is still better to write than to forget.
        let _held = self.lock();
        match self.link() {
            Ok(link) if link.as_ref().is_none_or(|link| link.key_id != key_id) => Ok(()),
            _ => self.write(LAST, keys),
        }
    }

    /// Takes the number for the next request, and saves it before it gives
    /// it back (PROTOCOL 4).
    pub fn next_number(&self, link: &mut Link, clock_ms: u64) -> Result<u64, StateError> {
        link.number = proto::next_number(link.number, clock_ms);
        self.save_link(link)?;
        Ok(link.number)
    }

    /// The folder that the bodies which were sent are kept in.
    pub fn sent(&self) -> PathBuf {
        self.folder.join(SENT)
    }

    /// Removes `link.json`. It is no error when there is none.
    pub fn remove_link(&self) -> Result<(), StateError> {
        let _held = match self.folder.is_dir() {
            true => Some(self.lock()?),
            false => None,
        };
        gone(fs::remove_file(self.folder.join(LINK))).map_err(failed(LINK, Trouble::Remove))
    }

    /// Where a file of this folder is.
    pub(crate) fn place(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// Removes the bodies that were sent with their folder, and what is kept
    /// about the last batch.
    pub fn remove_sent(&self) -> Result<(), StateError> {
        gone(fs::remove_file(self.place(LAST))).map_err(failed(LAST, Trouble::Remove))?;
        gone(fs::remove_dir_all(self.sent())).map_err(failed(SENT, Trouble::Remove))
    }

    /// Reads a file as one JSON object. `None` when there is no such file.
    pub(crate) fn read(&self, name: &'static str) -> Result<Option<Keys>, StateError> {
        let failed = failed(name, Trouble::Read);
        let file = match File::open(self.folder.join(name)) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failed(error)),
        };
        let mut bytes = Vec::new();
        file.take(FILE_MOST + 1)
            .read_to_end(&mut bytes)
            .map_err(failed)?;
        if bytes.len() as u64 > FILE_MOST {
            return Err(broken(name));
        }
        // Some editors put this mark at the start of a file.
        let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
        match serde_json::from_slice(text) {
            Ok(Value::Object(keys)) => Ok(Some(keys)),
            _ => Err(broken(name)),
        }
    }

    /// Writes a file beside its old self and then puts it in its place.
    pub(crate) fn write(&self, name: &'static str, keys: &Keys) -> Result<(), StateError> {
        let new = self.folder.join(format!("{name}.new"));
        let text = serde_json::to_vec_pretty(keys).map_err(|_| broken(name))?;
        let write = || {
            fs::create_dir_all(&self.folder)?;
            let mut file = File::create(&new)?;
            file.write_all(&text)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&new, self.folder.join(name))
        };
        write().map_err(|error| {
            let _first_error_is_reported = fs::remove_file(&new);
            failed(name, Trouble::Write)(error)
        })
    }
}

/// Counts "it was not there" as removed.
fn gone(removal: std::io::Result<()>) -> std::io::Result<()> {
    match removal {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of this test alone, removed when the test ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            let random = ccomem_win_user::random(8).unwrap();
            let name = format!("ccomem-test-{}", proto::b64u_encode(&random));
            Folder(std::env::temp_dir().join(name))
        }

        fn home(&self) -> Home {
            Home::new(self.0.clone())
        }

        fn put(&self, name: &str, text: &str) {
            fs::create_dir_all(&self.0).unwrap();
            fs::write(self.0.join(name), text).unwrap();
        }

        fn json(&self, name: &str) -> Value {
            serde_json::from_slice(&fs::read(self.0.join(name)).unwrap()).unwrap()
        }

        fn names(&self) -> Vec<String> {
            let entries = fs::read_dir(&self.0).unwrap();
            entries
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _may_not_be_there = fs::remove_dir_all(&self.0);
        }
    }

    fn a_link() -> Link {
        let site = site_address("https://example.com").unwrap();
        Link {
            upload: upload_address("https://up.example.com", &site).unwrap(),
            site,
            site_name: String::from("Example"),
            key_name: String::from("ccomem-device-0123abcd"),
            key_id: proto::b64u_encode(&[7; 32]),
            account: String::from("alpha"),
            number: 41,
            resend: String::from("r-1"),
            skip: vec![1, 2],
            allowed: vec![3],
            refused: vec![4],
            sightings: false,
            other: Map::new(),
        }
    }

    #[test]
    fn a_new_pc_has_the_usual_settings() {
        let folder = Folder::new();
        let settings = folder.home().settings().unwrap();
        assert_eq!(settings.site().to_string(), "https://cco.ccoverwatch.com");
        assert_eq!(settings.label(), "My PC");
        assert_eq!(folder.home().link(), Ok(None));
        // Reading makes no folder.
        assert!(!folder.0.exists());
    }

    #[test]
    fn settings_keep_keys_they_do_not_know() {
        let folder = Folder::new();
        let long = "x".repeat(40);
        let before =
            json!({"label": long, "new": {"deep": [1, null]}, "site": "https://example.com/"});
        folder.put(SETTINGS, &format!("\u{feff}{before}"));
        let home = folder.home();
        let mut settings = home.settings().unwrap();
        assert_eq!(settings.site().to_string(), "https://example.com");
        assert_eq!(settings.label(), &long[..32]);
        assert_eq!(settings.get("new"), Some(&json!({"deep": [1, null]})));
        settings.set("mine", json!(true));
        settings.set_site(&site_address("https://example.com/cco").unwrap());
        home.save_settings(&settings).unwrap();
        let mut expected = before;
        expected["mine"] = json!(true);
        expected["site"] = json!("https://example.com/cco");
        assert_eq!(folder.json(SETTINGS), expected);
        assert_eq!(home.settings(), Ok(settings));
        assert_eq!(folder.names(), [SETTINGS]);
    }

    #[test]
    fn a_link_is_kept_whole() {
        let folder = Folder::new();
        let home = folder.home();
        home.save_link(&a_link()).unwrap();
        assert_eq!(home.link(), Ok(Some(a_link())));
        // A later version of the program has put a key of its own in.
        let mut file = folder.json(LINK);
        file["new"] = json!([1, {"a": null}]);
        folder.put(LINK, &file.to_string());
        let mut link = home.link().unwrap().unwrap();
        assert_eq!(home.next_number(&mut link, 7), Ok(42));
        file["number"] = json!(42);
        assert_eq!(folder.json(LINK), file);
        assert_eq!(home.next_number(&mut link, 5000), Ok(5000));
        assert_eq!(folder.json(LINK)["number"], json!(5000));
        home.remove_link().unwrap();
        assert_eq!(home.link(), Ok(None));
        assert_eq!(home.remove_link(), Ok(()));
        assert_eq!(home.remove_sent(), Ok(()));
    }

    #[test]
    fn a_broken_file_is_named_and_left() {
        let folder = Folder::new();
        let home = folder.home();
        let settings = [
            "",
            "{",
            "[]",
            r#"{"site": 1}"#,
            r#"{"site": "http://example.com"}"#,
            r#"{"label": null}"#,
        ];
        for text in settings {
            folder.put(SETTINGS, text);
            assert_eq!(home.settings(), Err(broken(SETTINGS)), "{text}");
            assert_eq!(fs::read(folder.0.join(SETTINGS)).unwrap(), text.as_bytes());
        }
        let whole = Value::Object(a_link().write());
        let mut texts = vec![
            String::new(),
            String::from("null"),
            " ".repeat(1 << 20) + "{}",
        ];
        for key in a_link().write().keys() {
            let mut without = whole.clone();
            without.as_object_mut().unwrap().remove(key);
            texts.push(without.to_string());
        }
        for (key, value) in [
            ("format", json!(2)),
            ("site", json!("http://example.com")),
            ("upload", json!("https://cco.ccoverwatch.com")),
            ("upload", json!("https://up.example.com/v1")),
            // A name that is not this program's could name somebody else's key.
            ("key_name", json!("another-key")),
            ("key_name", json!("ccomem-device-0123ABCD")),
            ("key_name", json!("ccomem-device-0123abcde")),
            ("key_id", json!("short")),
            ("number", json!(MAX_WHOLE + 1)),
            ("number", json!(-1)),
            ("resend", json!("a b")),
            ("skip", json!([1.5])),
            ("allowed", json!({})),
            ("sightings", json!("yes")),
        ] {
            let mut wrong = whole.clone();
            wrong[key] = value;
            texts.push(wrong.to_string());
        }
        for text in texts {
            folder.put(LINK, &text);
            let shown = &text[..text.len().min(300)];
            assert_eq!(home.link(), Err(broken(LINK)), "{shown}");
            assert_eq!(fs::read(folder.0.join(LINK)).unwrap(), text.as_bytes());
        }
        assert_eq!(
            broken(LINK).to_string(),
            "link.json is broken: it does not hold what it should. It was left as it is"
        );
    }

    #[test]
    fn what_cannot_be_written_is_said() {
        // The folder's name is taken by a file.
        let folder = Folder::new();
        folder.put("taken", "");
        let home = Home::new(folder.0.join("taken"));
        let error = home.save_link(&a_link()).unwrap_err();
        assert_eq!((error.name, error.trouble), (LINK, Trouble::Write));
        assert!(error
            .to_string()
            .starts_with("link.json could not be written"));
    }

    #[test]
    fn the_newest_1000_skipped_ids_are_kept() {
        let mut link = a_link();
        link.remember_skip(&[3, 1]);
        assert_eq!(link.skip, [2, 3, 1]);
        let many: Vec<u64> = (1001..=2000).collect();
        for part in many.chunks(64) {
            link.remember_skip(part);
        }
        assert_eq!(link.skip, many);
        link.remember_skip(&[1001]);
        assert_eq!(link.skip.len(), 1000);
        assert_eq!((link.skip[0], link.skip[999]), (1002, 1001));
    }

    #[test]
    fn skipped_wins_and_only_a_yes_lifts_it() {
        let mut link = a_link();
        assert_eq!(link.choice(3), Choice::Send);
        assert_eq!(link.choice(4), Choice::Never);
        assert_eq!(link.choice(5), Choice::NotAsked);
        link.remember_skip(&[3]);
        assert_eq!(link.choice(3), Choice::Skipped);
        link.choose(3, false);
        assert_eq!(link.choice(3), Choice::Skipped);
        link.choose(3, true);
        assert_eq!(link.choice(3), Choice::Send);
        assert_eq!((link.skip, link.refused), (vec![1, 2], vec![4]));
    }

    #[test]
    fn pushed_off_the_skip_list_is_not_sent() {
        let mut link = a_link();
        link.remember_skip(&[3]);
        let many: Vec<u64> = (1000..2000).collect();
        link.remember_skip(&many);
        assert_eq!(link.skip, many);
        assert_eq!(link.choice(3), Choice::NotAsked);
    }

    #[test]
    fn a_change_starts_from_the_file() {
        let folder = Folder::new();
        let home = folder.home();
        let id = a_link().key_id;
        assert_eq!(home.change_link(&id, |_| ()), Ok(None));
        assert!(!folder.0.exists());
        home.save_link(&a_link()).unwrap();
        // Many hands at once, and no change is lost.
        std::thread::scope(|scope| {
            for hand in 0..4 {
                let (home, id) = (&home, &id);
                scope.spawn(move || {
                    for uid in 0..10 {
                        let change = |link: &mut Link| link.allowed.push(100 * hand + uid);
                        assert_eq!(home.change_link(id, change), Ok(Some(())));
                    }
                });
            }
        });
        assert_eq!(home.link().unwrap().unwrap().allowed.len(), 41);
        assert_eq!(folder.names(), [LINK]);
        assert_eq!(home.change_link("another key", |_| ()), Ok(None));
        home.remove_link().unwrap();
        assert_eq!(home.change_link(&id, |_| ()), Ok(None));
        assert_eq!(home.link(), Ok(None));
    }
}
