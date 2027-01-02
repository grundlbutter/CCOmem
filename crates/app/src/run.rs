//! `ccomem run`: reads and sends until the person ends it.

use crate::door::SignedDoor;
use crate::ensure::{self, NoReader};
use crate::gate;
use crate::home_assistant::{self, Messages, Tried};
use crate::looking::{looked_at, Nobody};
use crate::outside::{Outside, PcKey};
use crate::proto;
use crate::reader::{Book, Character, Counts, Reader, ReaderError};
use crate::send::{seconds, End, Known, Sender};
use crate::show::waiting_text;
use crate::shown::{Facts, GameReader, LinkEnd, Seen};
use crate::startstop::{BUSY, NOTHING_TO_DO, RUNS_ALREADY};
use crate::state::{App, Choice, Held, Home, Link, StateError};
use ccomem_win_user::{sha256, Error, PipeError, ServiceState};
use serde_json::Value;
use std::cell::Cell;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// How long the program waits before it looks for the reader again.
const AGAIN: Duration = Duration::from_secs(15);

/// How often the reader is asked whether something changed.
const LOOK: Duration = Duration::from_secs(10);

/// The longest the program goes without noticing that it should end.
const SLICE: Duration = Duration::from_millis(500);

/// No game client counts as sure when two answers this far apart say so: the reader looks at the
/// list of programs every 2 seconds.
const SURE: Duration = Duration::from_secs(3);

/// How long a game client that was found has until it counts as one that cannot be read.
const LOOKED_AT: Duration = Duration::from_secs(8);

/// How many seconds the site lets a time be ahead.
const AHEAD: u64 = 300;

const AWAY: ReaderError = ReaderError::Pipe(PipeError::Away);

/// Reads and sends until the person ends it, or until there is nobody left
/// to send to. `true` when the person ended it, and when another app of this
/// Windows account does it all already.
///
/// Whatever keeps it from starting is said, and goes into the log as a word.
pub fn run(outside: &Outside, home: &Home) -> bool {
    let not_started = |text: &str, word| {
        outside.console.say(text);
        home.note(seconds(outside), "not-started", word, 0);
        false
    };
    let file = |error: StateError| not_started(&format!("{error}."), error.name);
    match home.link() {
        Ok(None) if home_assistant::target(home).is_none() => {
            return not_started(NOTHING_TO_DO, "nothing-to-do");
        }
        Ok(_) => {}
        Err(error) => return file(error),
    }
    let held = match home.hold(App::Console) {
        Ok(Some(held)) => held,
        Ok(None) if home.running_app().is_none() => return not_started(BUSY, "busy"),
        Ok(None) => {
            not_started(RUNS_ALREADY, "runs-already");
            return true;
        }
        Err(error) => return file(error),
    };
    if let Err(error) = home.forget_end() {
        return file(error);
    }
    let note = |detail| home.note(seconds(outside), "run", detail, 0);
    let begun = Cell::new(false);
    let way = Way {
        may_ask: outside.console.attended(),
        trouble: &|text, word| _ = not_started(text, word),
        begun: &|| {
            begun.set(true);
            note("started");
        },
        tell: &|_| {},
    };
    match work(outside, home, &held, &way) {
        // That the link had ended before was said where it was found.
        Ok(Err(_)) if !begun.get() => false,
        Ok(end) => {
            note("ended");
            match end {
                Ok(()) => outside.console.say("Ended."),
                Err(end) => outside.console.say(&end.to_string()),
            }
            end.is_ok()
        }
        Err(CannotStart::NothingToDo) => not_started(NOTHING_TO_DO, "nothing-to-do"),
        // What kept it from starting was said where it was found.
        Err(_) => false,
    }
}

/// Why the loop did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CannotStart {
    /// A file of the program could not be used.
    File(StateError),
    /// The key of the link is not on this PC any more, or cannot be used.
    Key,
    /// There is no reader to ask.
    Reader(NoReader),
    /// This PC is not linked, and Home Assistant is off.
    NothingToDo,
}

