//! The life of one game client's receive buffer: when it is looked for, when it is read, and
//! when it is given up.
//!
//! [`RingLife::step`] is called ten times a second with the time and the client's memory. It
//! has no clock of its own.
//!
//! - The buffer is looked for while a character is in the game world. That reads much memory,
//!   so after a look that found nothing the next one waits, longer each time ([`WAITS`]). For
//!   [`AFTER_LEAVING`] after a character left the world there is none.
//! - Nothing new for [`QUIET`]: every [`CHECK_EVERY`] it is checked that the buffer is still
//!   there. A client that connects anew can have another one.
//! - Nothing new for [`SILENT`]: the buffer is retired. A retired buffer is remembered with its
//!   write position, up to [`MOST_RETIRED`] of them, and passed over until that moves.

use ccomem_core::frames::KnownNumbers;
use ccomem_core::mem::Memory;
use ccomem_core::ring::{check, locate, Frame, PollError, RingReader, RingShape, Stale};
use std::collections::VecDeque;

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
    pub fn let_go(&mut self) {
        self.reader = None;
    }

    /// Reads what is new, or looks for the buffer when that is due. `now` counts milliseconds.
    /// `in_world` says whether a character is in the game world.
    pub fn step(&mut self, now: u64, in_world: bool, memory: &dyn Memory) -> Heard {
        if self.in_world && !in_world {
            self.search_at = self.search_at.max(now.saturating_add(AFTER_LEAVING));
        }
        self.in_world = in_world;
        let mut missed = false;
        if self.reader.is_none() {
            if !in_world || now < self.search_at || !self.search(now, memory) {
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

    /// Looks for the buffer. Says whether there is one to read now.
    fn search(&mut self, now: u64, memory: &dyn Memory) -> bool {
        let stale: Stale = self.retired.iter().copied().collect();
        let known = KnownNumbers::plausible();
        let found = locate(memory, &self.shape, &known, self.hint, &stale);
        if let Ok(Some(located)) = found {
            self.hint = Some(located.start);
            self.misses = 0;
            self.reader = RingReader::new(self.shape, located.start, now);
            return self.reader.is_some();
        }
        let [.., longest] = WAITS;
        let wait = WAITS.get(self.misses).copied().unwrap_or(longest);
        self.misses = self.misses.saturating_add(1);
        self.search_at = now.saturating_add(wait);
        false
    }
}
