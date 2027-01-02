//! What the reader saw where a person expects their character: one source of
//! the sentences for it, and the short wait of a command that needs one.
//!
//! The reader looks at the game only while a program is connected to it. So
//! the first answer after a pause holds nobody, also when a character is in
//! the game world. A command that asks once and goes again never sees more
//! than that, so it stays for a moment and asks again on its one connection.

use crate::outside::Outside;
use crate::reader::{Book, Counts, Reader, ReaderError};
use std::fmt;
use std::time::Duration;

/// How long a character is waited for.
const MOST: Duration = Duration::from_secs(8);

/// The time between two questions.
const AGAIN: Duration = Duration::from_millis(500);

/// No game client counts as sure when two answers this far apart say so, and
/// none in between says otherwise. The reader looks at the list of programs
/// every 2 seconds.
const SURE: Duration = Duration::from_secs(3);

const LOOKING: &str = "Looking at the game. This can take about 8 seconds.";

/// Why the reader knows no character, as far as it says. Written out, it is
/// the reason and what to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nobody {
    NoClient,
    NotInWorld,
    UnknownBuild,
    Refused,
    Stopped,
    /// It saw a client, and has read nothing in it that makes sense.
    Unreadable,
    /// The reader gave none of these reasons.
    NotSaid,
}

impl Nobody {
    /// The reason that these counts give.
    fn of(counts: Option<&Counts>) -> Nobody {
        match counts {
            None => Nobody::NotSaid,
            Some(counts) if counts.seen == 0 => Nobody::NoClient,
            Some(counts) if counts.no_character > 0 => Nobody::NotInWorld,
            Some(counts) => Nobody::not_read(counts).unwrap_or(Nobody::NotSaid),
        }
    }

    /// Why the reader does not read a client that it saw, if there is such a one.
    pub(crate) fn not_read(counts: &Counts) -> Option<Nobody> {
        let reasons = [
            (counts.unknown_build > 0, Nobody::UnknownBuild),
            (counts.refused > 0, Nobody::Refused),
            (counts.stopped > 0, Nobody::Stopped),
            (counts.seen > 0 && !looked_at(counts), Nobody::Unreadable),
        ];
        reasons.into_iter().find_map(|(is, why)| is.then_some(why))
    }

    /// The reason that one answer alone gives. A reader that began to look a
    /// moment ago has not seen the clients yet, or has not read them, so
    /// neither is one.
    pub(crate) fn at_once(counts: Option<&Counts>) -> Option<Nobody> {
        let too_early = [Nobody::NoClient, Nobody::Unreadable, Nobody::NotSaid];
        let why = Nobody::of(counts);
        (!too_early.contains(&why)).then_some(why)
    }

    /// The reason that the counts give after [`settle`]. Then these count too.
    pub(crate) fn settled(counts: Option<&Counts>) -> Option<Nobody> {
        let why = Nobody::of(counts);
        (why != Nobody::NotSaid).then_some(why)
    }
}

impl fmt::Display for Nobody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Nobody::NoClient => {
                "No game client is running. Start the game, enter the world with a character, \
                 then: ccomem characters"
            }
            Nobody::NotInWorld => {
                "The game is running, but no character is in the world yet. Enter the world \
                 with one, then: ccomem characters"
            }
            Nobody::UnknownBuild => {
                "This version of CCOmem does not know this build of the game, and reads nothing \
                 from it. Get a newer version when there is one."
            }
            Nobody::Refused => {
                "Windows did not let the reader open the game client. Close the game and start \
                 it again, then: ccomem status"
            }
            Nobody::Stopped => {
                "The reader stopped reading the game client, for it showed one character and got \
                 the messages of another. Close the game and start it again, then: ccomem status"
            }
            Nobody::Unreadable => {
                "The reader cannot read the game client yet. Enter the world with a character, \
                 wait a minute, then: ccomem status"
            }
            Nobody::NotSaid => {
                "The reader knows no character yet. Play for a moment, then: ccomem characters"
            }
        })
    }
}

/// Whether nothing can come of the clients that were seen.
fn hopeless(counts: &Counts) -> bool {
    let lost = [counts.refused, counts.unknown_build, counts.stopped];
    counts.seen > 0 && lost.into_iter().fold(0, u64::saturating_add) >= counts.seen
}

/// Whether the reader has looked at each client that it saw. One that it
/// cannot read yet may have started a moment ago.
pub(crate) fn looked_at(counts: &Counts) -> bool {
    let known = [counts.read, counts.no_character];
    let lost = [counts.refused, counts.unknown_build, counts.stopped];
    let all = known.into_iter().chain(lost);
    counts.seen > 0 && all.fold(0, u64::saturating_add) >= counts.seen
}

/// Asks again on the same connection until the reader has looked at every
/// game client, and gives the last counts and the book after them.
pub(crate) fn settle(
    outside: &Outside,
    reader: &mut dyn Reader,
) -> Result<(Option<Counts>, Book), ReaderError> {
    let clock = outside.clock;
    let started = clock.running();
    let mut without_since = None;
    let mut said = false;
    loop {
        let counts = reader.counts()?;
        let gone = clock.running().saturating_sub(started);
        let sure = match &counts {
            None => true,
            Some(counts) if counts.seen == 0 => {
                gone.saturating_sub(*without_since.get_or_insert(gone)) >= SURE
            }
            Some(counts) => {
                without_since = None;
                looked_at(counts)
            }
        };
        if sure || gone >= MOST || outside.stop.asked() {
            return Ok((counts, reader.book()?));
        }
        if !said {
            outside.console.say(LOOKING);
            said = true;
        }
        clock.wait(AGAIN.min(MOST - gone));
    }
}

/// Asks again on the same connection until the book holds a character, and
/// gives the last book. With an empty one also why, unless a character of
/// `skipped` is in the world: the reader keeps nothing of those.
pub(crate) fn wait(
    outside: &Outside,
    reader: &mut dyn Reader,
    mut book: Book,
    skipped: &[u64],
) -> Result<(Book, Option<Nobody>), ReaderError> {
    if !book.characters.is_empty() {
        return Ok((book, None));
    }
    outside.console.say(LOOKING);
    let clock = outside.clock;
    let started = clock.running();
    let mut without_since = None;
    loop {
        let counts = reader.counts()?;
        if !skipped.is_empty() {
            let playing = reader.clients()?;
            let mut playing = playing.iter().filter_map(|client| client.character);
            if playing.any(|uid| skipped.contains(&uid)) {
                return Ok((book, None));
            }
        }
        let gone = clock.running().saturating_sub(started);
        let sure = match &counts {
            Some(counts) if counts.seen == 0 => {
                gone.saturating_sub(*without_since.get_or_insert(gone)) >= SURE
            }
            counts => {
                without_since = None;
                counts.as_ref().is_some_and(hopeless)
            }
        };
        if sure || gone >= MOST || outside.stop.asked() {
            return Ok((book, Some(Nobody::of(counts.as_ref()))));
        }
        clock.wait(AGAIN.min(MOST - gone));
        book = reader.book()?;
        if !book.characters.is_empty() {
            return Ok((book, None));
        }
    }
}
