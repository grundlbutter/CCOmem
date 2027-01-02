//! The person's own Home Assistant while `run` goes on.
//!
//! The messages are sent on a thread of their own. So a Home Assistant that
//! takes its time never holds up a batch to the site, and a slow site never
//! holds up a message. When a message is due is the business of
//! [`ccomem_ha::Sender`].

use crate::gate;
use crate::ports::HaKeyFile;
use crate::reader::Book;
use crate::state::Home;
use ccomem_ha::{Sender as Rules, Target};
use ccomem_ports::{Web, WebFailure};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::Scope;
use std::time::{Duration, Instant};

/// The web, as a thread can use it.
pub type HaWay<'a> = &'a (dyn Web + Sync);

/// How often the thread looks by itself whether a message is due.
const TICK: Duration = Duration::from_secs(1);

/// How long the run loop waits to hear what came of a message. A slower one
/// is heard of at a later look.
const HEAR: Duration = Duration::from_millis(500);

/// Where the messages go. `None` when Home Assistant is not set up, or was
/// switched off.
pub fn target(home: &Home) -> Option<Target> {
    ccomem_ha::load(&home.store().ok()?, &HaKeyFile(home))
}

/// What came of the last message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tried {
    /// When it was sent, in Unix seconds.
    pub time: u64,
    /// One of [`WORDS`].
    pub word: &'static str,
}

/// What can come of a message: the word that is kept, how the rules call it,
/// and what a person reads.
const WORDS: [(&str, &str, &str); 9] = [
    ("taken", "taken", "it took the message"),
    (
        "something-else",
        "something else answered",
        "something else answered at that address",
    ),
    ("refused", "refused", "it refused the message"),
    ("fault", "a fault there", "it has a fault"),
    (
        "another-status",
        "another status",
        "it did not take the message",
    ),
    ("no-connection", "no connection", "it could not be reached"),
    ("timed-out", "timed out", "it did not answer in time"),
    ("too-large", "answer too large", "its answer was too large"),
    ("failed", "failed", "the message could not be sent"),
];

impl Tried {
    /// What was kept, if its word is one of the known ones.
    pub fn read(time: u64, word: &str) -> Option<Tried> {
        let known = WORDS.iter().find(|(known, ..)| *known == word)?;
        Some(Tried {
            time,
            word: known.0,
        })
    }

    pub fn taken(&self) -> bool {
        self.word == "taken"
    }

    /// The same in words for a person.
    pub fn text(&self) -> &'static str {
        let known = WORDS.iter().find(|(known, ..)| *known == self.word);
        known.map_or("", |known| known.2)
    }
}

/// The book in the shape in which the reader answers with it.
fn as_json(book: &Book) -> Value {
    let character = |one: &crate::reader::Character| {
        json!({"uid": one.uid, "name": one.name, "level": one.level, "seen": one.seen,
            "sections": one.sections})
    };
    let characters: Vec<Value> = book.characters.iter().map(character).collect();
    json!({"online": book.online, "characters": characters})
}

/// A moment on the PC's clock, and when it was that moment.
#[derive(Clone, Copy)]
struct Now(u64, Instant);

impl Now {
    /// The PC's clock at this instant, in Unix seconds.
    fn seconds(self) -> u64 {
        let since = u64::try_from(self.1.elapsed().as_millis()).unwrap_or(0);
        self.0.saturating_add(since) / 1000
    }
}

/// What the run loop tells the thread.
enum Word {
    /// The reader was asked. The book is there when it is a new one.
    Look(Now, Option<Value>),
    /// The reader is away, so nothing is known at present.
    Away,
    /// The program ends.
    Close(Now),
}

/// The run loop's end of the thread. Dropping it ends the thread.
pub struct Messages<'a> {
    words: Sender<Word>,
    tried: Receiver<Option<Tried>>,
    /// Whether an answer did not come in time.
    behind: bool,
    ending: &'a AtomicBool,
}

impl<'a> Messages<'a> {
    /// Starts the thread. `ending` belongs to it alone and is `false`.
    pub fn start<'scope>(
        scope: &'scope Scope<'scope, 'a>,
        home: &'a Home,
        web: HaWay<'a>,
        ending: &'a AtomicBool,
    ) -> Messages<'a> {
        let (words, heard) = channel();
        let (tell, tried) = channel();
        scope.spawn(move || {
            let mut post = Post {
                home,
                web,
                ending,
                rules: Rules::new(),
                target: None,
                book: None,
                now: Now(0, Instant::now()),
                last: 0,
                away: true,
            };
            post.go(&heard, &tell);
        });
        Messages {
            words,
            tried,
            behind: false,
            ending,
        }
    }

    /// Says that the reader was asked. It does not wait for anything.
    pub fn look(&self, clock_ms: u64, book: Option<&Book>) {
        let word = Word::Look(Now(clock_ms, Instant::now()), book.map(as_json));
        let _the_thread_is_there = self.words.send(word);
    }

    /// Hears what came of the messages since the last time. After a look it
    /// waits a moment for that, unless the thread is busy with a slow one.
    pub fn hear(&mut self) -> Option<Tried> {
        let mut last = None;
        if !self.behind {
            match self.tried.recv_timeout(HEAR) {
                Ok(tried) => last = tried,
                Err(_) => self.behind = true,
            }
        }
        while let Ok(tried) = self.tried.try_recv() {
            self.behind = false;
            last = tried.or(last);
        }
        last
    }

    pub fn away(&self) {
        let _the_thread_is_there = self.words.send(Word::Away);
    }

    /// Gives up a message that is under way, and says nothing of an end: the program goes on
    /// soon. It does not wait for anything.
    pub fn leave(self) {
        self.ending.store(true, Ordering::Relaxed);
    }

    /// Gives up a message that is under way, and has the last one sent.
    pub fn close(self, clock_ms: u64) {
        self.ending.store(true, Ordering::Relaxed);
        let word = Word::Close(Now(clock_ms, Instant::now()));
        let _the_thread_is_there = self.words.send(word);
    }
}

