//! Linking this PC to an account on a site, and unlinking it (PROTOCOL 3).
//!
//! The order of things is what makes a link safe, so it is all in one place
//! here: nothing is asked of the person before the browser was sent back to
//! the site, nothing but the requests of a link is sent before their yes,
//! and a link that is not finished leaves no key and no file behind.

use crate::address::{upload_address, AddressError, Door, Page, Site};
use crate::door::{DoorError, NextNumber, SignedDoor};
use crate::gate;
use crate::kept::Last;
use crate::listener::{Answer, Limits, Listener};
use crate::outside::{forget_typed, Heard, Outside, PcKey};
use crate::proto::{self, Refusal, Standing};
use crate::send::{seconds, End};
use crate::state::{Held, Home, Link, StateError, Trouble, KEY_NAME_START};
use crate::web::{Step, ToTheEnd, WebError};
use ccomem_win_user::{sha256, Error};
use std::cell::Cell;
use std::fmt;
use std::time::Duration;

/// How long the hand-over from the browser is waited for.
pub(crate) const HAND_OVER: Duration = Duration::from_secs(5 * 60);

/// How long nothing must reach the listener before a code may be pasted.
const QUIET: Duration = Duration::from_secs(60);

/// How long one look for the hand-over or for a typed line takes.
pub(crate) const LOOK: Duration = Duration::from_millis(200);

/// How long the person has to answer the question.
pub(crate) const ANSWER: Duration = Duration::from_secs(10 * 60);

/// How long the site is asked whether the browser came back.
const SEEN: Duration = Duration::from_secs(2 * 60);

/// The time between two such requests.
const SEEN_AGAIN: Duration = Duration::from_secs(2);

/// The time before the next one when the site cannot take anything now.
const LATER: Duration = Duration::from_secs(60);

/// Why this PC was not linked. The texts are fixed words, whole numbers and
/// nothing of what an answer said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotLinked {
    /// This PC has a link.
    Already,
    /// The person did not agree to the notice for this site. Nobody was asked for anything.
    NotAgreed,
    /// A file of the program could not be used.
    State(StateError),
    /// The site did not answer.
    NoSite(WebError),
    /// What answered is no site that this program can link to.
    NotASite,
    /// The site named an upload address that is not allowed.
    Upload(AddressError),
    /// Windows refused something: a key, a hash or random bytes.
    Windows(Error),
    /// The program could not listen for the browser.
    NoListener,
    /// No code came within five minutes.
    NoCode,
    /// The code could not be redeemed, for want of an answer.
    Door(DoorError),
    /// The site refused a request of the link.
    Refused(Refusal),
    /// The site gave an answer that the protocol does not know.
    NotUnderstood,
    /// The browser could not be sent back to the site.
    NoBrowser,
    /// The person said no.
    No,
    /// The person cancelled it before their yes.
    Cancelled,
    /// The person gave no answer.
    NoAnswer,
    /// The browser did not come back signed in to the right account.
    NotSeen,
    /// The site ended the attempt before the person's yes reached it. Most often the browser came
    /// back signed in to another account; the site does not say so.
    EndedThere,
}

impl fmt::Display for NotLinked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotLinked::Already => {
                return f.write_str("This PC is linked already. Unlink it first: ccomem unlink")
            }
            NotLinked::NotSeen => {
                return f.write_str(
                    "This PC was NOT linked: the browser did not come back signed in to the \
                     account that approved it.",
                )
            }
            _ => f.write_str("This PC was NOT linked: ")?,
        }
        match self {
            NotLinked::Already | NotLinked::NotSeen => Ok(()),
            NotLinked::State(error) => write!(f, "{error}."),
            NotLinked::NoSite(error) => write!(f, "the site could not be reached. {error}."),
            NotLinked::NotASite => {
                f.write_str("the site did not answer the way a site for this program does.")
            }
            NotLinked::Upload(error) => {
                write!(
                    f,
                    "the site names an upload address that is not allowed: {error}."
                )
            }
            NotLinked::Windows(error) => write!(f, "{error}."),
            NotLinked::NoListener => {
                f.write_str("the program could not listen for the browser on 127.0.0.1.")
            }
            NotLinked::NoCode => f.write_str("no approval came within 5 minutes."),
            NotLinked::Door(error) => write!(f, "{error}."),
            NotLinked::Refused(Refusal::Clock { .. }) => {
                f.write_str("the clock of this PC and the clock of the site do not agree.")
            }
            NotLinked::Refused(refusal) => {
                write!(f, "the site refused it (\"{}\").", refusal.word())
            }
            NotLinked::NotUnderstood => {
                f.write_str("the site gave an answer that this program does not understand.")
            }
            NotLinked::NoBrowser => f.write_str("the browser could not be opened."),
            NotLinked::NotAgreed => f.write_str("you did not agree to the notice."),
            NotLinked::No => f.write_str("you said no."),
            NotLinked::Cancelled => f.write_str("you cancelled it."),
            NotLinked::NoAnswer => f.write_str("there was no answer to the question."),
            NotLinked::EndedThere => f.write_str(
                "the site ended this attempt. Most often the browser is signed in to another \
                 account than the one that approved it.",
            ),
        }
    }
}

