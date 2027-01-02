//! The app's two files in the person's own folder: `settings.json`, what the
//! person chose, and `link.json`, what the program keeps about its link
//! (PROTOCOL 9). There is no secret in either.
//!
//! `settings.json` belongs to more than one program, so one piece of code
//! reads and writes it for all of them: `ccomem-settings`. The other files
//! are this program's own.
//!
//! A file is written beside its old self and then put in its place, so it is
//! never half written. A file that cannot be understood is an error that
//! names it, and is left as it is. Keys that this version does not know stay
//! in the file when it is written again.

use crate::address::{site_address, upload_address, Door, Site};
use crate::proto::{self, MAX_WHOLE};
use ccomem_ports::{Store, StoreError};
use ccomem_settings::{FileStore, SettingsError};
use serde_json::{json, Map, Value};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) const SETTINGS: &str = "settings.json";
pub(crate) const LINK: &str = "link.json";

/// The keys of `settings.json` for what the window asks: whether the person wants to be told of a
/// new character, which is so until they say no, and whether they were told that the program goes
/// on when its window is closed.
pub const TELL_OF_NEW: &str = "tell_of_new";
pub const TOLD_OF_CLOSING: &str = "told_of_closing";

/// The folder of the bodies that were sent.
pub(crate) const SENT: &str = "sent";

/// What the program keeps about the last batch.
pub(crate) const LAST: &str = "last.json";

/// The name of a key that was made for a link which is not finished yet.
const NEW_KEY: &str = "new-key.json";

/// The skip list of the links that were here before. The reader still keeps those
/// characters away, and only the person's yes brings one back.
pub(crate) const SKIPPED: &str = "skipped.json";

/// The file that is open while a program changes `link.json`.
const LOCK: &str = "link.lock";

/// The file that is open while an app of this Windows account runs.
const APP: &str = "run.lock";

/// The file that is there while a command wants the running app to end.
const APP_END: &str = "run.stop";

/// How many times [`APP`] is tried. Windows takes a moment to remove it.
const APP_TRIES: u32 = 10;

/// The same for [`APP_END`].
const END_TRIES: u32 = 3;

/// What others may do with an open file, as Windows numbers it.
const SHARE_READ: u32 = 1;
const SHARE_WRITE: u32 = 2;
const SHARE_ALL: u32 = 7;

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

/// How many characters a link remembers having met. With more than that on one
/// PC, each new one waits for its own answer.
const MET_KEPT: usize = 1000;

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
        let what = match self.trouble {
            Trouble::Broken => {
                return write!(
                    f,
                    "{name} is broken: it does not hold what it should. It was left as it is"
                )
            }
            Trouble::Read => "read",
            Trouble::Write => "written",
            Trouble::Remove => "removed",
        };
        write!(f, "{name} could not be {what}")?;
        match code {
            0 => Ok(()),
            code => write!(f, " (Windows error {code})"),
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
pub(crate) fn broken(name: &'static str) -> StateError {
    StateError {
        name,
        trouble: Trouble::Broken,
        code: 0,
    }
}

pub(crate) type Keys = Map<String, Value>;

/// What the person chose about the link. `settings.json` holds more than
/// that: every other key in it belongs to somebody else and stays as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    site: Site,
    label: String,
}

impl Settings {
    fn read(store: &dyn Store) -> Option<Settings> {
        let text = |key: &str, usual: &str| match store.get(key) {
            None => Some(usual.to_owned()),
            Some(Value::String(text)) => Some(text),
            Some(_) => None,
        };
        let site = site_address(&text("site", USUAL_SITE)?).ok()?;
        let label = proto::label_clean(&text("label", proto::USUAL_LABEL)?);
        Some(Settings { site, label })
    }

    /// The site that this PC links to.
    pub fn site(&self) -> &Site {
        &self.site
    }

    /// What the site calls this PC: 1 to 32 characters, none of them a
    /// control character.
    pub fn label(&self) -> &str {
        &self.label
    }
}