/// How the loop ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// It was asked to.
    Asked,
    /// There is nobody left to send to, or the site wants nothing more.
    Ended(End),
    CannotStart(CannotStart),
}

/// Reads and sends until [`Outside::stop`] says so, or until there is nobody left to send to. It
/// takes no lock and looks at no wish of another command: `held` shows that the lock is there,
/// and whoever holds it does the rest. `tell` is given the facts after each look and after each
/// try to send, whether they changed or not. Without a yes to the notice it opens nothing.
pub fn run_held(outside: &Outside, home: &Home, held: &Held, tell: &dyn Fn(Facts)) -> Over {
    match home
        .site_in_use()
        .and_then(|site| Ok((home.store()?, site)))
    {
        Ok((store, site)) if gate::agreed(&store, &site) => {}
        Ok(_) => return Over::Ended(End::NotAgreed),
        Err(error) => return Over::CannotStart(CannotStart::File(error)),
    }
    // A link that the site ended is no trouble: the facts tell of it.
    let way = Way {
        may_ask: false,
        trouble: &|_, _| {},
        begun: &|| {},
        tell,
    };
    match work(outside, home, held, &way) {
        Ok(Ok(())) => Over::Asked,
        Ok(Err(end)) => Over::Ended(end),
        Err(why) => Over::CannotStart(why),
    }
}

/// What differs between a person who looks on and a program without a console.
struct Way<'a> {
    /// Whether Windows may ask the person for the reader.
    may_ask: bool,
    /// Hears what keeps the loop, or a part of it, from starting: the sentence, and the word
    /// for the log.
    trouble: &'a dyn Fn(&str, &'static str),
    /// Is called once it has begun.
    begun: &'a dyn Fn(),
    tell: &'a dyn Fn(Facts),
}

/// The loop itself, for either of the two. `_held` shows that this is the one app.
fn work(
    outside: &Outside,
    home: &Home,
    _held: &Held,
    way: &Way,
) -> Result<Result<(), End>, CannotStart> {
    let trouble = |text: String, word, why| {
        (way.trouble)(&text, word);
        why
    };
    let link = home
        .link()
        .map_err(|error| trouble(format!("{error}."), error.name, CannotStart::File(error)))?;
    let messages = home_assistant::target(home).is_some();
    if link.is_none() && !messages {
        return Err(CannotStart::NothingToDo);
    }
    let mut known = Known::default();
    let mut link_ended = None;
    // A site that takes nothing from this PC does not keep Home Assistant waiting.
    let key = match &link {
        None => None,
        Some(link) => {
            // A file that cannot be read is said when something is to be sent.
            let last = home.last(&link.key_id).ok();
            known = last.as_ref().map(Known::of).unwrap_or_default();
            match last.as_ref().and_then(End::kept) {
                Some(end) => {
                    (way.trouble)(&end.to_string(), "ended-before");
                    if !messages {
                        return Ok(Err(end));
                    }
                    link_ended = LinkEnd::of(end);
                    None
                }
                None => match open_key(outside, link) {
                    Ok(key) => Some(key),
                    Err(text) => {
                        (way.trouble)(&text, "key");
                        if !messages {
                            return Err(CannotStart::Key);
                        }
                        link_ended = Some(LinkEnd::KeyGone);
                        None
                    }
                },
            }
        }
    };
    let signed = link.as_ref().zip(key.as_ref()).map(|(link, key)| {
        let signed = SignedDoor::new(outside.web, outside.clock, &link.upload, &**key);
        signed.map(|signed| (link, signed))
    });
    let signed = signed
        .transpose()
        .map_err(|error| trouble(unusable(&error), "key", CannotStart::Key))?;
    let mut state = GameReader::Looking;
    let first = match ensure::reader(outside, way.may_ask) {
        Ok(reader) => Ok(reader),
        Err(NoReader::Failed(error)) => {
            // It had its time to answer.
            if error == AWAY && !outside.stop.asked() {
                state = GameReader::DoesNotStart;
            }
            Err(error)
        }
        Err(why @ (NoReader::NotInstalled | NoReader::Declined)) => {
            let word = match why {
                NoReader::Declined => "declined",
                _ => "not-installed",
            };
            return Err(trouble(why.to_string(), word, CannotStart::Reader(why)));
        }
        Err(why @ (NoReader::NotRunning | NoReader::NotStarted(_))) => {
            outside.console.say(&why.to_string());
            state = match why {
                NoReader::NotRunning => GameReader::NotRunning,
                _ => GameReader::DoesNotStart,
            };
            Err(AWAY)
        }
    };
    outside.console.say(&match &signed {
        Some((link, _)) => format!(
            "Reading and sending for the account {} at {}. {TO_END}",
            link.account, link.site_name
        ),
        None => format!("Reading and sending to your Home Assistant only. {TO_END}"),
    });
    (way.begun)();
    let ending = AtomicBool::new(false);
    Ok(std::thread::scope(|scope| {
        let mut round = Round {
            outside,
            home,
            tell: way.tell,
            link: link.as_ref(),
            sender: signed.map(|(_, signed)| Sender::new(outside, home, signed)),
            known,
            messages: Messages::start(scope, home, outside.ha_web, &ending),
            tried: home.tried(),
            heard: None,
            first: Some(first),
            reader: None,
            started: state == GameReader::DoesNotStart,
            book: None,
            facts: Facts {
                reader: state,
                link_ended,
                ..Facts::default()
            },
            unsure: None,
            all_there: false,
            game: None,
            away: None,
            broken: None,
            unmet: None,
            waiting: 0,
        };
        let end = round.go();
        // Who only pauses goes on soon: Home Assistant need not hear that it ended.
        match outside.stop.goes_on() {
            true => round.messages.leave(),
            false => round.messages.close(outside.clock.unix_ms()),
        }
        end
    }))
}