impl std::error::Error for NotLinked {}

impl From<StateError> for NotLinked {
    fn from(error: StateError) -> NotLinked {
        NotLinked::State(error)
    }
}

impl From<Error> for NotLinked {
    fn from(error: Error) -> NotLinked {
        NotLinked::Windows(error)
    }
}

impl From<DoorError> for NotLinked {
    fn from(error: DoorError) -> NotLinked {
        NotLinked::Door(error)
    }
}

/// What an answer that is not the hoped-for one says.
fn refused(status: u16, body: &[u8]) -> NotLinked {
    proto::refusal(status, body).map_or(NotLinked::NotUnderstood, NotLinked::Refused)
}

/// The person who links a PC, as the steps of linking talk to them: at a console, or through the
/// window. Each function but [`Person::typed`] and [`Person::says_yes`] only tells them
/// something and waits for nothing.
pub trait Person {
    /// The site answered: its name, its address, and where uploads will go.
    fn found(&self, _name: &str, _site: &str, _goes_to: &str) {}
    /// The browser is about to open a page that shows this code.
    fn about_to_open(&self, _code: &str) {}
    /// Whether the page is to be opened once more. It is asked only until a code came.
    fn open_again(&self) -> bool {
        false
    }
    /// The code to compare with the one on the page, and where uploads will go. `opened` says
    /// whether the browser opened the page at this address.
    fn check_code(&self, code: &str, goes_to: &str, address: &str, opened: bool);
    /// Nothing came back from the browser for a while: the page's code may be typed now.
    fn may_type(&self);
    /// What was typed since the last look, if anything was. It waits for that a moment, at most
    /// [`LOOK`].
    fn typed(&self) -> Option<String>;
    /// What was typed is no code.
    fn not_a_code(&self);
    /// The last question, before anything is sent for this account. `None` when no answer came
    /// in the time there is, and when they cancelled.
    fn says_yes(&self, account: &str, site: &str) -> Option<bool>;
    /// They said yes, and the link is being finished. `waits_for_browser` says whether the site
    /// still waits for the browser to come back.
    fn finishing(&self, waits_for_browser: bool);
    /// Whether they cancelled. It is asked for in every wait before their yes, and never after it.
    fn cancelled(&self) -> bool;
    /// Nothing comes of this link, and what came of it so far is taken back at the site.
    fn taking_back(&self) {}
    /// The site could not be told that nothing comes of this link.
    fn not_told(&self) {}
}

/// The person at the console.
struct AtConsole<'a> {
    outside: &'a Outside<'a>,
    /// Whether nobody can type there.
    closed: Cell<bool>,
}

impl AtConsole<'_> {
    fn say(&self, text: &str) {
        self.outside.console.say(text);
    }
}

impl Person for AtConsole<'_> {
    fn found(&self, name: &str, site: &str, goes_to: &str) {
        self.say(&format!("Site: {name} ({site})"));
        self.say(&format!("What you let this PC send goes to: {goes_to}"));
    }

    fn about_to_open(&self, code: &str) {
        self.say(&format!("Check code: {code}"));
        self.say(
            "Your browser shows a page of the site. Approve there only if it shows this code.",
        );
    }

    fn check_code(&self, _code: &str, _goes_to: &str, address: &str, opened: bool) {
        if !opened {
            self.say("The browser could not be opened. Open this address on this PC:");
            self.say(address);
        }
    }

    fn may_type(&self) {
        self.say("Approve on the page, or paste the code the page shows:");
    }

    fn typed(&self) -> Option<String> {
        if self.closed.get() {
            self.outside.clock.wait(LOOK);
            return None;
        }
        match self.outside.console.hear(LOOK) {
            Heard::Line(line) => return Some(line),
            Heard::Nothing => {}
            Heard::Closed => self.closed.set(true),
        }
        None
    }

    fn not_a_code(&self) {
        self.say("That is not a code. It has 16 letters and digits.");
    }

    fn says_yes(&self, account: &str, site: &str) -> Option<bool> {
        let Outside { console, clock, .. } = *self.outside;
        forget_typed(console);
        self.say(&format!(
            "This PC will send your characters to the account {account} at {site}. Start? (yes/no)"
        ));
        let started = clock.running();
        loop {
            let left = ANSWER.saturating_sub(clock.running().saturating_sub(started));
            if left.is_zero() {
                return None;
            }
            match console.hear(left) {
                Heard::Line(line) => match line.trim().to_ascii_lowercase().as_str() {
                    "yes" | "y" => return Some(true),
                    "no" | "n" => return Some(false),
                    _ => self.say("Please type yes or no."),
                },
                Heard::Nothing => {}
                Heard::Closed => return None,
            }
        }
    }

    fn finishing(&self, waits_for_browser: bool) {
        if waits_for_browser {
            self.say("Waiting for your browser. Sign in there if the page asks for it.");
        }
    }

    /// Ctrl+C ends the whole program there.
    fn cancelled(&self) -> bool {
        false
    }

    fn not_told(&self) {
        self.say(NOT_TOLD);
    }
}