/// Opens a file to read it. Windows refuses that for a moment while the file is replaced or
/// removed, and that is no trouble to tell a person about: a moment later it is the new file,
/// or none.
fn open(file: &Path) -> std::io::Result<File> {
    const REFUSED: i32 = 5;
    let mut tries = 5;
    loop {
        match File::open(file) {
            Err(error) if error.raw_os_error() == Some(REFUSED) && tries > 0 => {
                tries -= 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            opened => return opened,
        }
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
    /// When this PC was linked, in Unix seconds. `None` in a file of a version
    /// that did not keep it.
    pub linked_at: Option<u64>,
    /// Whether a character that is seen for the first time may be sent without
    /// a question. Off in a new link, and where the file does not say.
    pub send_new: bool,
    /// The characters that were met with this link, whatever was answered for
    /// them. Only one that is not here can be new: see [`Link::meet`].
    pub met: Vec<u64>,
    /// Whether everybody who was there when the link was new is among them.
    /// Until then nobody can be told from one that was there before.
    pub met_all: bool,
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
    let own = name.strip_prefix(KEY_NAME_START);
    // A development build may be given a key that a test made.
    #[cfg(feature = "stand-in")]
    let own = own.or(name.strip_prefix("ccomem-test-"));
    own.is_some_and(|rest| rest.len() == 8 && rest.bytes().all(hex))
}

impl Link {
    fn read(mut keys: Keys) -> Option<Link> {
        let mut take = |key: &str| keys.remove(key);
        let text = |value: Option<Value>| match value {
            Some(Value::String(text)) => Some(text),
            _ => None,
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
            skip: ids(take("skip")?)?,
            allowed: ids(take("allowed")?)?,
            refused: ids(take("refused")?)?,
            sightings: take("sightings")?.as_bool()?,
            // Version 0.1 wrote none of these four.
            linked_at: match take("linked_at") {
                Some(time) => Some(whole(&time)?),
                None => None,
            },
            send_new: take("send_new").map_or(Some(false), |on| on.as_bool())?,
            met: take("met").map_or(Some(Vec::new()), ids)?,
            met_all: take("met_all").map_or(Some(false), |all| all.as_bool())?,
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
            "send_new": self.send_new,
            "met": self.met,
            "met_all": self.met_all,
        });
        let mut keys = self.other.clone();
        if let Some(time) = self.linked_at {
            keys.insert(String::from("linked_at"), json!(time));
        }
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
        self.note(uid);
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
        ids.iter().for_each(|&uid| self.note(uid));
        self.allowed.retain(|kept| !ids.contains(kept));
        remember(&mut self.skip, ids);
    }

    fn note(&mut self, uid: u64) {
        if self.met.len() < MET_KEPT && !self.met.contains(&uid) {
            self.met.push(uid);
        }
    }

    /// Whether a character was never met with this link, so that
    /// [`Link::meet`] has something to do. Once the list is full nobody is
    /// new any more, and each one waits for its own answer.
    pub fn is_new(&self, uid: u64) -> bool {
        self.met.len() < MET_KEPT
            && !self.met.contains(&uid)
            && self.choice(uid) == Choice::NotAsked
    }

    /// Notes the characters that are seen now, and gives those that are sent
    /// from now on because of it. While [`Link::send_new`] is on, that is the
    /// person's yes to each one that is new, and it is kept like a yes to a
    /// question. It is none to one that waited before, that was refused, or
    /// that a site kept away: `kept_away` are those of links that are gone.
    ///
    /// `all` says that nobody who is there now is missing from `seen`. Until
    /// that was so once it is a yes to nobody: the person may have ticked the
    /// box before they could see who was there already.
    pub fn meet(&mut self, seen: &[u64], kept_away: &[u64], all: bool) -> Vec<u64> {
        let answers = self.send_new && self.met_all;
        self.met_all |= all;
        let mut allowed = Vec::new();
        for &uid in seen {
            if !self.is_new(uid) {
                continue;
            }
            self.note(uid);
            if answers && !kept_away.contains(&uid) {
                self.choose(uid, true);
                allowed.push(uid);
            }
        }
        allowed
    }
}

/// Puts ids on a skip list, the newest last, and keeps no more than it may hold.
fn remember(skips: &mut Vec<u64>, ids: &[u64]) {
    for &id in ids {
        skips.retain(|&kept| kept != id);
        skips.push(id);
    }
    let over = skips.len().saturating_sub(SKIP_KEPT);
    skips.drain(..over);
}

/// A kept whole number.
fn whole(value: &Value) -> Option<u64> {
    value.as_u64().filter(|&number| number <= MAX_WHOLE)
}

/// A kept list of ids.
fn ids(value: Value) -> Option<Vec<u64>> {
    value.as_array()?.iter().map(whole).collect()
}

/// How the app runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    /// In a console window, where a person sees it.
    Console,
    /// Without one.
    Background,
}

