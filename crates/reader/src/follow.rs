//! One game client, followed: what its looks and its messages say goes into the book of the
//! Windows account that it belongs to.
//!
//! [`Follower::step`] never fails. Whatever a client's memory holds, the worst that comes of it
//! is a [`State`] in which nothing of that client is taken.

use crate::books::Books;
use crate::client::{ClientLooks, State};
use crate::ring_life::{Here, RingLife, Searcher};
use crate::store::Sid;
use ccomem_core::builds::Way;
use ccomem_core::kinds::{event, own_only};
use ccomem_core::mem::Memory;
use ccomem_core::ring::Frame;
use ccomem_core::source::Source;

/// What is shown of a client that is followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    /// What it came to at the last look.
    pub state: State,
    /// The name of its build, if that is known.
    pub build: Option<&'static str>,
    /// The two numbers in the header of its program image that a build is told by.
    pub image: Option<(u32, u32)>,
    /// The id of the character in it, while one is read.
    pub character: Option<u64>,
    /// Where the own character's record lies, if the last look found it.
    pub hero: Option<u64>,
    /// Where the receive buffer that is read lies, and how many bytes it has.
    pub ring: Option<(u64, u64)>,
    /// Whether the server told this client something that only the own character is told, and
    /// it was about the character that the client shows.
    pub own_message: bool,
}

/// Follows one game client.
pub struct Follower {
    /// Which client this is, for the book. No other client ever has the same number.
    number: u32,
    user: Sid,
    looks: ClientLooks,
    ring: RingLife,
    uid: Option<u64>,
    own_message: bool,
}

impl Follower {
    /// Follows a client of this Windows account from now on.
    pub fn new(way: Way, number: u32, user: Sid) -> Follower {
        Follower {
            number,
            user,
            looks: ClientLooks::new(way),
            ring: RingLife::new(),
            uid: None,
            own_message: false,
        }
    }

    /// What is shown of the client now.
    pub fn shown(&self) -> Shown {
        Shown {
            state: self.looks.state(),
            build: self.looks.build(),
            image: self.looks.header(),
            character: self.uid,
            hero: self.looks.record(),
            ring: self.ring.place(),
            own_message: self.own_message,
        }
    }

    /// [`Follower::step_with`], where a search for the receive buffer is over before this comes
    /// back.
    pub fn step(
        &mut self,
        now: u64,
        time: u64,
        source: &dyn Source,
        memory: &dyn Memory,
        books: &Books,
    ) -> bool {
        self.step_with(now, time, source, memory, &mut Here::new(memory), books)
    }

    /// Reads what is due, and says whether the user's book, or which of their characters are
    /// online, changed. Call it ten times a second. `now` counts milliseconds and never goes
    /// back. `time` is the time of day in seconds since 1970, for the book.
    ///
    /// The memory of the record is read first and the messages after it, but the messages go
    /// into the book first. So a message that came before a look is in the book before it.
    ///
    /// The record is read once a second, and another character may come in between. So when
    /// there are messages, it is read again after them: they count only when the character
    /// that the last look showed is still there. Otherwise nobody can say whose they are.
    ///
    /// `searcher` makes the searches for the receive buffer. They may take long.
    pub fn step_with(
        &mut self,
        now: u64,
        time: u64,
        source: &dyn Source,
        memory: &dyn Memory,
        searcher: &mut dyn Searcher,
        books: &Books,
    ) -> bool {
        let learned = self.looks.step(now, source);
        let same = self.looks.character() == self.uid;
        let mut changed = false;
        if !same {
            changed |= self.leave(books);
            self.uid = self.looks.character();
        }
        // Nothing is read of a build that is not known, or of a client that was stopped.
        if self.looks.build().is_none() || self.looks.state() == State::Stopped {
            self.ring.let_go();
            return changed;
        }
        let in_world = self.looks.state() == State::Reading;
        let heard = self.ring.step_with(now, in_world, memory, searcher);
        if let Some(uid) = self.uid {
            if heard.missed {
                books.missed(&self.user, uid);
            }
            let any = same && heard.frames.iter().any(|frame| !frame.backlog);
            if any && !self.looks.still_there(source) {
                // The next step looks at once.
                self.looks.rest();
                self.leave(books);
                return true;
            }
            // Whose the messages around a change of characters are, nobody can say.
            let live = heard.frames.iter().filter(|frame| same && !frame.backlog);
            for frame in live {
                if self.is_of_another(frame, uid) {
                    self.looks.stop();
                    self.ring.let_go();
                    self.leave(books);
                    return true;
                }
                let events = event(u32::from(frame.number), &frame.payload, Some(uid));
                if !events.is_empty() {
                    let map = self.looks.map();
                    changed |= books.heard(&self.user, uid, &events, time, map);
                }
            }
        }
        if let Some(seen) = learned.and_then(|learned| learned.seen) {
            changed |= books.look(&self.user, self.number, &seen, time);
        }
        changed
    }

    /// The client is followed no longer, or not for now. Says whether a character went offline.
    pub fn end(&mut self, books: &Books) -> bool {
        self.looks.rest();
        self.ring.let_go();
        self.leave(books)
    }

    /// The character is no longer in this client.
    fn leave(&mut self, books: &Books) -> bool {
        self.own_message = false;
        let was_there = self.uid.take().is_some();
        if was_there {
            books.gone(&self.user, self.number);
        }
        was_there
    }

    /// Whether the message says something of another character that only the own one is told.
    /// Notes it when it says such a thing of this one.
    fn is_of_another(&mut self, frame: &Frame, uid: u64) -> bool {
        let told = own_only(u32::from(frame.number), &frame.payload);
        self.own_message |= told.contains(&uid);
        told.iter().any(|&other| other != uid)
    }
}