/// Links this PC to an account at `site`. It takes no lock and ends no app: `held` shows that
/// this program is the one that runs. `outside.stop` ends it as a cancel does, also after the
/// yes, and what has to be taken back then still reaches the site.
///
/// Whatever it comes to, no key and no half link is left on this PC. It waits for the site, the
/// browser and the person, up to some minutes each.
pub fn link_with(
    outside: &Outside,
    home: &Home,
    _held: &Held,
    person: &dyn Person,
    site: &Site,
    label: &str,
) -> Result<(), NotLinked> {
    try_link(outside, home, person, site, label)
}

/// What came of [`unlink_held`]. On this PC nothing is sent for the link any more, either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unlinked {
    /// Whether the site knows of it.
    pub told: bool,
    /// What of the link could not be removed from this PC.
    pub left: Option<StateError>,
}

impl Unlinked {
    /// Nothing was there to unlink, or nothing is left of it.
    const CLEAN: Unlinked = Unlinked {
        told: true,
        left: None,
    };

    /// Keeps the first thing that could not be removed.
    fn note(&mut self, removal: Result<(), StateError>) {
        self.left = self.left.or(removal.err());
    }
}

/// Unlinks this PC, without a lock of its own: see [`link_with`]. First the link is gone here,
/// so nothing is sent for it from that moment on. Then the site is told, which can take a
/// minute, and then the key is deleted, whatever the site said. It is no error when there is no
/// link.
pub fn unlink_held(outside: &Outside, home: &Home, _held: &Held) -> Unlinked {
    match cut(home, None) {
        Ok(Some(cut)) => cut.finish(outside, home),
        Ok(None) => {
            // An earlier unlinking may have left some behind.
            let mut came = Unlinked::CLEAN;
            came.note(home.remove_sent());
            came
        }
        Err(error) => Unlinked {
            told: false,
            left: Some(error),
        },
    }
}

/// A link that is gone from this PC, and whose site and key still know of it.
pub(crate) struct Cut {
    link: Link,
    /// How the site is told. Nothing, where the site ended the link itself.
    ways: &'static [&'static str],
    /// Why `link.json` is still there, if it is.
    left: Option<StateError>,
}

/// Takes the link away from this PC, which waits for nobody but the lock of one file. With
/// `key_id` only the link of that key. `None` when there is none.
///
/// The name of its key is kept until [`Cut::finish`] has deleted it: when the program is ended
/// before that, [`delete_unfinished`] does the rest at the next start.
pub(crate) fn cut(home: &Home, key_id: Option<&str>) -> Result<Option<Cut>, StateError> {
    let link = home.link()?;
    let Some(link) = link.filter(|link| key_id.is_none_or(|key_id| link.key_id == key_id)) else {
        return Ok(None);
    };
    // Where the last answer cannot be read, nobody knows that the site ended it.
    let end = home.last(&link.key_id).ok().as_ref().and_then(End::kept);
    let ways: &[&str] = match end {
        Some(End::Unlinked) => &[],
        Some(End::NotConfirmed) => &["/v1/link/undo"],
        _ => &["/v1/unlink"],
    };
    // Neither is a reason to go on sending.
    let named = home.name_known_key(&link.key_name, &link.site, &link.upload);
    let skips = home.keep_skips(&link.skip);
    let left = home.remove_link().and(named).and(skips).err();
    Ok(Some(Cut { link, ways, left }))
}

impl Cut {
    /// The site that the link was made with.
    pub(crate) fn site(&self) -> &Site {
        &self.link.site
    }