/// Shows that no other app of this Windows account can run, for as long as it lives: this
/// program is the app itself, or a command that keeps apps out. Who is given it need not ask,
/// and must not end or start an app itself.
pub struct Held {
    /// The file that is open for that.
    _file: File,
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

    /// The settings file, one key at a time. A file that is there and cannot
    /// be used is an error.
    pub fn store(&self) -> Result<FileStore, StateError> {
        FileStore::open(&self.folder.join(SETTINGS)).map_err(|error| match error {
            SettingsError::Damaged => broken(SETTINGS),
            SettingsError::CouldNotRead => StateError {
                name: SETTINGS,
                trouble: Trouble::Read,
                code: 0,
            },
        })
    }

    /// The person's settings. A PC that has none yet has the usual ones.
    pub fn settings(&self) -> Result<Settings, StateError> {
        Settings::read(&self.store()?).ok_or(broken(SETTINGS))
    }

    /// Makes this the site that the PC links to.
    pub fn save_site(&self, site: &Site) -> Result<(), StateError> {
        let kept = self
            .store()?
            .set("site", Some(Value::from(site.to_string())));
        kept.map_err(|error| match error {
            StoreError::CouldNotRead => broken(SETTINGS),
            StoreError::CouldNotWrite => StateError {
                name: SETTINGS,
                trouble: Trouble::Write,
                code: 0,
            },
        })
    }

    /// The site that this PC sends to, or would link to: the one of its link,
    /// and without a link the one in the settings.
    pub fn site_in_use(&self) -> Result<Site, StateError> {
        match self.link()? {
            Some(link) => Ok(link.site),
            None => Ok(self.settings()?.site),
        }
    }

    /// Keeps the name of a key that is about to be made for a link. When the
    /// program is ended before the link stands, the key can be found by it
    /// and deleted.
    pub(crate) fn name_new_key(&self, name: &str) -> Result<(), StateError> {
        let keys = Keys::from_iter([(String::from("key_name"), Value::from(name))]);
        self.write(NEW_KEY, &keys)
    }

    /// The same for a key that the site may take for a link of this PC, with where the site can
    /// be told that it is none.
    pub(crate) fn name_known_key(
        &self,
        name: &str,
        site: &Site,
        upload: &Door,
    ) -> Result<(), StateError> {
        let keys = Keys::from_iter([
            (String::from("key_name"), Value::from(name)),
            (String::from("site"), Value::from(site.to_string())),
            (String::from("upload"), Value::from(upload.to_string())),
        ]);
        self.write(NEW_KEY, &keys)
    }

    /// Where the site of such a key is told, if that was kept.
    pub(crate) fn new_key_door(&self) -> Option<Door> {
        let keys = self.read(NEW_KEY).ok()??;
        let text = |key: &str| keys.get(key).and_then(Value::as_str);
        let site = site_address(text("site")?).ok()?;
        upload_address(text("upload")?, &site).ok()
    }

    /// The name of such a key, if one was kept.
    pub(crate) fn new_key(&self) -> Result<Option<String>, StateError> {
        let Some(keys) = self.read(NEW_KEY)? else {
            return Ok(None);
        };
        let name = keys.get("key_name").and_then(Value::as_str);
        let name = name.filter(|name| is_key_name(name));
        name.map(|name| Some(name.to_owned()))
            .ok_or(broken(NEW_KEY))
    }