const TO_END: &str = "Press Ctrl+C to end.";

/// The key of this link. Else why nothing can be sent with it, for the person.
fn open_key(outside: &Outside, link: &Link) -> Result<Box<dyn PcKey>, String> {
    let unusable = |error| unusable(&error);
    let key = outside.keys.open(&link.key_name).map_err(unusable)?;
    let hash = |key: &dyn PcKey| sha256(&key.public()).map(|hash| proto::b64u_encode(&hash));
    match key {
        Some(key) if hash(&*key).map_err(unusable)? == link.key_id => Ok(key),
        _ => Err(NO_KEY.to_owned()),
    }
}

fn unusable(error: &Error) -> String {
    format!("The key of this PC could not be used: {error}.")
}

const NO_KEY: &str = "The key of this link is not on this PC any more. Make the link again: \
                      ccomem unlink, then ccomem link";

/// One run of the program.
struct Round<'a> {
    outside: &'a Outside<'a>,
    home: &'a Home,
    tell: &'a dyn Fn(Facts),
    link: Option<&'a Link>,
    /// `None` without a link, and when the site takes nothing more.
    sender: Option<Sender<'a>>,
    /// What is known of the sending, also while there is no sender.
    known: Known,
    messages: Messages<'a>,
    /// What came of the last message to Home Assistant.
    tried: Option<Tried>,
    /// The word of the last one of this run.
    heard: Option<&'static str>,
    /// The connection from before the first look, or why there is none.
    first: Option<Result<Box<dyn Reader>, ReaderError>>,
    reader: Option<Box<dyn Reader>>,
    /// Whether the reader was started and has not answered since.
    started: bool,
    /// The last book of this connection.
    book: Option<Book>,
    facts: Facts,
    /// Since when the counts say something that may only be too early, and what.
    unsure: Option<(Nobody, Duration)>,
    /// Whether nobody who plays on this PC is missing from the book.
    all_there: bool,
    /// How it stands with the game, as the log has it.
    game: Option<(&'static str, u64)>,
    /// Why the reader cannot be asked, as it was said last.
    away: Option<ReaderError>,
    /// Why the settings cannot be read, as it was said last.
    broken: Option<StateError>,
    /// Why new characters cannot be noted, as it was said last.
    unmet: Option<StateError>,
    /// How many characters wait for an answer, as it was said last.
    waiting: usize,
}