    /// Tells the site, and deletes the key and the bodies that were sent.
    pub(crate) fn finish(self, outside: &Outside, home: &Home) -> Unlinked {
        let Cut { link, ways, left } = self;
        let mut came = Unlinked { told: true, left };
        if !ways.is_empty() {
            let mut number = link.number;
            came.told = tell(
                outside,
                &link.key_name,
                &link.upload,
                ways,
                &mut |clock_ms| {
                    number = proto::next_number(number, clock_ms);
                    Ok(number)
                },
            );
        }
        // What was in the way a moment ago may be gone.
        if matches!(home.link(), Ok(Some(there)) if there.key_id == link.key_id) {
            came.note(home.remove_link());
        }
        if outside.keys.delete(&link.key_name).is_ok() {
            came.note(home.forget_new_key());
        } else {
            // Its name is kept, and it is tried again.
            came.note(Err(StateError {
                name: KEY,
                trouble: Trouble::Remove,
                code: 0,
            }));
        }
        came.note(home.remove_sent());
        came
    }
}

/// How an error names the key of a link. That is no file.
const KEY: &str = "the key of the link";

/// Links this PC to an account at `site`, with the person at the console.
/// Everything that happens is said there, a failure as well.
///
/// `label` is what the site will call this PC, as
/// [`crate::proto::label_clean`] gives it.
pub fn link(outside: &Outside, home: &Home, site: &Site, label: &str) -> Result<(), NotLinked> {
    let person = AtConsole {
        outside,
        closed: Cell::new(false),
    };
    let done = try_link(outside, home, &person, site, label);
    match &done {
        Ok(()) => {
            outside.console.say("This PC is linked.");
            if let Ok(Some(link)) = home.link() {
                let last = home.last(&link.key_id);
                if let Some(end) = last.ok().as_ref().and_then(End::kept) {
                    outside.console.say(&end.to_string());
                }
            }
        }
        Err(why) => outside.console.say(&why.to_string()),
    }
    done
}

/// What the site said of itself.
struct Found {
    name: String,
    door: Door,
}

/// Asks the site for its name and its upload door.
fn discover(outside: &Outside, site: &Site) -> Result<Found, NotLinked> {
    let address = site
        .at("/.well-known/ccomem.json")
        .map_err(|_| NotLinked::NotASite)?;
    let headers = [("Accept", "application/json")];
    let answer = outside.web.send("GET", &address, &headers, b"");
    let (status, body) = match answer {
        Err(WebError::TooLarge) => return Err(NotLinked::NotASite),
        other => other.map_err(NotLinked::NoSite)?,
    };
    let said = match proto::discovery(&body) {
        Ok(said) if status == 200 => said,
        _ => return Err(NotLinked::NotASite),
    };
    Ok(Found {
        name: proto::shown(&said.name),
        door: upload_address(&said.upload, site).map_err(NotLinked::Upload)?,
    })
}

/// 16 random bytes.
fn sixteen(outside: &Outside) -> Result<[u8; 16], Error> {
    let mut bytes = [0u8; 16];
    outside.random.fill(&mut bytes)?;
    Ok(bytes)
}

/// 16 random bytes in the form that an address holds.
fn sixteen_text(outside: &Outside) -> Result<String, Error> {
    Ok(proto::b64u_encode(&sixteen(outside)?))
}

/// Whether the link is given up. Nobody asks this once the person said yes.
fn given_up(outside: &Outside, person: &dyn Person) -> bool {
    person.cancelled() || outside.stop.asked()
}

/// Goes on only while nobody gave the link up.
fn go_on(outside: &Outside, person: &dyn Person) -> Result<(), NotLinked> {
    match given_up(outside, person) {
        true => Err(NotLinked::Cancelled),
        false => Ok(()),
    }
}

fn try_link(
    outside: &Outside,
    home: &Home,
    person: &dyn Person,
    site: &Site,
    label: &str,
) -> Result<(), NotLinked> {
    if home.link()?.is_some() {
        return Err(NotLinked::Already);
    }
    go_on(outside, person)?;
    let found = discover(outside, site);
    // A request that a cancel broke off failed for no other reason.
    go_on(outside, person)?;
    let found = found?;
    let goes_to = found.door.to_string();
    person.found(&found.name, &site.to_string(), &goes_to);
    // A name of its own for every attempt, so that two never meet in the key store.
    let mut random = [0u8; 4];
    outside.random.fill(&mut random)?;
    let key_name = format!("{KEY_NAME_START}{:08x}", u32::from_be_bytes(random));
    // The name is kept first, so that the key is found again when the
    // program is ended in the middle.
    home.name_new_key(&key_name)?;
    let key = match outside.keys.create(&key_name) {
        Ok(key) => key,
        Err(error) => {
            forget_new_key(outside, home);
            return Err(error.into());
        }
    };
    let attempt = Attempt {
        outside,
        home,
        person,
        site,
        label,
        found: &found,
        key_name: &key_name,
        key: &*key,
        known: Cell::new(Known::No),
    };
    let done = attempt.run();
    drop(key);
    match done {
        Ok(()) => forget_new_key(outside, home),
        Err(_) => delete_new_key(outside, home, &key_name),
    }
    done
}