    /// Forgets that name.
    pub(crate) fn forget_new_key(&self) -> Result<(), StateError> {
        gone(fs::remove_file(self.place(NEW_KEY))).map_err(failed(NEW_KEY, Trouble::Remove))
    }

    /// What is kept about the link. `None` when this PC is not linked.
    pub fn link(&self) -> Result<Option<Link>, StateError> {
        let Some(keys) = self.read(LINK)? else {
            return Ok(None);
        };
        Link::read(keys).map(Some).ok_or(broken(LINK))
    }

    /// The characters that a site said to skip on a link that is gone, as far
    /// as the person has not said yes to them since.
    pub(crate) fn old_skips(&self) -> Result<Vec<u64>, StateError> {
        let Some(mut keys) = self.read(SKIPPED)? else {
            return Ok(Vec::new());
        };
        keys.remove("skip").and_then(ids).ok_or(broken(SKIPPED))
    }

    /// Changes that list. One that is empty then has no file.
    fn change_old_skips(&self, change: impl FnOnce(&mut Vec<u64>)) -> Result<(), StateError> {
        let _held = self.lock()?;
        let mut skips = self.old_skips()?;
        change(&mut skips);
        if skips.is_empty() {
            return gone(fs::remove_file(self.place(SKIPPED)))
                .map_err(failed(SKIPPED, Trouble::Remove));
        }
        let keys = Keys::from_iter([(String::from("skip"), Value::from(skips))]);
        self.write(SKIPPED, &keys)
    }

    /// Keeps the skip list of a link that is about to go.
    pub(crate) fn keep_skips(&self, ids: &[u64]) -> Result<(), StateError> {
        if ids.is_empty() {
            return Ok(());
        }
        self.change_old_skips(|skips| remember(skips, ids))
    }

    /// Takes a character off that list: the person said yes to it.
    pub(crate) fn lift_old_skip(&self, uid: u64) -> Result<(), StateError> {
        self.change_old_skips(|skips| skips.retain(|&kept| kept != uid))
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
        self.held(LOCK, LOCK_TRIES, 0)
            .map_err(failed(LINK, Trouble::Write))
    }

    /// Makes this program the one running app of this Windows account, in a
    /// console, for as long as the file it gives back is open. `None` while
    /// there is another one, or a command that keeps apps out.
    pub fn only_app(&self) -> Result<Option<File>, StateError> {
        self.run_as(App::Console)
    }

    /// The same for an app of either kind.
    ///
    /// What the holder lets others do with the file tells its kind. So the
    /// kind is there from the moment the file is held, and goes with it.
    pub fn run_as(&self, how: App) -> Result<Option<File>, StateError> {
        self.hold_app(match how {
            App::Console => 0,
            App::Background => SHARE_READ,
        })
    }

    /// The same, as something to hand on to those who need to know it.
    pub fn hold(&self, how: App) -> Result<Option<Held>, StateError> {
        let file = self.run_as(how)?;
        Ok(file.map(|_file| Held { _file }))
    }

    /// Keeps every app of this Windows account from starting while a command
    /// works. The command is no running app itself.
    pub fn keep_apps_out(&self) -> Result<Option<Held>, StateError> {
        let file = self.hold_app(SHARE_WRITE)?;
        Ok(file.map(|_file| Held { _file }))
    }

    fn hold_app(&self, share: u32) -> Result<Option<File>, StateError> {
        match self.held(APP, APP_TRIES, share) {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.raw_os_error() == Some(HELD) => Ok(None),
            Err(error) => Err(failed(APP, Trouble::Write)(error)),
        }
    }

    /// Asks the running app to end, for as long as the file it gives back is
    /// open. `None` while another command asks for the same.
    pub fn ask_end(&self) -> Result<Option<File>, StateError> {
        match self.held(APP_END, END_TRIES, 0) {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.raw_os_error() == Some(HELD) => Ok(None),
            Err(error) => Err(failed(APP_END, Trouble::Write)(error)),
        }
    }

