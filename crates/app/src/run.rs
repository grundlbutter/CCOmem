//! `ccomem run`: reads and sends until the person ends it.

use crate::door::SignedDoor;
use crate::ensure::{self, NoReader};
use crate::gate;
use crate::home_assistant::{self, Messages, Tried};
use crate::outside::{Outside, PcKey};
use crate::proto;
use crate::reader::{Book, Reader, ReaderError};
use crate::send::{seconds, End, Sender};
use crate::show::waiting_text;
use crate::shown::Facts;
use crate::startstop::{BUSY, NOTHING_TO_DO, RUNS_ALREADY};
use crate::state::{App, Choice, Held, Home, Link, StateError};
use ccomem_win_user::{sha256, PipeError, ServiceState};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// How long the program waits before it looks for the reader again.
const AGAIN: Duration = Duration::from_secs(15);

/// How often the reader is asked whether something changed.
const LOOK: Duration = Duration::from_secs(10);

/// The longest the program goes without noticing that it should end.
const SLICE: Duration = Duration::from_millis(500);

/// Reads and sends until the person ends it, or until there is nobody left
/// to send to. `true` when the person ended it, and when another app of this
/// Windows account does it all already.
///
/// Whatever keeps it from starting is said, and goes into the log as a word.
pub fn run(outside: &Outside, home: &Home, how: App) -> bool {
    let not_started = |text: String, word| {
        outside.console.say(&text);
        home.note(seconds(outside), "not-started", word, 0);
        false
    };
    let link = match home.link() {
        Ok(link) => link,
        Err(error) => return not_started(format!("{error}."), error.name),
    };
    let messages = home_assistant::target(home).is_some();
    if link.is_none() && !messages {
        return not_started(NOTHING_TO_DO.to_owned(), "nothing-to-do");
    }
    let _held = match home.run_as(how) {
        Ok(Some(held)) => held,
        Ok(None) if home.running_app().is_none() => return not_started(BUSY.to_owned(), "busy"),
        Ok(None) => {
            not_started(RUNS_ALREADY.to_owned(), "runs-already");
            return true;
        }
        Err(error) => return not_started(format!("{error}."), error.name),
    };
    if let Err(error) = home.forget_end() {
        return not_started(format!("{error}."), error.name);
    }
    // A site that takes nothing from this PC does not keep Home Assistant waiting.
    let key = match link.as_ref().map(|link| open_key(outside, home, link)) {
        Some(Err((text, word))) => {
            not_started(text, word);
            if !messages {
                return false;
            }
            None
        }
        Some(Ok(key)) => Some(key),
        None => None,
    };
    let signed = link.as_ref().zip(key.as_ref()).map(|(link, key)| {
        let signed = SignedDoor::new(outside.web, outside.clock, &link.upload, &**key);
        signed.map(|signed| (link, signed))
    });
    let signed = match signed.transpose() {
        Ok(signed) => signed,
        Err(error) => {
            return not_started(
                format!("The key of this PC could not be used: {error}."),
                "key",
            )
        }
    };
    let may_ask = how == App::Console && outside.console.attended();
    let first = match ensure::reader(outside, may_ask) {
        Ok(reader) => Ok(reader),
        Err(NoReader::Failed(error)) => Err(error),
        Err(why @ NoReader::NotInstalled) => {
            return not_started(why.to_string(), "not-installed");
        }
        Err(why @ NoReader::Declined) => return not_started(why.to_string(), "declined"),
        Err(why @ (NoReader::NotRunning | NoReader::NotStarted(_))) => {
            outside.console.say(&why.to_string());
            Err(ReaderError::Pipe(PipeError::Away))
        }
    };
    outside.console.say(&match &signed {
        Some((link, _)) => format!(
            "Reading and sending for the account {} at {}. {TO_END}",
            link.account, link.site_name
        ),
        None => format!("Reading and sending to your Home Assistant only. {TO_END}"),
    });
    let note = |event, detail| home.note(seconds(outside), event, detail, 0);
    note("run", "started");
    let ending = AtomicBool::new(false);
    let end = std::thread::scope(|scope| {
        let mut round = Round {
            outside,
            home,
            link: link.as_ref(),
            sender: signed.map(|(_, signed)| Sender::new(outside, home, signed)),
            messages: Messages::start(scope, home, outside.ha_web, &ending),
            tried: None,
            first: Some(first),
            reader: None,
            book: None,
            away: None,
            broken: None,
            waiting: 0,
        };
        let end = round.go();
        round.messages.close(outside.clock.unix_ms());
        end
    });
    note("run", "ended");
    match end {
        Ok(()) => outside.console.say("Ended."),
        Err(end) => outside.console.say(&end.to_string()),
    }
    end.is_ok()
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
/// and whoever holds it does the rest. `tell` is given the facts after each look.
///
/// It is not there yet, and nothing calls it. Package B puts the real one in its place.
pub fn run_held(outside: &Outside, home: &Home, held: &Held, tell: &dyn Fn(Facts)) -> Over {
    let _package_b = (outside, home, held, tell);
    Over::CannotStart(CannotStart::NothingToDo)
}

const TO_END: &str = "Press Ctrl+C to end.";

/// The key of this link. Else why nothing can be sent with it, for the
/// person and as a word for the log.
fn open_key(
    outside: &Outside,
    home: &Home,
    link: &Link,
) -> Result<Box<dyn PcKey>, (String, &'static str)> {
    // A file that cannot be read is said when something is to be sent.
    let last = home.last(&link.key_id);
    if let Some(end) = last.ok().as_ref().and_then(End::kept) {
        return Err((end.to_string(), "ended-before"));
    }
    let unusable = |error| {
        let text = format!("The key of this PC could not be used: {error}.");
        (text, "key")
    };
    let key = outside.keys.open(&link.key_name).map_err(unusable)?;
    let hash = |key: &dyn PcKey| sha256(&key.public()).map(|hash| proto::b64u_encode(&hash));
    match key {
        Some(key) if hash(&*key).map_err(unusable)? == link.key_id => Ok(key),
        _ => Err((NO_KEY.to_owned(), "key")),
    }
}

const NO_KEY: &str = "The key of this link is not on this PC any more. Make the link again: \
                      ccomem unlink, then ccomem link";

/// One run of the program.
struct Round<'a> {
    outside: &'a Outside<'a>,
    home: &'a Home,
    link: Option<&'a Link>,
    /// `None` without a link, and when the site takes nothing more.
    sender: Option<Sender<'a>>,
    messages: Messages<'a>,
    /// What came of the last message to Home Assistant.
    tried: Option<Tried>,
    /// The connection from before the first look, or why there is none.
    first: Option<Result<Box<dyn Reader>, ReaderError>>,
    reader: Option<Box<dyn Reader>>,
    /// The last book of this connection.
    book: Option<Book>,
    /// Why the reader cannot be asked, as it was said last.
    away: Option<ReaderError>,
    /// Why the settings cannot be read, as it was said last.
    broken: Option<StateError>,
    /// How many characters wait for an answer, as it was said last.
    waiting: usize,
}