/// Deletes a key that no link came of, and then forgets its name. A key that
/// cannot be deleted keeps its place in the file, so that it is tried again.
fn delete_new_key(outside: &Outside, home: &Home, key_name: &str) {
    match outside.keys.delete(key_name) {
        Ok(_) => forget_new_key(outside, home),
        Err(error) => outside.console.say(&format!(
            "The new key {key_name} could not be deleted from Windows' key store: {error}. \
             It is tried again the next time."
        )),
    }
}

fn forget_new_key(outside: &Outside, home: &Home) {
    if let Err(error) = home.forget_new_key() {
        outside.console.say(&format!("{error}."));
    }
}

/// Deletes the key of an attempt to link that was broken off, or of a link that was being ended:
/// the program was ended, or the PC went off. Where the site may take that key for a link, it is
/// told first, once. Only one who holds [`Home::keep_apps_out`] may call this, for the attempt
/// of another program may still be going on.
pub(crate) fn delete_unfinished(outside: &Outside, home: &Home) {
    let key_name = match home.new_key() {
        Ok(Some(key_name)) => key_name,
        Ok(None) => return,
        Err(error) => return outside.console.say(&format!("{error}.")),
    };
    match home.link() {
        Ok(Some(link)) if link.key_name == key_name => forget_new_key(outside, home),
        Ok(_) => {
            if let Some(door) = home.new_key_door() {
                let mut number = 0;
                let mut next = |clock_ms: u64| {
                    number = proto::next_number(number, clock_ms);
                    Ok(number)
                };
                let ways = ["/v1/link/undo", "/v1/unlink"];
                if !tell(outside, &key_name, &door, &ways, &mut next) {
                    outside.console.say(NOT_TOLD);
                }
            }
            delete_new_key(outside, home, &key_name);
        }
        // Nobody knows whether the link needs this key.
        Err(_) => {}
    }
}

/// One attempt to link, from the new key on.
struct Attempt<'a> {
    outside: &'a Outside<'a>,
    home: &'a Home,
    person: &'a dyn Person,
    site: &'a Site,
    label: &'a str,
    found: &'a Found,
    key_name: &'a str,
    key: &'a dyn PcKey,
    known: Cell<Known>,
}

/// What the site may know of a link that is being made, also where its answer never came.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Known {
    /// Nothing that would have to be taken back.
    No,
    /// The key. Without a yes the site forgets it after some minutes by itself.
    Key,
    /// The person's yes. That made it a link, which is ended in another way.
    Yes,
}

/// Whether a request that came to no answer may have reached the site.
fn may_have_come(error: &DoorError) -> bool {
    match error {
        DoorError::Web(WebError::Failed { step, .. }) => !matches!(
            step,
            Step::Prepare | Step::Resolve | Step::Connect | Step::Secure
        ),
        DoorError::Web(WebError::TooLarge | WebError::Stopped) => true,
        DoorError::Web(WebError::NotSent) => false,
        DoorError::Path(_) | DoorError::Windows(_) | DoorError::Number(_) => false,
    }
}