    /// The app of this Windows account that runs now, if there is one.
    /// Asking leaves no trace.
    pub fn running_app(&self) -> Option<App> {
        let place = self.place(APP);
        let kept_out = |options: &mut OpenOptions| {
            let opened = options.share_mode(SHARE_ALL).open(&place);
            opened.is_err_and(|error| error.raw_os_error() == Some(HELD))
        };
        // Only a program that runs keeps others out. What a power cut left does not.
        if !kept_out(File::options().write(true)) {
            None
        } else if kept_out(File::options().read(true)) {
            Some(App::Console)
        } else if place.exists() {
            Some(App::Background)
        } else {
            // It ended between the two looks.
            None
        }
    }

    /// Removes a [`APP_END`] that nobody holds open, as a power cut leaves it.
    /// The one that starts to run does this, so that it does not end at once.
    /// It is an error when something of that name stays.
    pub fn forget_end(&self) -> Result<(), StateError> {
        if !self.end_asked() {
            return Ok(());
        }
        // Windows removes the file when it closes. A command that waits for the end keeps it.
        match self.held(APP_END, END_TRIES, 0) {
            Err(error) if error.raw_os_error() != Some(HELD) => {
                Err(failed(APP_END, Trouble::Remove)(error))
            }
            _ => Ok(()),
        }
    }

    /// Whether another command wants the running app to end.
    pub fn end_asked(&self) -> bool {
        self.place(APP_END).exists()
    }

