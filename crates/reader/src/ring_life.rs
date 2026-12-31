//! The life of one game client's receive buffer: when it is looked for, when it is read, and
//! when it is given up.
//!
//! [`RingLife::step`] is called ten times a second with the time and the client's memory. It
//! has no clock of its own.
//!
//! - The buffer is looked for while a character is in the game world. That reads much memory,
//!   so after a look that found nothing the next one waits, longer each time ([`WAITS`]). For
//!   [`AFTER_LEAVING`] after a character left the world there is none.
//! - A search can take many seconds. So a [`Searcher`] makes it, on another thread if it likes,
//!   and the steps go on meanwhile. When the character leaves, the search is given up.
//! - Nothing new for [`QUIET`]: every [`CHECK_EVERY`] it is checked that the buffer is still
//!   there. A client that connects anew can have another one.
//! - Nothing new for [`SILENT`]: the buffer is retired. A retired buffer is remembered with its
//!   write position, up to [`MOST_RETIRED`] of them, and passed over until that moves.

use ccomem_core::frames::KnownNumbers;
use ccomem_core::mem::{MemError, Memory, Region, RegionFilter, Wiped};
use ccomem_core::ring::{check, locate, Frame, PollError, RingReader, RingShape, Stale};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// After so many milliseconds without a new byte the buffer is retired.
pub const SILENT: u64 = 25_000;

/// After so many it is checked again and again.
pub const QUIET: u64 = 15_000;

/// How long between two such checks.
pub const CHECK_EVERY: u64 = 5_000;

/// How long no buffer is looked for after a character left the game world.
pub const AFTER_LEAVING: u64 = 5_000;

/// How many retired buffers are remembered.
pub const MOST_RETIRED: usize = 16;

/// How long to wait after the first look that found nothing, the second, and so on. The last
/// one counts for all that follow.
pub const WAITS: [u64; 4] = [10_000, 20_000, 40_000, 60_000];

/// What one step gave.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// The messages that came since the step before, oldest first.
    pub frames: Vec<Frame>,
    /// Whether messages may have been missed before these.
    pub missed: bool,
}

/// One search for the receive buffer, with all that it has to know.
#[derive(Debug)]
pub struct Search {
    shape: RingShape,
    hint: Option<u64>,
    stale: Stale,
    given_up: Arc<AtomicBool>,
}

impl Search {
    /// Searches this memory. Gives the address of the buffer's first byte. `None` when none was
    /// found, and soon after nobody wants to know any more.
    pub fn run(&self, memory: &dyn Memory) -> Option<u64> {
        let memory = Wanted {
            memory,
            given_up: &self.given_up,
        };
        let known = KnownNumbers::plausible();
        let found = locate(&memory, &self.shape, &known, self.hint, &self.stale);
        found.ok().flatten().map(|located| located.start)
    }
}

/// A client's memory, as long as the search is wanted. Then every read answers as if the client
/// had ended.
struct Wanted<'a> {
    memory: &'a dyn Memory,
    given_up: &'a AtomicBool,
}

impl Wanted<'_> {
    fn ask(&self) -> Result<&dyn Memory, MemError> {
        match self.given_up.load(Ordering::Relaxed) {
            true => Err(MemError::Gone),
            false => Ok(self.memory),
        }
    }
}

impl Memory for Wanted<'_> {
    fn read(&self, addr: u64, len: usize) -> Result<Wiped, MemError> {
        self.ask()?.read(addr, len)
    }

    fn regions(&self, want: RegionFilter) -> Result<Vec<Region>, MemError> {
        self.ask()?.regions(want)
    }
}

/// What makes the searches of one client, one at a time.
pub trait Searcher {
    /// Takes up a search. No other one is under way.
    fn begin(&mut self, search: Search);

    /// What [`Search::run`] gave, once, when it is over. `None` while it goes on. A search that
    /// could not be made found nothing.
    fn outcome(&mut self) -> Option<Option<u64>>;
}

/// Makes each search at once. Whoever steps waits for it.
pub struct Here<'a> {
    memory: &'a dyn Memory,
    found: Option<Option<u64>>,
}

impl<'a> Here<'a> {
    /// Searches this memory.
    pub fn new(memory: &'a dyn Memory) -> Here<'a> {
        Here {
            memory,
            found: None,
        }
    }
}

impl Searcher for Here<'_> {
    fn begin(&mut self, search: Search) {
        self.found = Some(search.run(self.memory));
    }

    fn outcome(&mut self) -> Option<Option<u64>> {
        self.found.take()
    }
}

/// The receive buffer of one game client.
#[derive(Debug, Default)]
pub struct RingLife {
    shape: RingShape,
    reader: Option<RingReader>,
    /// Where the buffer was found last.
    hint: Option<u64>,
    /// Each with its write position, the one retired first at the front.
    retired: VecDeque<(u64, u64)>,
    in_world: bool,
    /// The search that is under way. Setting it gives that search up.
    searching: Option<Arc<AtomicBool>>,
    /// No buffer is looked for before this time.
    search_at: u64,
    /// How many looks in a row found nothing.
    misses: usize,
    /// When a quiet buffer was checked last.
    checked: u64,
}