impl Attempt<'_> {
    fn say(&self, text: &str) {
        self.outside.console.say(text);
    }

    fn go_on(&self) -> Result<(), NotLinked> {
        go_on(self.outside, self.person)
    }

    fn run(&self) -> Result<(), NotLinked> {
        let Outside { web, clock, .. } = *self.outside;
        let signed = SignedDoor::new(web, clock, &self.found.door, self.key)?;
        // The last number of this key. There is no file to keep it in yet,
        // and an attempt that ends here leaves no key that would need it.
        let mut number = 0;
        let mut next = |clock_ms: u64| {
            number = proto::next_number(number, clock_ms);
            Ok(number)
        };
        let done = self.steps(&signed, &mut next);
        let (account, standing) = match done {
            Ok(done) => done,
            Err(why) => {
                let ways: &[&str] = match self.known.get() {
                    Known::No => &[],
                    Known::Key => &["/v1/link/undo"],
                    // Nobody knows whether the yes got through.
                    Known::Yes => &["/v1/link/undo", "/v1/unlink"],
                };
                self.take_back(ways, &mut next);
                return Err(why);
            }
        };
        let link = Link {
            site: self.site.clone(),
            site_name: self.found.name.clone(),
            upload: self.found.door.clone(),
            key_name: self.key_name.to_owned(),
            key_id: signed.key_id().to_owned(),
            account,
            number,
            resend: standing.resend.clone(),
            // No character was sent yet, so what the answer says to skip does not count.
            skip: Vec::new(),
            allowed: Vec::new(),
            refused: Vec::new(),
            sightings: gate::shares(self.home, self.site),
            linked_at: Some(seconds(self.outside)),
            // Each link starts with the question for every character.
            send_new: false,
            met: Vec::new(),
            other: Default::default(),
        };
        if let Err(error) = self.home.save_link(&link) {
            let mut next = |clock_ms: u64| Ok(proto::next_number(number, clock_ms));
            self.take_back(&["/v1/unlink"], &mut next);
            return Err(error.into());
        }
        // The answer to the yes is the first set of standing instructions.
        let mut last = Last {
            key_id: link.key_id,
            ..Last::default()
        };
        last.told(&standing);
        if let Err(error) = self.home.save_last(&last) {
            self.say(&format!("{error}."));
        }
        Ok(())
    }

    /// From the page in the browser to the site's answer to the yes: the account's name, and
    /// the first standing instructions. An error leaves in `known` what has to be taken back.
    fn steps(
        &self,
        signed: &SignedDoor,
        next: &mut NextNumber,
    ) -> Result<(String, Standing), NotLinked> {
        let back = sixteen(self.outside)?;
        let (code, listener) = self.approval(signed.key_id())?;
        let account = self
            .go_on()
            .and_then(|()| self.redeem(signed, &code, &back, next))
            .and_then(|account| self.go_on().map(|()| account));
        let account = match account {
            Ok(account) => account,
            Err(why) => {
                // The browser still waits for an answer, and gets one before the site is told.
                if let Some(listener) = listener {
                    listener.answer(Answer::Failed);
                }
                // A request that a cancel broke off failed for no other reason.
                return Err(self.go_on().err().unwrap_or(why));
            }
        };
        self.way_back(signed.key_id(), &back, listener)?;
        self.go_on()?;
        self.question(&account)?;
        let standing = self.confirm(signed, next)?;
        Ok((account, standing))
    }

    /// Sends the person to the site, and waits for the code of their
    /// approval. The listener comes along when it holds the browser's
    /// request open, and does not when the code was typed in.
    fn approval(&self, key_id: &str) -> Result<(String, Option<Listener>), NotLinked> {
        let (state, path) = (sixteen_text(self.outside)?, sixteen_text(self.outside)?);
        let listener =
            Listener::start(&path, &state, Limits::default()).map_err(|_| NotLinked::NoListener)?;
        let check = proto::check_code(&sha256(proto::check_text(key_id, &state).as_bytes())?);
        let port = listener.port();
        let page = self.site.link_page(key_id, &state, port, &path, self.label);
        self.go_on()?;
        self.person.about_to_open(&check);
        let opened = self.outside.browser.open(&page).is_ok();
        let goes_to = self.found.door.to_string();
        self.person
            .check_code(&check, &goes_to, page.address(), opened);
        self.wait_for_code(listener, &page)
    }

    fn wait_for_code(
        &self,
        listener: Listener,
        page: &Page,
    ) -> Result<(String, Option<Listener>), NotLinked> {
        let clock = self.outside.clock;
        let started = clock.running();
        let (mut requests, mut quiet_since) = (0, started);
        // Whether a code may be typed.
        let mut offered = false;
        loop {
            if let Err(why) = self.go_on() {
                // The browser may have come a moment ago, and waits.
                if listener.code().is_some() {
                    listener.answer(Answer::Failed);
                }
                return Err(why);
            }
            if let Some(code) = listener.code() {
                return Ok((code.to_owned(), Some(listener)));
            }
            let now = clock.running();
            if now.saturating_sub(started) >= HAND_OVER {
                return Err(NotLinked::NoCode);
            }
            if listener.requests() != requests {
                (requests, quiet_since) = (listener.requests(), now);
            }
            if !offered && now.saturating_sub(quiet_since) >= QUIET {
                offered = true;
                self.person.may_type();
            }
            if self.person.open_again() {
                // Where it does not open, the person sees that, and the address is there.
                let _may_not_open = self.outside.browser.open(page);
            }
            if !offered {
                clock.wait(LOOK);
                continue;
            }
            match self.person.typed() {
                Some(line) if !line.trim().is_empty() => match proto::code_normal(&line) {
                    Some(code) => return Ok((code, None)),
                    None => self.person.not_a_code(),
                },
                _ => {}
            }
        }
    }

    /// Redeems the code (PROTOCOL 3.7). Gives the account's name, fit to be
    /// shown.
    fn redeem(
        &self,
        signed: &SignedDoor,
        code: &str,
        back: &[u8; 16],
        next: &mut NextNumber,
    ) -> Result<String, NotLinked> {
        let public = self.key.public();
        let version = crate::version();
        let body = proto::link_body(code, &public, self.label, version, &sha256(back)?);
        let answer = signed.post("/v1/link", &body, next);
        if answer.as_ref().err().is_some_and(may_have_come) {
            self.known.set(Known::Key);
        }
        let (status, answer) = answer?;
        if status != 200 {
            return Err(refused(status, &answer));
        }
        let account = proto::waiting_account(&answer).map_err(|_| NotLinked::NotUnderstood)?;
        // From here on the site knows this key, and is told when nothing comes of it.
        self.known.set(Known::Key);
        Ok(proto::shown(&account))
    }

    /// Sends the browser back to the site (PROTOCOL 3.8): as the answer to
    /// the request it still waits for, or else by opening the page.
    fn way_back(
        &self,
        key_id: &str,
        back: &[u8; 16],
        listener: Option<Listener>,
    ) -> Result<(), NotLinked> {
        let page = self.site.back_page(key_id, &proto::b64u_encode(back));
        let sent = listener.is_some_and(|listener| listener.answer(Answer::GoTo(page.clone())));
        if !sent && self.outside.browser.open(&page).is_err() {
            // The address holds the value that nobody is to see, so it is not shown.
            return Err(NotLinked::NoBrowser);
        }
        Ok(())
    }

    /// Asks the person for their yes (PROTOCOL 3.9).
    fn question(&self, account: &str) -> Result<(), NotLinked> {
        match self.person.says_yes(account, &self.found.name) {
            Some(true) => Ok(()),
            Some(false) => Err(NotLinked::No),
            None => Err(self.go_on().err().unwrap_or(NotLinked::NoAnswer)),
        }
    }

    /// Tells the site the person's yes, again and again while it has not
    /// seen the browser come back, gives no answer, or cannot take anything
    /// now. A site that has taken the yes already answers it as it did before.
    ///
    /// A cancel comes too late here. Only the end of the whole program breaks it off.
    fn confirm(&self, signed: &SignedDoor, next: &mut NextNumber) -> Result<Standing, NotLinked> {
        // Another attempt may have linked this PC while this one waited.
        if self.home.link()?.is_some() {
            return Err(NotLinked::Already);
        }
        let clock = self.outside.clock;
        let started = clock.running();
        let stopped = || self.outside.stop.asked();
        // When the power goes off after this, the next start tells the site. Without that note
        // the key is deleted all the same.
        let _it_is_only_for_then =
            self.home
                .name_known_key(self.key_name, self.site, &self.found.door);
        let mut told = false;
        self.person.finishing(false);
        loop {
            if stopped() {
                return Err(NotLinked::Cancelled);
            }
            let (pause, why) = match signed.post("/v1/link/confirm", b"{}", next) {
                Ok((200, answer)) => {
                    return match proto::standing(&answer) {
                        Ok(standing) if standing.linked => Ok(standing),
                        _ => {
                            self.known.set(Known::Yes);
                            Err(NotLinked::NotUnderstood)
                        }
                    };
                }
                Ok((503, _)) => (LATER, NotLinked::Refused(Refusal::TryLater)),
                Ok((status, answer)) => match refused(status, &answer) {
                    NotLinked::Refused(Refusal::NotSeen) => (SEEN_AGAIN, NotLinked::NotSeen),
                    NotLinked::Refused(Refusal::UnknownKey) => return Err(NotLinked::EndedThere),
                    other => return Err(other),
                },
                Err(error) => {
                    if may_have_come(&error) {
                        self.known.set(Known::Yes);
                    }
                    match error {
                        DoorError::Web(WebError::Failed { .. }) => {
                            (SEEN_AGAIN, NotLinked::Door(error))
                        }
                        // The loop ends at its beginning.
                        DoorError::Web(WebError::Stopped) if stopped() => continue,
                        _ => return Err(error.into()),
                    }
                }
            };
            if clock.running().saturating_sub(started) >= SEEN {
                return Err(why);
            }
            if !told && why == NotLinked::NotSeen {
                told = true;
                self.person.finishing(true);
            }
            let paused = clock.running();
            while !stopped() && clock.running().saturating_sub(paused) < pause {
                clock.wait(LOOK);
            }
        }
    }

    /// Tells the site to forget the key, in the first of these ways that it
    /// takes, and the person when it took none. It knows of no wish to stop, for it is what
    /// such a wish leads to.
    fn take_back(&self, ways: &[&str], next: &mut NextNumber) {
        if ways.is_empty() {
            return;
        }
        self.person.taking_back();
        let web = ToTheEnd(self.outside.web);
        let signed = SignedDoor::new(&web, self.outside.clock, &self.found.door, self.key);
        if !signed.is_ok_and(|signed| forgotten(&signed, ways, next)) {
            self.person.not_told();
        }
    }
}