    /// Opens a file that nobody else can hold meanwhile, and that Windows
    /// removes when it closes. `share` is what others may open it for.
    fn held(&self, name: &str, most: u32, share: u32) -> std::io::Result<File> {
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
                .share_mode(share)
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
        let file = match open(&self.folder.join(name)) {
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

    pub(crate) fn write(&self, name: &'static str, keys: &Keys) -> Result<(), StateError> {
        let text = serde_json::to_vec_pretty(keys).map_err(|_| broken(name))?;
        self.put(name, &text)
    }

    /// Writes a file beside its old self and then puts it in its place.
    pub(crate) fn put(&self, name: &'static str, bytes: &[u8]) -> Result<(), StateError> {
        let new = self.folder.join(format!("{name}.new"));
        let write = || {
            fs::create_dir_all(&self.folder)?;
            let mut file = File::create(&new)?;
            file.write_all(bytes)?;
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
pub(crate) fn gone(removal: std::io::Result<()>) -> std::io::Result<()> {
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
            linked_at: Some(1_798_700_000),
            send_new: true,
            met: vec![1, 2, 3, 4],
            met_all: true,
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
    fn one_changed_setting_leaves_the_others() {
        let folder = Folder::new();
        let long = "x".repeat(40);
        let mut before = json!({
            "label": long,
            "new": {"deep": [1, null]},
            "start": "windows",
            "ha": {"address": "http://127.0.0.1:8123", "on": true},
            "site": "https://example.com/",
        });
        folder.put(SETTINGS, &before.to_string());
        let home = folder.home();
        let settings = home.settings().unwrap();
        assert_eq!(settings.site().to_string(), "https://example.com");
        assert_eq!(settings.label(), &long[..32]);
        let site = site_address("https://example.com/cco").unwrap();
        home.save_site(&site).unwrap();
        before["site"] = json!("https://example.com/cco");
        assert_eq!(folder.json(SETTINGS), before);
        assert_eq!(home.settings().unwrap().site(), &site);
        assert_eq!(folder.names(), [SETTINGS]);
        // Without a link the site in use is the one in the settings.
        assert_eq!(home.site_in_use(), Ok(site));
        home.save_link(&a_link()).unwrap();
        assert_eq!(home.site_in_use(), Ok(a_link().site));
    }

    #[test]
    fn a_broken_settings_file_is_not_replaced() {
        let folder = Folder::new();
        folder.put(SETTINGS, "{");
        let site = site_address("https://example.com").unwrap();
        assert_eq!(folder.home().save_site(&site), Err(broken(SETTINGS)));
        assert_eq!(fs::read(folder.0.join(SETTINGS)).unwrap(), b"{");
        assert_eq!(folder.names(), [SETTINGS]);
    }

    #[test]
    fn the_name_of_a_new_key_is_kept() {
        let folder = Folder::new();
        let home = folder.home();
        assert_eq!(home.new_key(), Ok(None));
        assert_eq!(home.forget_new_key(), Ok(()));
        let name = "ccomem-device-0123abcd";
        home.name_new_key(name).unwrap();
        assert_eq!(home.new_key(), Ok(Some(name.to_owned())));
        assert!(home.new_key_door().is_none());
        // Where the site is told is kept with it, and only an address that this site may name.
        let site = site_address("https://example.com").unwrap();
        let upload = upload_address("https://up.example.com", &site).unwrap();
        home.name_known_key(name, &site, &upload).unwrap();
        assert_eq!(home.new_key(), Ok(Some(name.to_owned())));
        assert_eq!(home.new_key_door(), Some(upload));
        let kept = fs::read_to_string(folder.0.join(NEW_KEY)).unwrap();
        folder.put(NEW_KEY, &kept.replace("up.example.com", "up.example.org"));
        assert!(home.new_key_door().is_none());
        home.forget_new_key().unwrap();
        assert_eq!(home.new_key(), Ok(None));
        // A name that is not this program's could name somebody else's key.
        for text in ["{", "{}", r#"{"key_name": "another-key"}"#] {
            folder.put(NEW_KEY, text);
            assert_eq!(home.new_key(), Err(broken(NEW_KEY)), "{text}");
        }
    }

    #[test]
    fn a_link_is_kept_whole() {
        let folder = Folder::new();
        let home = folder.home();
        home.save_link(&a_link()).unwrap();
        assert_eq!(home.link(), Ok(Some(a_link())));
        // A later version of the program has put a key of its own in, and an
        // editor its mark at the start of the file.
        let mut file = folder.json(LINK);
        file["new"] = json!([1, {"a": null}]);
        folder.put(LINK, &format!("\u{feff}{file}"));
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

    /// It is the same lock that a command looks at, and it goes with the value.
    #[test]
    fn one_app_holds_it() {
        let folder = Folder::new();
        let held = folder.home().hold(App::Background).unwrap();
        assert!(held.is_some());
        assert_eq!(folder.home().running_app(), Some(App::Background));
        assert!(folder.home().hold(App::Background).unwrap().is_none());
        assert!(folder.home().only_app().unwrap().is_none());
        drop(held);
        assert_eq!(folder.home().running_app(), None);
        assert!(folder.home().hold(App::Console).unwrap().is_some());
    }

    /// A link that version 0.1 kept has no moment, and asks for each character.
    #[test]
    fn a_link_of_an_older_version_is_read() {
        let folder = Folder::new();
        let home = folder.home();
        let mut old = Value::Object(a_link().write());
        let keys = old.as_object_mut().unwrap();
        assert_eq!(keys.remove("linked_at"), Some(json!(1_798_700_000)));
        assert_eq!(keys.remove("send_new"), Some(json!(true)));
        assert_eq!(keys.remove("met"), Some(json!([1, 2, 3, 4])));
        assert_eq!(keys.remove("met_all"), Some(json!(true)));
        folder.put(LINK, &old.to_string());
        let link = home.link().unwrap().unwrap();
        assert_eq!((link.linked_at, link.send_new), (None, false));
        assert!(link.met.is_empty() && !link.met_all);
        // Nobody makes a moment up when the file is written again.
        home.save_link(&link).unwrap();
        old["send_new"] = json!(false);
        old["met"] = json!([]);
        old["met_all"] = json!(false);
        assert_eq!(folder.json(LINK), old);
        assert_eq!(home.link(), Ok(Some(link)));
    }

    /// While somebody still has a removed file open, Windows refuses to open it once more: it is
    /// there, and it is not. A moment later it is gone, and that is what the person is told.
    #[test]
    fn a_file_that_goes_is_no_trouble() {
        const DELETE: u32 = 0x0001_0000;
        const GOES_WITH_THE_LAST: u32 = 0x0400_0000;
        let folder = Folder::new();
        folder.put(LINK, "{}");
        let place = folder.0.join(LINK);
        let held = File::open(&place).unwrap();
        let mut options = OpenOptions::new();
        options.access_mode(DELETE).custom_flags(GOES_WITH_THE_LAST);
        drop(options.open(&place).unwrap());
        assert_eq!(File::open(&place).unwrap_err().raw_os_error(), Some(5));
        let soon = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            drop(held);
        });
        assert_eq!(folder.home().link(), Ok(None));
        soon.join().unwrap();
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
        let newer = ["linked_at", "send_new", "met", "met_all"];
        for key in a_link().write().keys() {
            if newer.contains(&key.as_str()) {
                continue;
            }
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
            ("linked_at", json!("today")),
            ("linked_at", json!(null)),
            ("send_new", json!(1)),
            ("met", json!([-1])),
            ("met_all", json!("all")),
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

    /// Nobody is sent for being met while the box is off, and nobody who was met then is sent
    /// when it is ticked later.
    #[test]
    fn who_waited_goes_on_waiting() {
        let mut link = a_link();
        (link.send_new, link.met) = (false, Vec::new());
        assert!(link.is_new(5) && !link.is_new(3));
        assert!(link.meet(&[5, 6], &[], true).is_empty());
        assert!(!link.is_new(5));
        link.send_new = true;
        assert!(link.meet(&[5, 6], &[], true).is_empty());
        assert_eq!(
            (link.choice(5), link.choice(6)),
            (Choice::NotAsked, Choice::NotAsked)
        );
        assert_eq!(link.meet(&[6, 7], &[], true), [7]);
        assert_eq!(link.choice(7), Choice::Send);
        // It is a yes like any other: a no takes it back for good.
        link.choose(7, false);
        assert!(link.meet(&[7], &[], true).is_empty());
        assert_eq!(link.choice(7), Choice::Never);
    }

    /// The box may be ticked before the person can see who is there already. Those wait for an
    /// answer like all who were there before, until the whole list was met once.
    #[test]
    fn the_box_is_no_answer_for_the_old_ones() {
        let mut link = a_link();
        (link.send_new, link.met_all, link.met) = (true, false, Vec::new());
        for (seen, all) in [(&[][..], false), (&[5], false), (&[5, 6], true)] {
            assert!(link.meet(seen, &[], all).is_empty());
            assert_eq!(link.met_all, all);
        }
        for uid in [5, 6] {
            assert_eq!(link.choice(uid), Choice::NotAsked);
        }
        // A later list that is not whole takes nothing of it back.
        assert_eq!(link.meet(&[5, 6, 7], &[], false), [7]);
    }

    /// The box answers for nobody who has an answer, and for nobody whom a site kept away.
    #[test]
    fn the_box_lifts_no_no() {
        let mut link = a_link();
        link.met.clear();
        assert_eq!(link.meet(&[1, 2, 3, 4, 8, 9], &[8], true), [9]);
        assert_eq!((&link.skip[..], &link.refused[..]), (&[1, 2][..], &[4][..]));
        assert_eq!(
            (link.choice(8), link.choice(9)),
            (Choice::NotAsked, Choice::Send)
        );
        // The one that was kept away is known now, and waits also when that list is gone.
        assert!(link.meet(&[8], &[], true).is_empty());
        // What the site has deleted does not come back by itself, not even when it drops off the
        // list of the skipped ones.
        // Number 3 was allowed by an older version, which noted nobody.
        link.remember_skip(&[9, 3]);
        let many: Vec<u64> = (5000..5990).collect();
        link.remember_skip(&many);
        link.remember_skip(&[6000, 6001, 6002, 6003, 6004, 6005, 6006, 6007, 6008, 6009]);
        for uid in [9, 3] {
            assert_eq!(link.choice(uid), Choice::NotAsked);
        }
        assert!(link.meet(&[9, 3], &[], true).is_empty());
    }

    #[test]
    fn a_full_list_lets_nobody_in() {
        let mut link = a_link();
        link.met.clear();
        let many: Vec<u64> = (100..1100).collect();
        assert!(link.meet(&many, &many, true).is_empty());
        assert_eq!((link.met.len(), link.is_new(7)), (1000, false));
        assert!(link.meet(&[7], &[], true).is_empty());
        assert_eq!(link.choice(7), Choice::NotAsked);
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