/// The thread's end.
struct Post<'a> {
    home: &'a Home,
    web: HaWay<'a>,
    ending: &'a AtomicBool,
    rules: Rules,
    target: Option<Target>,
    /// The last book, also while the reader is away.
    book: Option<Value>,
    now: Now,
    /// The time that the rules were given last.
    last: u64,
    away: bool,
}

impl Post<'_> {
    fn go(&mut self, words: &Receiver<Word>, tell: &Sender<Option<Tried>>) {
        loop {
            let heard = match words.recv_timeout(TICK) {
                Ok(Word::Look(now, book)) => {
                    self.now = now;
                    self.book = book.or(self.book.take());
                    self.away = false;
                    self.aim();
                    true
                }
                Ok(Word::Away) => {
                    self.away = true;
                    continue;
                }
                Ok(Word::Close(now)) => {
                    self.now = now;
                    return self.close();
                }
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let tried = self.step();
            // Every look is answered, and else only a message is told of.
            if heard || tried.is_some() {
                let _nobody_listens_at_the_end = tell.send(tried);
            }
        }
    }

    /// Reads where the messages go. Another command may have changed it.
    fn aim(&mut self) {
        let target = target(self.home);
        let address = |target: &Option<Target>| target.as_ref().map(|at| at.expose().to_owned());
        if address(&target) != address(&self.target) {
            self.rules = Rules::new();
            self.target = target;
        }
    }

    /// The time for the rules. This clock and the PC's are read one after the
    /// other, so a second can seem to be taken back. That is not the PC's
    /// clock being set.
    fn time(&mut self) -> u64 {
        let now = self.now.seconds();
        self.last = match self.last.checked_sub(now) {
            Some(1) => self.last,
            _ => now,
        };
        self.last
    }

    fn step(&mut self) -> Option<Tried> {
        if self.away {
            return None;
        }
        let now = self.time();
        let (Some(book), Some(target)) = (&self.book, &self.target) else {
            return None;
        };
        let checked = Checked {
            home: self.home,
            web: self.web,
            stop: Some(self.ending),
        };
        let version = crate::version();
        let _what_it_said_is_in_the_state =
            self.rules.step(now, book, version, &checked, target)?;
        let last = self.rules.state().last?;
        let known = WORDS.iter().find(|(_, word, _)| *word == last);
        let word = known.map_or("failed", |known| known.0);
        Some(Tried { time: now, word })
    }

    /// The last message, when there was one before it.
    fn close(&mut self) {
        let now = self.time();
        let (Some(book), Some(target)) = (&self.book, &self.target) else {
            return;
        };
        if self.rules.state().last_try.is_some() {
            let checked = Checked {
                home: self.home,
                web: self.web,
                stop: None,
            };
            self.rules
                .closing(now, book, crate::version(), &checked, target);
        }
    }
}

/// The web behind a last look at the person's own files: they may have
/// switched Home Assistant off or taken back their yes a moment ago.
struct Checked<'a> {
    home: &'a Home,
    web: HaWay<'a>,
    /// Becomes `true` when a message that is under way is given up.
    stop: Option<&'a AtomicBool>,
}

impl Web for Checked<'_> {
    fn post_json(
        &self,
        address: &str,
        body: &[u8],
        time_limit_ms: u32,
    ) -> Result<(u16, Vec<u8>), WebFailure> {
        let same = target(self.home).is_some_and(|target| target.expose() == address);
        if !same || !gate::is_open(self.home) {
            return Err(WebFailure::Other);
        }
        let stop = || self.stop.is_some_and(|stop| stop.load(Ordering::Relaxed));
        self.web
            .post_json_unless(address, body, time_limit_ms, &stop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_can_be_kept_and_read() {
        for (word, _, text) in WORDS {
            let tried = Tried::read(5, word).unwrap();
            assert_eq!((tried.time, tried.word, tried.text()), (5, word, text));
            // The words go into the log, where a space ends one.
            assert!(!word.contains(' '));
        }
        assert_eq!(Tried::read(5, "\u{1b}[31m"), None);
    }

    #[test]
    fn a_second_that_seems_to_go_back_is_none() {
        let home = Home::new(std::path::PathBuf::from("made-up"));
        let ending = AtomicBool::new(false);
        let mut post = Post {
            home: &home,
            web: &gate::Shut,
            ending: &ending,
            rules: Rules::new(),
            target: None,
            book: None,
            now: Now(0, Instant::now()),
            last: 0,
            away: true,
        };
        for (clock, time) in [(9_000, 9), (8_900, 9), (12_000, 12), (5_000, 5)] {
            post.now = Now(clock, Instant::now());
            assert_eq!(post.time(), time);
        }
    }
}