impl Round<'_> {
    /// Goes on until the person asks for the end, or something ends it.
    fn go(&mut self) -> Result<(), End> {
        while !self.outside.stop.asked() {
            if !self.agreed()? {
                self.say_facts();
                self.pause(LOOK);
                continue;
            }
            let pause = match self.look() {
                Ok(()) => {
                    self.back();
                    self.meet();
                    self.say_facts();
                    let tended = self.tend();
                    self.say_facts();
                    tended?;
                    // What may only be too early is looked at again before long.
                    self.unsure.map_or(LOOK, |_| SURE)
                }
                Err(error) => {
                    self.gone(error);
                    self.say_facts();
                    AGAIN
                }
            };
            self.pause(pause);
        }
        Ok(())
    }

    /// Whether the reader may be asked and something may be sent. The settings
    /// are read each time, for another command may have changed them. While
    /// they cannot be read, neither is done.
    fn agreed(&mut self) -> Result<bool, End> {
        let site = match self.link {
            Some(link) => Ok(link.site.clone()),
            None => self.home.site_in_use(),
        };
        match site.and_then(|site| Ok((self.home.store()?, site))) {
            Ok((store, site)) if gate::agreed(&store, &site) => {
                self.broken = None;
                Ok(true)
            }
            Ok(_) => Err(End::NotAgreed),
            Err(error) => {
                if self.broken.replace(error) != Some(error) {
                    self.file_trouble(error);
                }
                Ok(false)
            }
        }
    }

    /// Says that a file cannot be used.
    fn file_trouble(&self, error: StateError) {
        let text = format!("Nothing is sent: {error}.");
        self.outside.console.say(&text);
        let code = error.code.unsigned_abs().into();
        self.home
            .note(seconds(self.outside), "file-trouble", error.name, code);
    }

    /// Lets time go by, and notices in between that the program should end.
    fn pause(&self, time: Duration) {
        let mut left = time;
        let stop = self.outside.stop;
        while !left.is_zero() && !stop.asked() && !stop.look_now() {
            let slice = left.min(SLICE);
            self.outside.clock.wait(slice);
            left -= slice;
        }
    }

    /// Asks the reader, and gets the book when it is not the one at hand.
    fn look(&mut self) -> Result<(), ReaderError> {
        // A book that comes after a look at every game client has everybody who is there.
        let looked = |counts: &Counts| counts.seen == 0 || looked_at(counts);
        self.all_there = self.unsure.is_none() && self.facts.game.as_ref().is_some_and(looked);
        if self.reader.is_none() {
            self.reader = Some(match self.first.take() {
                Some(first) => first?,
                None => self.connect()?,
            });
        }
        let Some(reader) = &mut self.reader else {
            return Ok(());
        };
        let info = reader.info()?;
        if self.book.as_ref().map(|book| book.rev) != Some(info.rev) {
            self.book = Some(reader.book()?);
        }
        // These two are only shown. A reader that answers them in another way is read as before.
        let counts = if_told(reader.counts())?.flatten();
        let clients = if_told(reader.clients())?.unwrap_or_default();
        let playing = clients.iter().filter_map(|client| client.character);
        self.see(counts, playing.collect());
        Ok(())
    }

    /// Takes down what this look showed.
    fn see(&mut self, counts: Option<Counts>, playing: Vec<u64>) {
        let Some(book) = &self.book else {
            return;
        };
        let mut in_world = [&book.online[..], &playing].concat();
        in_world.sort_unstable();
        in_world.dedup();
        let before = std::mem::take(&mut self.facts.characters);
        let kept = |new: Seen| {
            let old = before.iter().find(|old| old.uid == new.uid);
            let there = [&in_world, &self.facts.in_world]
                .iter()
                .all(|ids| ids.contains(&new.uid));
            // A second that went by is nothing new.
            match old.filter(|_| there) {
                Some(old) if old.same_but_for_time(&new) => old.clone(),
                _ => new,
            }
        };
        self.facts.characters = book.characters.iter().map(seen).map(kept).collect();
        self.facts.in_world = in_world;
        self.facts.reader = GameReader::Running;
        // What a look a moment after the start says may only be too early.
        let early = counts.as_ref().and_then(|counts| match counts.seen {
            0 => Some((Nobody::NoClient, SURE)),
            _ => Nobody::not_read(counts)
                .filter(|why| *why == Nobody::Unreadable)
                .map(|why| (why, LOOKED_AT)),
        });
        let now = self.outside.clock.running();
        self.unsure = early.and_then(|(why, most)| {
            let since = match self.unsure {
                Some((same, since)) if same == why => since,
                // It was sure before, and says the same.
                None if self.facts.game == counts => return None,
                _ => now,
            };
            (now.saturating_sub(since) < most).then_some((why, since))
        });
        if self.unsure.is_none() {
            self.facts.game = counts;
            self.note_game();
        }
    }

    /// Writes into the log how it stands with the game, when it is something else than before.
    fn note_game(&mut self) {
        let Some(counts) = &self.facts.game else {
            return;
        };
        let why = match counts.read {
            0 => Nobody::settled(Some(counts)),
            _ => Nobody::not_read(counts),
        };
        let now = match why {
            Some(Nobody::NoClient) => ("no-client", 0),
            Some(Nobody::NotInWorld) => ("not-in-world", counts.no_character),
            Some(Nobody::UnknownBuild) => ("unknown-build", counts.unknown_build),
            Some(Nobody::Refused) => ("refused", counts.refused),
            Some(Nobody::Stopped) => ("stopped", counts.stopped),
            Some(Nobody::Unreadable) => ("unreadable", counts.seen),
            Some(Nobody::NotSaid) | None => ("read", counts.read),
        };
        if self.game.replace(now) != Some(now) {
            self.home.note(seconds(self.outside), "game", now.0, now.1);
        }
    }

    /// Notes the characters that this link meets for the first time, before anything is told or
    /// sent of them. With the person's tick that is their yes to each of those.
    fn meet(&mut self) {
        let (Some(book), Some(own), Some(_)) = (&self.book, self.link, &self.sender) else {
            return;
        };
        let ids: Vec<u64> = book.characters.iter().map(|one| one.uid).collect();
        let all = self.all_there;
        let new = |link: &Link| {
            let anybody = || ids.iter().any(|&id| link.is_new(id));
            link.key_id == own.key_id && (all && !link.met_all || anybody())
        };
        // Where a file cannot be read, nobody is met and nobody is allowed at this look. The
        // sender finds the same trouble, and says so.
        if !matches!(self.home.link(), Ok(Some(link)) if new(&link)) {
            return;
        }
        let met = self.home.old_skips().and_then(|kept_away| {
            let meet = |link: &mut Link| link.meet(&ids, &kept_away, all);
            self.home.change_link(&own.key_id, meet)
        });
        match met {
            Ok(allowed) => {
                self.unmet = None;
                let count = allowed.map_or(0, |allowed| allowed.len());
                if count > 0 {
                    let now = seconds(self.outside);
                    self.home.note(now, "new", "sent", count as u64);
                }
            }
            Err(error) => {
                if self.unmet.replace(error) != Some(error) {
                    self.file_trouble(error);
                }
            }
        }
    }

    /// Takes over what the sender knows.
    fn know(&mut self) {
        if let Some(known) = self.sender.as_ref().and_then(Sender::known) {
            self.known = known.clone();
        }
    }

    /// Hands the facts on, as they are now.
    fn say_facts(&mut self) {
        self.know();
        let now = seconds(self.outside);
        let serial = self.book.as_ref().map(|book| book.serial);
        let mut upload = self.known.upload.clone();
        upload.later = self.later(now);
        let facts = Facts {
            upload,
            tried: self.tried,
            newest: self.known.newest.clone(),
            newer_builds: serial.is_some_and(|serial| self.known.serial > serial),
            trouble: self.broken.or(self.unmet).or(self.known.trouble),
            ..self.facts.clone()
        };
        (self.tell)(facts);
    }

    /// The latest time in what may go to the site that it does not take yet.
    fn later(&self, now: u64) -> Option<u64> {
        self.sender.as_ref()?;
        let link = self.home.link().ok()??;
        let characters = &self.book.as_ref()?.characters;
        let mine = characters
            .iter()
            .filter(|one| link.choice(one.uid) == Choice::Send);
        let latest = mine.map(|one| one.sections.values().map(latest).fold(one.seen, u64::max));
        latest
            .max()
            .filter(|&time| time > now.saturating_add(AHEAD))
    }

    /// Connects again. A service that has stopped meanwhile is started, and
    /// answers at a later look.
    fn connect(&mut self) -> Result<Box<dyn Reader>, ReaderError> {
        let reader = self.outside.readers.connect();
        if matches!(reader, Err(AWAY)) {
            self.facts.reader = self.without_reader();
        }
        reader
    }

    /// How it stands with a reader that is not there.
    fn without_reader(&mut self) -> GameReader {
        let programs = self.outside.programs;
        if !programs.reader_there() {
            return GameReader::Missing;
        }
        let before = self.started;
        match programs.service() {
            ServiceState::Stopped => {
                let refused = programs.start_service().is_err();
                self.started = true;
                match refused || before {
                    true => GameReader::DoesNotStart,
                    false => GameReader::Looking,
                }
            }
            ServiceState::NotInstalled => GameReader::NotRunning,
            // It was given one wait already.
            _ if before => GameReader::DoesNotStart,
            _ => {
                self.started = true;
                GameReader::Looking
            }
        }
    }

    /// The reader gave no answer. The connection is given up, and the book
    /// with it: a reader that was started anew counts from the beginning.
    fn gone(&mut self, error: ReaderError) {
        // A first try that failed was made elsewhere, and so was one that broke off.
        if error == AWAY && self.reader.is_some() {
            self.facts.reader = GameReader::Looking;
        }
        match error {
            ReaderError::Pipe(PipeError::Away) => {}
            ReaderError::Pipe(PipeError::Stranger) => {
                self.facts.reader = GameReader::AnotherProgram
            }
            ReaderError::NotAgreed => self.facts.reader = GameReader::NotAsked,
            _ => self.facts.reader = GameReader::NoAnswer,
        }
        self.reader = None;
        self.book = None;
        // What it said of the game is over. The characters are still known.
        (self.facts.game, self.unsure, self.game) = (None, None, None);
        self.facts.in_world.clear();
        self.messages.away();
        if self.away != Some(error) {
            self.away = Some(error);
            let text = format!("Waiting for the reader: {error}.");
            self.outside.console.say(&text);
            self.home
                .note(seconds(self.outside), "reader", error.word(), 0);
        }
    }

    fn back(&mut self) {
        self.started = false;
        if self.away.take().is_some() {
            self.outside.console.say("The reader is there.");
            self.home.note(seconds(self.outside), "reader", "there", 0);
        }
    }

    /// Does what the book at hand asks for. Home Assistant has it first, for
    /// that takes no time here.
    fn tend(&mut self) -> Result<(), End> {
        let clock_ms = self.outside.clock.unix_ms();
        self.messages.look(clock_ms, self.book.as_ref());
        let sent = self.batch();
        let tried = self.messages.hear();
        self.told(tried);
        if let Err(end) = sent {
            let site_only = !matches!(end, End::LinkGone | End::NotAgreed);
            if !site_only || home_assistant::target(self.home).is_none() {
                return Err(end);
            }
            self.outside.console.say(&end.to_string());
            self.know();
            self.sender = None;
            self.facts.link_ended = LinkEnd::of(end);
        }
        if self.sender.is_none() && home_assistant::target(self.home).is_none() {
            return Err(End::NobodyLeft);
        }
        Ok(())
    }

    /// Keeps what came of a message to Home Assistant, and says it when it is
    /// something else than before.
    fn told(&mut self, tried: Option<Tried>) {
        let Some(tried) = tried else {
            return;
        };
        self.home.keep_tried(tried);
        self.tried = Some(tried);
        if self.heard.replace(tried.word) == Some(tried.word) {
            return;
        }
        let again = if tried.taken() {
            ""
        } else {
            " It is tried again."
        };
        let text = format!("Home Assistant: {}.{again}", tried.text());
        self.outside.console.say(&text);
        self.home.note(tried.time, "home-assistant", tried.word, 0);
    }

    /// Sends what the site should have, when its time has come.
    fn batch(&mut self) -> Result<(), End> {
        let (Some(book), Some(own), Some(sender)) = (&self.book, self.link, &mut self.sender)
        else {
            return Ok(());
        };
        // The file is read each time: another command may have changed it.
        let link = match self.home.link() {
            Ok(link) => link.filter(|link| link.key_id == own.key_id),
            // The sender finds the same trouble, and says so.
            Err(_) => Some(own.clone()),
        };
        let link = link.ok_or(End::LinkGone)?;
        let with = |choice: Choice| -> Vec<u64> {
            let ids = book.characters.iter().map(|one| one.uid);
            ids.filter(|&uid| link.choice(uid) == choice).collect()
        };
        let waiting = with(Choice::NotAsked).len();
        if waiting != self.waiting {
            if waiting > 0 {
                self.outside.console.say(&waiting_text(waiting));
            }
            let now = seconds(self.outside);
            self.home.note(now, "waiting", "", waiting as u64);
        }
        self.waiting = waiting;
        // A reader that still has a skipped character was not told, or forgot.
        let mut skip = with(Choice::Skipped);
        skip.extend(sender.send(book)?);
        if let Some(reader) = &mut self.reader {
            for uid in skip {
                // When it fails, the character is still in the next book.
                let _tried_again_then = reader.skip(uid);
            }
        }
        Ok(())
    }
}

