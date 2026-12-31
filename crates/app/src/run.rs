//! `ccomem run`: reads and sends until the person ends it.

use crate::door::SignedDoor;
use crate::gate;
use crate::outside::Outside;
use crate::reader::{Book, Reader, ReaderError};
use crate::send::{seconds, End, Sender};
use crate::show::waiting_text;
use crate::state::{Choice, Home, Link, StateError};
use std::time::Duration;

/// How long the program waits before it looks for the reader again.
const AGAIN: Duration = Duration::from_secs(15);

/// How often the reader is asked whether something changed.
const LOOK: Duration = Duration::from_secs(10);

/// The longest the program goes without noticing that it should end.
const SLICE: Duration = Duration::from_millis(500);

/// Reads and sends until the person ends it, or until the service or this PC
/// has no use for it any more. `true` when the person ended it.
pub fn run(outside: &Outside, home: &Home) -> bool {
    let say = |text: &str| outside.console.say(text);
    let link = match home.link() {
        Ok(link) => link,
        Err(error) => {
            say(&format!("{error}."));
            return false;
        }
    };
    let Some(link) = link else {
        say("This PC is not linked. Link it first: ccomem link");
        return false;
    };
    // A file that cannot be read is said when something is to be sent.
    let last = home.last(&link.key_id);
    if let Some(end) = last.ok().as_ref().and_then(End::kept) {
        say(&end.to_string());
        return false;
    }
    let _only_app = match home.only_app() {
        Ok(Some(held)) => held,
        Ok(None) => {
            say("CCOmem is running already for this Windows account.");
            return false;
        }
        Err(error) => {
            say(&format!("{error}."));
            return false;
        }
    };
    let key = match outside.keys.open(&link.key_name) {
        Ok(Some(key)) => key,
        Ok(None) => {
            say(NO_KEY);
            return false;
        }
        Err(error) => {
            say(&format!("The key of this PC could not be used: {error}."));
            return false;
        }
    };
    let signed = match SignedDoor::new(outside.web, outside.clock, &link.upload, &*key) {
        Ok(signed) if signed.key_id() == link.key_id => signed,
        Ok(_) => {
            say(NO_KEY);
            return false;
        }
        Err(error) => {
            say(&format!("The key of this PC could not be used: {error}."));
            return false;
        }
    };
    say(&format!(
        "Reading and sending for the account {} at {}. Press Ctrl+C to end.",
        link.account, link.site_name
    ));
    let note = |event, detail| home.note(seconds(outside), event, detail, 0);
    note("run", "started");
    let mut round = Round {
        outside,
        home,
        link: &link,
        sender: Sender::new(outside, home, signed),
        reader: None,
        book: None,
        away: None,
        broken: None,
        waiting: 0,
    };
    let end = round.go();
    note("run", "ended");
    match end {
        Ok(()) => say("Ended."),
        Err(end) => say(&end.to_string()),
    }
    end.is_ok()
}

const NO_KEY: &str = "The key of this link is not on this PC any more. Make the link again: \
                      ccomem unlink, then ccomem link";

/// One run of the program.
struct Round<'a> {
    outside: &'a Outside<'a>,
    home: &'a Home,
    link: &'a Link,
    sender: Sender<'a>,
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
        match self.home.store() {
            Ok(store) if gate::agreed(&store, &self.link.site) => {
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
        let reader = match &mut self.reader {
            Some(reader) => reader,
            none => none.insert(self.outside.readers.connect()?),
        };
        let info = reader.info()?;
        if self.book.as_ref().map(|book| book.rev) != Some(info.rev) {
            self.book = Some(reader.book()?);
        }
        Ok(())
    }

    /// The reader gave no answer. The connection is given up, and the book
    /// with it: a reader that was started anew counts from the beginning.
    fn gone(&mut self, error: ReaderError) {
        self.reader = None;
        self.book = None;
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

    /// Does what the book at hand asks for.
    fn tend(&mut self) -> Result<(), End> {
        let Some(book) = &self.book else {
            return Ok(());
        };
        // The file is read each time: another command may have changed it.
        let link = match self.home.link() {
            Ok(link) => link.filter(|link| link.key_id == self.link.key_id),
            // The sender finds the same trouble, and says so.
            Err(_) => Some(self.link.clone()),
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
        skip.extend(self.sender.send(book)?);
        if let Some(reader) = &mut self.reader {
            for uid in skip {
                // When it fails, the character is still in the next book.
                let _tried_again_then = reader.skip(uid);
            }
        }
        Ok(())
    }
}