/// What is said when the site did not take the end of a link.
const NOT_TOLD: &str = "The site could not be told that this link is off. If it lists this PC, \
                        remove it there.";

/// Unlinks this PC (PROTOCOL 3.10), and says what happened and what stays.
///
/// The site is told first, for that takes the key. Then the key, `link.json`
/// and the bodies that were sent are deleted, whatever the site answered and
/// also when it cannot be reached. `true` when nothing of the link is left on
/// this PC.
pub fn unlink(outside: &Outside, home: &Home) -> bool {
    let say = |text: &str| outside.console.say(text);
    let link = match home.link() {
        Ok(link) => link,
        Err(error) => {
            say(&format!("{error}. Nothing was changed."));
            return false;
        }
    };
    let Some(mut link) = link else {
        say("This PC is not linked.");
        // An earlier unlinking may have left some behind.
        return removed(outside, home.remove_sent());
    };
    if tell_ended(outside, home, &mut link, "/v1/unlink") {
        say("The site has forgotten this PC.");
    } else {
        say("The site could not be told. If it still lists this PC, remove it there.");
    }
    let gone = forget(outside, home, &link);
    if gone {
        say("This PC is unlinked: its key and its copies of what it sent are deleted.");
    }
    say(&format!(
        "What was sent stays in the account {} at {} until you delete it there.",
        link.account, link.site_name
    ));
    gone
}

