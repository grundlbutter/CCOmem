//! Linking this PC to an account on a site, and unlinking it (PROTOCOL 3).
//!
//! The order of things is what makes a link safe, so it is all in one place
//! here: nothing is asked of the person before the browser was sent back to
//! the site, nothing but the requests of a link is sent before their yes,
//! and a link that is not finished leaves no key and no file behind.

use crate::address::{upload_address, AddressError, Door, Site};
use crate::door::{DoorError, NextNumber, SignedDoor};
use crate::gate;
use crate::kept::Last;
use crate::listener::{Answer, Limits, Listener};
use crate::outside::{forget_typed, Heard, Outside, PcKey};
use crate::proto::{self, Refusal, Standing};
use crate::send::{seconds, End};
use crate::state::{Held, Home, Link, StateError, KEY_NAME_START};
use crate::web::WebError;
use ccomem_win_user::{sha256, Error};
use std::cell::Cell;
use std::fmt;
use std::time::Duration;

/// How long the hand-over from the browser is waited for.
const HAND_OVER: Duration = Duration::from_secs(5 * 60);

/// How long nothing must reach the listener before a code may be pasted.
const QUIET: Duration = Duration::from_secs(60);

/// How long one look for the hand-over or for a typed line takes.
const LOOK: Duration = Duration::from_millis(200);

/// How long the person has to answer the question.
const ANSWER: Duration = Duration::from_secs(10 * 60);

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
            NotLinked::No => f.write_str("you said no."),
            NotLinked::Cancelled => f.write_str("you cancelled it."),
            NotLinked::NoAnswer => f.write_str("there was no answer to the question."),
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
pub trait Person: Sync {
    /// The code to compare with the one on the page, and where uploads will go. `opened` says
    /// whether the browser opened the page at this address.
    fn check_code(&self, code: &str, goes_to: &str, address: &str, opened: bool);
    /// Nothing came back from the browser for a while: the page's code may be typed now.
    fn may_type(&self);
    /// What was typed since the last look, if anything was.
    fn typed(&self) -> Option<String>;
    /// What was typed is no code.
    fn not_a_code(&self);
    /// The last question, before anything is sent for this account. `None` when no answer came
    /// in the time there is, and when they cancelled.
    fn says_yes(&self, account: &str, site: &str) -> Option<bool>;
    /// They said yes, and the link is being finished. `waits_for_browser` says whether the site
    /// still waits for the browser to come back.
    fn finishing(&self, waits_for_browser: bool);
    /// Whether they cancelled. It is asked for in every wait before their yes.
    fn cancelled(&self) -> bool;
}

/// Links this PC to an account at `site`. It takes no lock and ends no app: `held` shows that
/// this program is the one that runs. `outside.stop` ends it as a cancel does, and the undo then
/// still reaches the site.
///
/// It is not there yet, and nothing calls it. Package C puts the real one in its place.
pub fn link_with(
    outside: &Outside,
    home: &Home,
    held: &Held,
    person: &dyn Person,
    site: &Site,
    label: &str,
) -> Result<(), NotLinked> {
    let _package_c = (outside, home, held, person, site, label);
    Err(NotLinked::Cancelled)
}

/// What came of [`unlink_held`]. On this PC nothing is sent for the link any more, either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unlinked {
    /// Whether the site knows of it.
    pub told: bool,
    /// What of the link could not be removed from this PC.
    pub left: Option<StateError>,
}

/// Unlinks this PC, without a lock of its own: see [`link_with`].
///
/// It is not there yet, and nothing calls it. Package C puts the real one in its place.
pub fn unlink_held(outside: &Outside, home: &Home, held: &Held) -> Unlinked {
    let _package_c = (outside, home, held);
    Unlinked {
        told: false,
        left: Some(StateError {
            name: "link.json",
            trouble: crate::state::Trouble::Remove,
            code: 0,
        }),
    }
}