impl RingLife {
    /// The life of a buffer that was not looked for yet.
    pub fn new() -> RingLife {
        RingLife::default()
    }

    /// Whether a buffer is being read.
    pub fn found(&self) -> bool {
        self.reader.is_some()
    }

    /// Where the buffer that is being read lies: its first byte, and how many bytes it has.
    pub fn place(&self) -> Option<(u64, u64)> {
        let reader = self.reader.as_ref()?;
        Some((reader.stats().start, self.shape.size as u64))
    }

    /// Reads no longer. Where the buffer was is remembered, so finding it again is cheap.
    /// A search that is under way is given up.
    pub fn let_go(&mut self) {
        self.reader = None;
        self.end_search();
    }

    /// Nobody wants to know any more what the search under way finds.
    fn end_search(&self) {
        if let Some(given_up) = &self.searching {
            given_up.store(true, Ordering::Relaxed);
        }
    }

    /// [`RingLife::step_with`], where a search is over before this comes back.
    pub fn step(&mut self, now: u64, in_world: bool, memory: &dyn Memory) -> Heard {
        self.step_with(now, in_world, memory, &mut Here::new(memory))
    }

    /// Reads what is new, or looks for the buffer when that is due. `now` counts milliseconds.
    /// `in_world` says whether a character is in the game world. It never waits for a search,
    /// unless `searcher` does. It is the same one every time.
    pub fn step_with(
        &mut self,
        now: u64,
        in_world: bool,
        memory: &dyn Memory,
        searcher: &mut dyn Searcher,
    ) -> Heard {
        if self.in_world && !in_world {
            self.search_at = self.search_at.max(now.saturating_add(AFTER_LEAVING));
            self.end_search();
        }
        self.in_world = in_world;
        let mut missed = false;
        if self.reader.is_none() {
            if !self.search(now, searcher) {
                return Heard::default();
            }
            missed = true;
        }
        let Some(reader) = &mut self.reader else {
            return Heard::default();
        };
        let polled = match reader.poll(memory, now) {
            Ok(polled) => polled,
            Err(PollError::Moved) => {
                self.give_up(now.saturating_add(1_000));
                return Heard {
                    missed: true,
                    ..Heard::default()
                };
            }
            // The next poll goes on where this one would have. If it never does, the buffer
            // is quiet, and then the check fails.
            Err(PollError::Memory(_)) => Default::default(),
        };
        missed |= polled.lost > 0;
        let stats = reader.stats();
        let quiet = now.saturating_sub(stats.last_moved);
        if quiet >= SILENT {
            if let Some(write) = stats.write {
                self.retired.retain(|(start, _)| *start != stats.start);
                self.retired.push_back((stats.start, write as u64));
                if self.retired.len() > MOST_RETIRED {
                    self.retired.pop_front();
                }
            }
            self.give_up(now);
            missed = true;
        } else if quiet >= QUIET && now.saturating_sub(self.checked) >= CHECK_EVERY {
            self.checked = now;
            if !check(memory, &self.shape, stats.start) {
                self.give_up(now);
                missed = true;
            }
        }
        Heard {
            frames: polled.frames,
            missed,
        }
    }

    /// The buffer is no longer there, or no longer used. Another one is looked for at `again`.
    fn give_up(&mut self, again: u64) {
        self.reader = None;
        self.misses = 0;
        self.search_at = self.search_at.max(again);
    }

    /// Begins a search when one is due, and takes what it found when it is over. Says whether
    /// there is a buffer to read now.
    fn search(&mut self, now: u64, searcher: &mut dyn Searcher) -> bool {
        if self.searching.is_none() {
            if !self.in_world || now < self.search_at {
                return false;
            }
            let given_up = Arc::new(AtomicBool::new(false));
            self.searching = Some(Arc::clone(&given_up));
            searcher.begin(Search {
                shape: self.shape,
                hint: self.hint,
                stale: self.retired.iter().copied().collect(),
                given_up,
            });
        }
        let Some(found) = searcher.outcome() else {
            return false;
        };
        let given_up = self.searching.take();
        if given_up.is_some_and(|given_up| given_up.load(Ordering::Relaxed)) {
            return false;
        }
        if let Some(start) = found {
            self.hint = Some(start);
            self.misses = 0;
            // It counts as alive from now on, however long the search was.
            self.reader = RingReader::new(self.shape, start, now);
            return self.reader.is_some();
        }
        let [.., longest] = WAITS;
        let wait = WAITS.get(self.misses).copied().unwrap_or(longest);
        self.misses = self.misses.saturating_add(1);
        self.search_at = now.saturating_add(wait);
        false
    }
}