/// Deletes what this PC has of a link: its key, `link.json` and the bodies
/// that were sent. `true` when nothing of it is left.
///
/// The skip list stays, for the reader goes on keeping those characters away.
fn forget(outside: &Outside, home: &Home, link: &Link) -> bool {
    if let Err(error) = home.keep_skips(&link.skip) {
        outside.console.say(&format!("{error}."));
    }
    let key = removed(outside, outside.keys.delete(&link.key_name));
    let file = removed(outside, home.remove_link());
    let sent = removed(outside, home.remove_sent());
    key && file && sent
}

/// Whether this PC is linked, as far as it knows. A link that the site itself
/// has ended stands no more.
pub(crate) fn stands(home: &Home) -> Result<bool, StateError> {
    let Some(link) = home.link()? else {
        return Ok(false);
    };
    // Where the last answer cannot be read, nobody knows that the site ended it.
    let end = home.last(&link.key_id).ok().as_ref().and_then(End::kept);
    Ok(!end.is_some_and(End::said_by_site))
}

/// Deletes a link that the site itself has ended, and says so. Only one who
/// holds [`Home::keep_apps_out`] may call this. `false` when something of it
/// could not be deleted.
pub(crate) fn clear_ended(outside: &Outside, home: &Home) -> bool {
    match (stands(home), home.link()) {
        (Ok(false), Ok(Some(mut link))) => {
            // For a link that was never finished, the site may still hold the key.
            let last = home.last(&link.key_id).ok();
            if last.as_ref().and_then(End::kept) == Some(End::NotConfirmed)
                && !tell_ended(outside, home, &mut link, "/v1/link/undo")
            {
                outside.console.say(NOT_TOLD);
            }
            let gone = forget(outside, home, &link);
            if gone {
                outside.console.say(
                    "The site has ended the old link of this PC. Its key and the copies of what \
                     was sent are deleted here.",
                );
            }
            gone
        }
        _ => true,
    }
}

/// Whether something was removed. Says so when it was not.
fn removed<T, E: fmt::Display>(outside: &Outside, removal: Result<T, E>) -> bool {
    if let Err(error) = &removal {
        outside
            .console
            .say(&format!("Not everything was removed: {error}."));
    }
    removal.is_ok()
}

/// Asks the site at `path` to forget this PC's key. Whether it knows the key no more.
fn tell_ended(outside: &Outside, home: &Home, link: &mut Link, path: &'static str) -> bool {
    let (key_name, door) = (link.key_name.clone(), link.upload.clone());
    let mut next = |clock_ms: u64| home.next_number(link, clock_ms);
    tell(outside, &key_name, &door, &[path], &mut next)
}

/// The same with the key of this name.
fn tell(
    outside: &Outside,
    key_name: &str,
    door: &Door,
    ways: &[&str],
    next: &mut NextNumber,
) -> bool {
    let Ok(Some(key)) = outside.keys.open(key_name) else {
        return false;
    };
    SignedDoor::new(outside.web, outside.clock, door, &*key)
        .is_ok_and(|signed| forgotten(&signed, ways, next))
}

/// Has the site forget a key in the first of these ways that it takes. `true` when it knows the
/// key no more, also when it never did.
fn forgotten(signed: &SignedDoor, ways: &[&str], next: &mut NextNumber) -> bool {
    ways.iter()
        .any(|path| match signed.post(path, b"{}", next) {
            Ok((200, body)) => proto::done(&body),
            Ok((status, body)) => proto::refusal(status, &body) == Ok(Refusal::UnknownKey),
            Err(_) => false,
        })
}