/// Links this PC to an account at `site`, with the person at the console.
/// Everything that happens is said there, a failure as well.
///
/// `label` is what the site will call this PC, as
/// [`crate::proto::label_clean`] gives it.
pub fn link(outside: &Outside, home: &Home, site: &Site, label: &str) -> Result<(), NotLinked> {
    let done = try_link(outside, home, site, label);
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

fn try_link(outside: &Outside, home: &Home, site: &Site, label: &str) -> Result<(), NotLinked> {
    if home.link()?.is_some() {
        return Err(NotLinked::Already);
    }
    let found = discover(outside, site)?;
    let say = |text: String| outside.console.say(&text);
    say(format!("Site: {} ({site})", found.name));
    say(format!("What you let this PC send goes to: {}", found.door));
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
        site,
        label,
        found: &found,
        key_name: &key_name,
        key: &*key,
        unanswered: Cell::new(false),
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

/// Deletes the key of an attempt to link that was broken off: the program was
/// ended, or the PC went off. Only one who holds [`Home::keep_apps_out`] may call
/// this, for the attempt of another program may still be going on.
pub(crate) fn delete_unfinished(outside: &Outside, home: &Home) {
    let key_name = match home.new_key() {
        Ok(Some(key_name)) => key_name,
        Ok(None) => return,
        Err(error) => return outside.console.say(&format!("{error}.")),
    };
    match home.link() {
        Ok(Some(link)) if link.key_name == key_name => forget_new_key(outside, home),
        Ok(_) => delete_new_key(outside, home, &key_name),
        // Nobody knows whether the link needs this key.
        Err(_) => {}
    }
}

/// One attempt to link, from the new key on.
struct Attempt<'a> {
    outside: &'a Outside<'a>,
    home: &'a Home,
    site: &'a Site,
    label: &'a str,
    found: &'a Found,
    key_name: &'a str,
    key: &'a dyn PcKey,
    /// Whether the site may know of the person's yes although its answer
    /// never came.
    unanswered: Cell<bool>,
}

impl Attempt<'_> {
    fn say(&self, text: &str) {
        self.outside.console.say(text);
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
        let back = sixteen(self.outside)?;
        let (code, listener) = self.approval(signed.key_id())?;
        let account = match self.redeem(&signed, &code, &back, &mut next) {
            Ok(account) => account,
            Err(why) => {
                if let Some(listener) = listener {
                    listener.answer(Answer::Failed);
                }
                return Err(why);
            }
        };
        // From here on the site knows this key, and has to be told when nothing comes of it.
        let standing = self
            .way_back(signed.key_id(), &back, listener)
            .and_then(|()| self.question(&account))
            .and_then(|()| self.confirm(&signed, &mut next));
        let standing = match standing {
            Ok(standing) => standing,
            Err(why) => {
                // A yes that got through made it a link, which is ended in another way.
                let ways: &[&str] = match self.unanswered.get() {
                    true => &["/v1/link/undo", "/v1/unlink"],
                    false => &["/v1/link/undo"],
                };
                self.take_back(&signed, ways, &mut next);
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
            self.take_back(&signed, &["/v1/unlink"], &mut next);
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
        self.say(&format!("Check code: {check}"));
        self.say(
            "Your browser shows a page of the site. Approve there only if it shows this code.",
        );
        if self.outside.browser.open(&page).is_err() {
            self.say("The browser could not be opened. Open this address on this PC:");
            self.say(page.address());
        }
        self.wait_for_code(listener)
    }

    fn wait_for_code(&self, listener: Listener) -> Result<(String, Option<Listener>), NotLinked> {
        let clock = self.outside.clock;
        let started = clock.running();
        let (mut requests, mut quiet_since) = (0, started);
        // Whether a code may be pasted, and whether anybody can.
        let (mut offered, mut closed) = (false, false);
        loop {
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
                self.say("Approve on the page, or paste the code the page shows:");
            }
            if !offered || closed {
                clock.wait(LOOK);
                continue;
            }
            match self.outside.console.hear(LOOK) {
                Heard::Line(line) if line.trim().is_empty() => {}
                Heard::Line(line) => match proto::code_normal(&line) {
                    Some(code) => return Ok((code, None)),
                    None => self.say("That is not a code. It has 16 letters and digits."),
                },
                Heard::Nothing => {}
                Heard::Closed => closed = true,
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
        let (status, answer) = signed.post("/v1/link", &body, next)?;
        if status != 200 {
            return Err(refused(status, &answer));
        }
        let account = proto::waiting_account(&answer).map_err(|_| NotLinked::NotUnderstood)?;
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
        let Outside { console, clock, .. } = *self.outside;
        forget_typed(console);
        self.say(&format!(
            "This PC will send your characters to the account {account} at {}. Start? (yes/no)",
            self.found.name
        ));
        let started = clock.running();
        loop {
            let left = ANSWER.saturating_sub(clock.running().saturating_sub(started));
            if left.is_zero() {
                return Err(NotLinked::NoAnswer);
            }
            match console.hear(left) {
                Heard::Line(line) => match line.trim().to_ascii_lowercase().as_str() {
                    "yes" | "y" => return Ok(()),
                    "no" | "n" => return Err(NotLinked::No),
                    _ => self.say("Please type yes or no."),
                },
                Heard::Nothing => {}
                Heard::Closed => return Err(NotLinked::NoAnswer),
            }
        }
    }

    /// Tells the site the person's yes, again and again while it has not
    /// seen the browser come back, gives no answer, or cannot take anything
    /// now. A site that has taken the yes already answers it as it did before.
    fn confirm(&self, signed: &SignedDoor, next: &mut NextNumber) -> Result<Standing, NotLinked> {
        // Another attempt may have linked this PC while this one waited.
        if self.home.link()?.is_some() {
            return Err(NotLinked::Already);
        }
        let clock = self.outside.clock;
        let started = clock.running();
        let mut told = false;
        loop {
            let (pause, why) = match signed.post("/v1/link/confirm", b"{}", next) {
                Ok((200, answer)) => {
                    return match proto::standing(&answer) {
                        Ok(standing) if standing.linked => Ok(standing),
                        _ => Err(NotLinked::NotUnderstood),
                    };
                }
                Ok((503, _)) => (LATER, NotLinked::Refused(Refusal::TryLater)),
                Ok((status, answer)) => match refused(status, &answer) {
                    NotLinked::Refused(Refusal::NotSeen) => (SEEN_AGAIN, NotLinked::NotSeen),
                    other => return Err(other),
                },
                Err(error @ DoorError::Web(WebError::Failed { .. })) => {
                    self.unanswered.set(true);
                    (SEEN_AGAIN, NotLinked::Door(error))
                }
                Err(error) => return Err(error.into()),
            };
            if clock.running().saturating_sub(started) >= SEEN {
                return Err(why);
            }
            if !told && why == NotLinked::NotSeen {
                told = true;
                self.say("Waiting for your browser. Sign in there if the page asks for it.");
            }
            clock.wait(pause);
        }
    }

    /// Tells the site to forget the key, in the first of these ways that it
    /// takes, and the person when it took none.
    fn take_back(&self, signed: &SignedDoor, ways: &[&str], next: &mut NextNumber) {
        let taken = ways.iter().any(|path| {
            let answer = signed.post(path, b"{}", next);
            matches!(answer, Ok((200, body)) if proto::done(&body))
        });
        if !taken {
            self.say(NOT_TOLD);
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
fn tell_ended(outside: &Outside, home: &Home, link: &mut Link, path: &str) -> bool {
    let Ok(Some(key)) = outside.keys.open(&link.key_name) else {
        return false;
    };
    let door = link.upload.clone();
    let Ok(signed) = SignedDoor::new(outside.web, outside.clock, &door, &*key) else {
        return false;
    };
    let mut next = |clock_ms: u64| home.next_number(link, clock_ms);
    match signed.post(path, b"{}", &mut next) {
        Ok((200, body)) => proto::done(&body),
        Ok((status, body)) => proto::refusal(status, &body) == Ok(Refusal::UnknownKey),
        Err(_) => false,
    }
}