/// An answer that the loop can do without. `None` when it came and is of no use.
fn if_told<T>(answer: Result<T, ReaderError>) -> Result<Option<T>, ReaderError> {
    match answer {
        Ok(answer) => Ok(Some(answer)),
        Err(ReaderError::NotUnderstood | ReaderError::Refused(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// A character as the window shows it.
fn seen(one: &Character) -> Seen {
    let known = |name: &str| {
        let value = one.sections.get(name);
        // The reader gives a bank that it saw nothing of with a null for each count.
        value.is_some_and(|value| {
            value
                .as_object()
                .is_none_or(|keys| keys.iter().any(|(key, of)| key != "ts" && !of.is_null()))
        })
    };
    Seen {
        uid: one.uid,
        name: proto::shown(&one.name),
        level: one.level,
        time: one.seen,
        warehouses: one
            .sections
            .keys()
            .any(|name| name.starts_with("warehouse")),
        banks: known("treasure_bank") || known("compose_bank"),
    }
}

/// The latest time in a section.
fn latest(value: &Value) -> u64 {
    let is_time = |key: &str| key == "ts" || key == "listed" || key.ends_with("_ts");
    let times = value.as_object().into_iter().flatten();
    let times = times.filter(|(key, _)| is_time(key));
    times
        .filter_map(|(_, time)| time.as_u64())
        .max()
        .unwrap_or(0)
}