impl Round<'_> {
    /// Goes on until the person asks for the end, or something ends it.
    fn go(&mut self) -> Result<(), End> {
        while !self.outside.stop.asked() {
            if !self.agreed()? {
                self.pause(LOOK);
                continue;
            }
            let pause = match self.look() {
                Ok(()) => {
                    self.back();
                    self.tend()?;
                    LOOK
                }
                Err(error) => {
                    self.gone(error);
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
                    let text = format!("Nothing is sent: {error}.");
                    self.outside.console.say(&text);
                    let code = error.code.unsigned_abs().into();
                    self.home
                        .note(seconds(self.outside), "file-trouble", error.name, code);
                }
                Ok(false)
            }
        }
    }

    /// Lets time go by, and notices in between that the program should end.
    fn pause(&self, time: Duration) {
        let mut left = time;
        while !left.is_zero() && !self.outside.stop.asked() {
            let slice = left.min(SLICE);
            self.outside.clock.wait(slice);
            left -= slice;
        }
    }

    /// Asks the reader, and gets the book when it is not the one at hand.
    fn look(&mut self) -> Result<(), ReaderError> {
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
        Ok(())
    }

    /// Connects again. A service that has stopped meanwhile is started, and
    /// answers at a later look.
    fn connect(&self) -> Result<Box<dyn Reader>, ReaderError> {
        let reader = self.outside.readers.connect();
        let away = matches!(reader, Err(ReaderError::Pipe(PipeError::Away)));
        if away && self.outside.programs.service() == ServiceState::Stopped {
            let _it_is_tried_again = self.outside.programs.start_service();
        }
        reader
    }

    /// The reader gave no answer. The connection is given up, and the book
    /// with it: a reader that was started anew counts from the beginning.
    fn gone(&mut self, error: ReaderError) {
        self.reader = None;
        self.book = None;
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
            self.sender = None;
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
        if self.tried.replace(tried).map(|before| before.word) == Some(tried.word) {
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
        if waiting != self.waiting && waiting > 0 {
            self.outside.console.say(&waiting_text(waiting));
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
