//! The client's receive buffer: where the messages that the game client
//! has already received lie in its memory, and how to take each of them
//! from there once.
//!
//! The client keeps the bytes that arrive from the game server in one
//! buffer of a fixed size. It puts them there in the order they arrive.
//! When it reaches the end of the buffer it goes on at the start, over the
//! oldest bytes: the buffer is a ring. The bytes are frames, back to back
//! (see [`crate::frames`]). A frame that does not fit before the end of the
//! buffer goes on at its start.
//!
//! Around the buffer the client keeps a few numbers. With `start` as the
//! address of the buffer's first byte:
//!
//! ```text
//! start - 12               u64   a Windows handle: the client's connection
//! start - 4                u32   1 while the client is connected
//! start                    the buffer: `size` bytes
//! start + write_field - 8  u64   0
//! start + write_field      u64   the write position: where in the buffer
//!                                the next byte goes, 0 to size - 1
//! ```
//!
//! [`RingShape`] holds the numbers of this picture. Its default is the shape
//! that was measured in the game.
//!
//! Reading the buffer from where the last look stopped, up to the write
//! position, gives every frame once and in order. The buffer takes seconds
//! to fill, so a reader that looks ten times a second does not fall behind.
//!
//! - [`locate`] finds the buffer in a client's memory by what is in it.
//! - [`check`] and [`confirm`] say whether an address still holds it.
//! - [`RingReader`] gives the frames, each one once: see
//!   [`RingReader::poll`].
//!
//! Nothing here reads memory by itself: every function is handed a
//! [`Memory`]. Nothing here looks at a clock: the caller says what time it
//! is. No bytes in a client's memory make a function here panic.
//!
//! ```
//! use ccomem_core::frames::KnownNumbers;
//! use ccomem_core::mem::Memory;
//! use ccomem_core::ring::{self, PollError, RingReader, RingShape, Stale};
//!
//! /// Finds the buffer and takes what is in it. `None`: no buffer here.
//! fn first_look(memory: &dyn Memory, now: u64) -> Result<Option<usize>, PollError> {
//!     let shape = RingShape::default();
//!     let known = KnownNumbers::plausible();
//!     let Some(found) = ring::locate(memory, &shape, &known, None, &Stale::new())? else {
//!         return Ok(None);
//!     };
//!     let Some(mut reader) = RingReader::new(shape, found.start, now) else {
//!         return Ok(None);
//!     };
//!     let polled = reader.poll(memory, now)?;
//!     Ok(Some(polled.frames.len()))
//! }
//! ```

#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic
    )
)]

use std::collections::BTreeMap;
use std::fmt;

use crate::frames::{self, KnownNumbers, HEADER};
use crate::mem::{self, MemError, Memory, RegionFilter, Wiped};
use crate::pb::Stretches;

/// The numbers that describe the receive buffer and the frames in it. They
/// are in one place so that they can come from a data file later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingShape {
    /// The length of the buffer in bytes.
    pub size: usize,
    /// Where the write position is kept: this many bytes after the buffer's
    /// first byte. Eight bytes before it lies a number that is always 0.
    pub write_field: usize,
    /// The longest frame that is believed inside the buffer, in bytes.
    pub max_frame: usize,
    /// The lowest message number that is believed inside the buffer.
    pub min_number: u16,
    /// The highest message number that is believed inside the buffer.
    ///
    /// The range is wide on purpose. A message of a kind nobody has listed
    /// yet is still read. Bytes that are no frame at all mostly have a
    /// number far outside it.
    pub max_number: u16,
}

impl Default for RingShape {
    /// The shape that was measured in the game: a buffer of 64 KiB with its
    /// write position 12 bytes after its end, frames of at most 16 KiB, and
    /// message numbers from 1000 to 30000.
    fn default() -> RingShape {
        RingShape {
            size: 0x1_0000,
            write_field: 0x1_000C,
            max_frame: 0x4000,
            min_number: 1000,
            max_number: 30_000,
        }
    }
}

impl RingShape {
    /// The longest buffer that this code reads: 16 MiB.
    pub const MAX_SIZE: usize = 1 << 24;

    /// The farthest that the write position may be kept after the end of
    /// the buffer, in bytes.
    pub const MAX_GAP: usize = 0x1000;

    /// Whether a buffer of this shape can be read at all.
    ///
    /// `size` must be from 1 to [`RingShape::MAX_SIZE`]. `write_field` must
    /// leave room for the number before it, so it is at least `size + 8`,
    /// and at most `size` + [`RingShape::MAX_GAP`]. Every function of this
    /// module finds nothing with a shape that is not usable.
    pub fn usable(&self) -> bool {
        (1..=RingShape::MAX_SIZE).contains(&self.size)
            && self.write_field >= self.size + 8
            && self.write_field <= self.size + RingShape::MAX_GAP
    }
}

/// How many frames must lead up to the write position for an address to be
/// believed to hold the buffer.
pub const MIN_FRAMES: usize = 8;

/// Buffers that are known to have gone silent. For each: the address of its
/// first byte, and the write position it had when it went silent.
///
/// A client that connects again leaves its old buffer where it was. That
/// buffer has the right shape and holds real frames, but nothing is written
/// to it any more. It counts for nothing until its write position has
/// moved.
pub type Stale = BTreeMap<u64, u64>;

/// The length of the frame whose header lies at `at`, when that header is
/// plausible: a length from 4 to the shape's longest frame that is also less
/// than the buffer's size (a longer one can never lie in it whole), and a
/// message number in the shape's range. `None` when it is not, and when
/// fewer than four bytes lie at `at`.
///
/// A length of 4 is a frame with an empty payload. This check is wider than
/// the one in [`crate::frames`], because here the place of the frame is
/// known already.
pub fn header_ok(shape: &RingShape, bytes: &[u8], at: usize) -> Option<usize> {
    let (length, number) = frames::header_at(bytes, at)?;
    let believed = (HEADER..=shape.max_frame).contains(&length)
        && length < shape.size
        && (shape.min_number..=shape.max_number).contains(&number);
    believed.then_some(length)
}

/// How many frames at the start of a chain are looked into, to see whether
/// they hold protobuf.
const SAMPLE: usize = 64;

/// Where the frames start that lead up to the end of `linear`, oldest
/// first.
///
/// `linear` is the buffer laid out straight: from the write position to the
/// end, then from the start to the write position. So its end is where the
/// client wrote last, and the frames that are still whole end exactly
/// there. Its beginning is the oldest part, where the newest bytes have
/// been written over a frame.
///
/// A place is a good start when the frame there is followed, length by
/// length, by frames up to exactly the end. Of the good starts the first
/// one wins whose own frame holds protobuf, and of whose first 64 frames
/// at least nine in ten hold protobuf. What is left of a frame that was
/// written over can look like a header. Those two rules keep such a place
/// from counting as the start.
///
/// An empty list when no such chain is there. The time this takes goes by the
/// length of `linear`, whatever its bytes are.
pub fn chain_from_end(shape: &RingShape, linear: &[u8]) -> Vec<usize> {
    let end = linear.len();
    // For every place: the length of the frame there, when frames lead from
    // it up to exactly the end. 0 when they do not. It is filled in from
    // the end, because a place is good when the place after its frame is.
    let mut good = vec![0_u16; end + 1];
    let mut any = false;
    for at in (0..end.saturating_sub(HEADER - 1)).rev() {
        let Some(length) = header_ok(shape, linear, at) else {
            continue;
        };
        let next = at + length;
        let leads_on = next == end || good.get(next).is_some_and(|&length| length != 0);
        if let (true, Some(slot), Ok(length)) = (leads_on, good.get_mut(at), u16::try_from(length))
        {
            *slot = length;
            any = true;
        }
    }
    if !any {
        return Vec::new();
    }
    let length_at = |at: usize| good.get(at).copied().map_or(0, usize::from);
    let mut messages = Stretches::new(linear);
    // Many places lead to the same frames. So the answer for each is kept.
    let mut answers = vec![None; end];
    let mut holds_protobuf = |at: usize, length: usize| {
        let mut ask = || messages.count(at + HEADER, at + length).is_some();
        match answers.get_mut(at) {
            Some(kept) => *kept.get_or_insert_with(ask),
            None => ask(),
        }
    };

    for start in 0..end {
        let length = length_at(start);
        if length == 0 || !holds_protobuf(start, length) {
            continue;
        }
        // The first frames of the chain from here: how many hold protobuf.
        let mut sampled = 0;
        let mut parsed = 0;
        let mut at = start;
        while at < end && sampled < SAMPLE {
            let length = length_at(at);
            if length == 0 {
                break;
            }
            parsed += usize::from(holds_protobuf(at, length));
            sampled += 1;
            at += length;
        }
        if 10 * parsed >= 9 * sampled {
            let mut chain = Vec::new();
            let mut at = start;
            while at < end {
                let length = length_at(at);
                if length == 0 {
                    break;
                }
                chain.push(at);
                at += length;
            }
            return chain;
        }
    }
    Vec::new()
}

/// The buffer laid out straight: from the write position to the end, then
/// from the start to the write position.
fn straightened(ring: &[u8], write: usize) -> Wiped {
    let (newest, oldest) = ring.split_at_checked(write).unwrap_or((ring, &[]));
    Wiped::from([oldest, newest].concat())
}

/// The address `by` bytes after `addr`. `None` when there is no such
/// address.
fn offset(addr: u64, by: usize) -> Option<u64> {
    addr.checked_add(u64::try_from(by).ok()?)
}

/// The u32 that is stored at `at`, low byte first.
fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..)?.first_chunk::<4>()?;
    Some(u32::from_le_bytes(*four))
}

/// The u64 that is stored at `at`, low byte first.
fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    let eight = bytes.get(at..)?.first_chunk::<8>()?;
    Some(u64::from_le_bytes(*eight))
}

/// The numbers around a buffer that [`check`] looks at.
struct Around {
    /// 1 while the client is connected.
    mark: u32,
    /// The number before the write position. It is 0.
    zero: u64,
    /// The write position, as it is stored.
    write: u64,
}

impl Around {
    /// Reads the numbers around `start`. An error when one of their bytes
    /// cannot be read.
    fn read(memory: &dyn Memory, shape: &RingShape, start: u64) -> Result<Around, MemError> {
        let numbers = (|| {
            let mark_at = start.checked_sub(4)?;
            let zero_at = offset(start, shape.write_field.checked_sub(8)?)?;
            Some((mark_at, zero_at))
        })();
        let (mark_at, zero_at) = numbers.ok_or(MemError::Unreadable)?;
        let before = mem::read_whole(memory, mark_at, 4)?;
        let after = mem::read_whole(memory, zero_at, 16)?;
        let numbers = (|| {
            Some(Around {
                mark: u32_at(&before, 0)?,
                zero: u64_at(&after, 0)?,
                write: u64_at(&after, 8)?,
            })
        })();
        numbers.ok_or(MemError::Unreadable)
    }

    /// The write position, when these are the numbers of a buffer.
    fn write_position(&self, shape: &RingShape) -> Option<usize> {
        let write = usize::try_from(self.write).ok()?;
        (self.zero == 0 && write < shape.size && self.mark <= 1).then_some(write)
    }
}

/// Whether the numbers around `start` are those of a buffer: the 0 before
/// the write position, a write position inside the buffer, and a connected
/// mark of 0 or 1. It reads 20 bytes and nothing of the buffer itself.
///
/// `false` when the bytes cannot be read, for whatever reason.
pub fn check(memory: &dyn Memory, shape: &RingShape, start: u64) -> bool {
    shape.usable()
        && Around::read(memory, shape, start)
            .is_ok_and(|around| around.write_position(shape).is_some())
}

/// How many frames lead up to the write position, when `start` holds a
/// buffer that is worth reading. 0 when it does not.
///
/// It is worth reading when [`check`] says yes, when it is not in `stale`
/// with the write position it has now, and when at least `min_frames`
/// frames lead up to its write position ([`MIN_FRAMES`] is the usual
/// number).
///
/// The write position is read before the buffer. So every byte before it
/// was written when the buffer is read.
///
/// An error only when the client is gone, or when the memory gives fewer
/// bytes in one read than this crate asks for.
pub fn confirm(
    memory: &dyn Memory,
    shape: &RingShape,
    start: u64,
    min_frames: usize,
    stale: &Stale,
) -> Result<usize, MemError> {
    if !shape.usable() {
        return Ok(0);
    }
    let around = match Around::read(memory, shape, start) {
        Ok(around) => around,
        // A client that has ended has no memory to look at: that is an
        // error, not "no buffer here".
        Err(MemError::Gone) => return Err(MemError::Gone),
        Err(_) => return Ok(0),
    };
    let Some(write) = around.write_position(shape) else {
        return Ok(0);
    };
    if stale.get(&start) == Some(&around.write) {
        return Ok(0);
    }
    let ring = mem::read_filled(memory, start, shape.size)?;
    let frames = chain_from_end(shape, &straightened(&ring, write)).len();
    Ok(if frames >= min_frames { frames } else { 0 })
}

/// A buffer that [`locate`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Located {
    /// The address of the buffer's first byte.
    pub start: u64,
    /// How many frames were seen when it was found. With a hint that held:
    /// the frames that lead up to the write position. Without: the frames
    /// of the run that led to the buffer.
    pub frames: usize,
}

/// Finds the receive buffer in a client's memory.
///
/// With a `hint`, the address where the buffer was before, that address is
/// looked at first with [`confirm`]. When it still holds the buffer,
/// nothing else is read.
///
/// Without a hint, or when the hint no longer holds, the buffer is found by
/// what is in it: it is the place in memory where the most frames lie back
/// to back. Every private read-write region that is at least as long as the
/// buffer is read once, 64 KiB at a time. Regions of other kinds are not
/// read at all. Where enough places look like the header of a frame with a
/// number from `known`, the runs of frames are worked out
/// ([`frames::find_runs`]). The twelve longest runs are then looked at, the
/// longest first: the numbers around the buffer must be there
/// ([`derive_start`]) and the frames must lead up to the write position
/// ([`confirm`]).
///
/// The memory is asked again before each address that is judged, and only so
/// many are judged. So the end of the client is noticed soon, whatever lies
/// in its memory.
///
/// Buffers in `stale` are passed over while their write position is the one
/// noted there.
///
/// `None` when memory holds no such buffer. An error when the client is
/// gone.
pub fn locate(
    memory: &dyn Memory,
    shape: &RingShape,
    known: &KnownNumbers,
    hint: Option<u64>,
    stale: &Stale,
) -> Result<Option<Located>, MemError> {
    if !shape.usable() {
        return Ok(None);
    }
    if let Some(hint) = hint {
        let frames = confirm(memory, shape, hint, MIN_FRAMES, stale)?;
        if frames > 0 {
            return Ok(Some(Located {
                start: hint,
                frames,
            }));
        }
    }
    let size = shape.size as u64;
    // The silent buffers. Several runs mostly lie in one buffer, and a silent
    // buffer can hold the longest of all. So the runs in those that are
    // known are not counted, and the twelve tries reach a living buffer
    // behind any number of silent ones.
    let mut silent = Vec::new();
    for (&start, &write) in stale {
        match Around::read(memory, shape, start) {
            Ok(around) if around.write == write => silent.push(start),
            Err(MemError::Gone) => return Err(MemError::Gone),
            _ => {}
        }
    }
    let mut left = MOST_JUDGED;
    for (frames, inside) in sweep(memory, shape, known, SWEEP_ROUND, &silent)? {
        let in_silent = |&start: &u64| start <= inside && inside - start < size;
        if silent.iter().any(in_silent) {
            continue;
        }
        if let Some(start) =
            derive_start_noting(memory, shape, inside, stale, &mut silent, &mut left)?
        {
            return Ok(Some(Located { start, frames }));
        }
    }
    Ok(None)
}

/// Given an address somewhere inside the buffer, the address of the
/// buffer's first byte. `None` when no buffer lies around `inside`.
///
/// Every address that the buffer could start at is tried, four bytes apart.
/// It is the start when the numbers around it fit: the 0 and a write
/// position inside the buffer after it; before it a connected mark of 0 or
/// 1 and a handle that is not 0, is below 2^32 and is a multiple of 4. The
/// frames must also lead up to the write position, as in [`confirm`].
pub fn derive_start(
    memory: &dyn Memory,
    shape: &RingShape,
    inside: u64,
    stale: &Stale,
) -> Result<Option<u64>, MemError> {
    let mut left = MOST_JUDGED;
    derive_start_noting(memory, shape, inside, stale, &mut Vec::new(), &mut left)
}

/// [`derive_start`], and notes in `silent` the start of every buffer around
/// `inside` that `stale` says is silent. Every address that is judged is
/// taken off `left`, and it ends where nothing is left.
fn derive_start_noting(
    memory: &dyn Memory,
    shape: &RingShape,
    inside: u64,
    stale: &Stale,
    silent: &mut Vec<u64>,
    left: &mut usize,
) -> Result<Option<u64>, MemError> {
    if !shape.usable() {
        return Ok(None);
    }
    let size = shape.size as u64;
    // A buffer starts at a multiple of 4, because the numbers before it are
    // eight and four bytes long. `inside` is the address of a frame and can
    // be anything, so the lowest address to look from is rounded down.
    let low = inside.saturating_sub(size + 0x40) & !3;
    let data = mem::read_filled(memory, low, shape.size + shape.write_field + 0x80)?;
    for at in (0x10..shape.size + 0x48).step_by(4) {
        let field = at + shape.write_field;
        let (Some(zero), Some(write)) = (u64_at(&data, field - 8), u64_at(&data, field)) else {
            break;
        };
        if zero != 0 || write >= size {
            continue;
        }
        let (Some(handle), Some(mark)) = (u64_at(&data, at - 12), u32_at(&data, at - 4)) else {
            continue;
        };
        if mark > 1 || handle == 0 || handle >= 1 << 32 || handle & 3 != 0 {
            continue;
        }
        let Some(start) = offset(low, at) else {
            break;
        };
        if start > inside || inside - start >= size {
            continue;
        }
        if stale.get(&start) == Some(&write) {
            if !silent.contains(&start) {
                silent.push(start);
            }
            continue;
        }
        // To judge it takes a moment, and thousands of addresses can have
        // fitting numbers. So the memory is asked whether the client is still
        // there. What stands at the address does not matter here.
        let Some(one_less) = left.checked_sub(1) else {
            break;
        };
        *left = one_less;
        if memory.read(start - 4, 4) == Err(MemError::Gone) {
            return Err(MemError::Gone);
        }
        // It is judged on the bytes in hand first. Only what passes costs
        // more reads.
        let (Some(ring), Ok(write)) = (data.get(at..at + shape.size), usize::try_from(write))
        else {
            break;
        };
        if chain_from_end(shape, &straightened(ring, write)).len() >= MIN_FRAMES
            && confirm(memory, shape, start, MIN_FRAMES, stale)? > 0
        {
            return Ok(Some(start));
        }
    }
    Ok(None)
}

/// How many addresses one search judges at most: those where the numbers of a
/// buffer fit, so that its bytes are looked into.
///
/// It is wide enough because a search in a running game meets dozens of them.
/// The numbers of two such addresses cannot lie closer than 12 bytes, so there
/// are at most 5,462 around one run, and this is three times as many.
const MOST_JUDGED: usize = 16_384;

/// How many bytes one round of the sweep reads before the regions are
/// listed again: 64 MiB.
const SWEEP_ROUND: u64 = 64 << 20;

/// The sweep looks at memory in stretches of this many bytes: 64 KiB.
const BIN: usize = 0x1_0000;

/// With each stretch, this many bytes before and after it are looked at
/// too, so that a run is not missed because it lies across two stretches.
const BIN_MARGIN: usize = 0x100;

/// How many places in a stretch must look like the header of a frame for
/// the stretch to be worth working out its runs. The buffer has a few
/// thousand such places. Other memory has a handful.
const MIN_HITS: usize = 48;

/// The longest frame whose header counts as such a place, in bytes.
const HIT_MAX_FRAME: usize = 1024;

/// A piece of memory shorter than this is not looked into.
const MIN_PIECE: u64 = 4096;

/// How many of the longest runs are looked at.
const MAX_TRIES: usize = 12;

/// Reads every region that could hold the buffer and gives the longest runs
/// of frames in them: for each its number of frames and the address of its
/// first frame, the longest first, twelve at most.
///
/// The regions are read in the order of their addresses, in rounds of
/// `round` bytes. For every round the regions are listed anew, and the
/// round goes on where the one before stopped. A piece of which not one
/// byte can be read does not count towards the round.
///
/// Runs in a buffer that starts at one of the addresses in `silent` are left
/// out.
fn sweep(
    memory: &dyn Memory,
    shape: &RingShape,
    known: &KnownNumbers,
    round: u64,
    silent: &[u64],
) -> Result<Vec<(usize, u64)>, MemError> {
    let mut best = Vec::new();
    if !shape.usable() || round == 0 {
        return Ok(best);
    }
    let want = RegionFilter::private_read_write(shape.size as u64, u64::MAX);
    let size = shape.size as u64;
    let mut found = |frames: usize, addr: u64| {
        let holds = |&start: &u64| start <= addr && addr - start < size;
        if !silent.iter().any(holds) {
            offer(&mut best, frames, addr);
        }
    };
    // Where the round before stopped.
    let mut after = 0_u64;
    loop {
        let mut regions = memory.regions(want)?;
        regions.retain(|region| want.passes(region));
        regions.sort_by_key(|region| region.base);
        let mut read_in_round = 0_u64;
        let mut stopped_at = None;
        // Nothing below this address is read again, whatever the list says.
        let mut reached = after;
        'regions: for region in &regions {
            let end = region.base.saturating_add(region.size);
            let mut pos = region.base.max(reached);
            while pos < end {
                let room = round.saturating_sub(read_in_round);
                if room == 0 {
                    stopped_at = Some(pos);
                    break 'regions;
                }
                let len = (end - pos).min(room);
                if sweep_piece(memory, known, pos, len, &mut found)? {
                    read_in_round += len;
                }
                pos += len;
                reached = pos;
            }
        }
        match stopped_at {
            Some(pos) => after = pos,
            None => return Ok(best),
        }
    }
}

/// Looks through the `len` bytes at `addr`, one stretch of [`BIN`] bytes
/// after the other, and gives `found` the number of frames and the first
/// address of each run of frames in it. Says whether any byte of the piece could be read.
fn sweep_piece(
    memory: &dyn Memory,
    known: &KnownNumbers,
    addr: u64,
    len: u64,
    found: &mut dyn FnMut(usize, u64),
) -> Result<bool, MemError> {
    let mut any_read = false;
    let mut read_block = |at: u64| -> Result<Wiped, MemError> {
        let want = usize::try_from(len.saturating_sub(at)).map_or(BIN, |left| left.min(BIN));
        let (bytes, missing) = mem::read_filled_counted(memory, addr.saturating_add(at), want)?;
        any_read |= missing < bytes.len();
        Ok(bytes)
    };

    // The stretch that is looked at, how far into the piece it starts, and
    // the last bytes of the stretch before it.
    let mut current = read_block(0)?;
    let mut current_at = 0_u64;
    let mut tail = Wiped::default();
    loop {
        let next_at = current_at + current.len() as u64;
        let next = if next_at < len {
            read_block(next_at)?
        } else {
            Wiped::default()
        };
        if len >= MIN_PIECE {
            let head = next.get(..BIN_MARGIN).unwrap_or(&next);
            let window = Wiped::from([&tail[..], &current[..], head].concat());
            let is_hit = |&at: &usize| {
                frames::header_at(&window, at).is_some_and(|(length, number)| {
                    (frames::MIN_FRAME..=HIT_MAX_FRAME).contains(&length) && known.contains(number)
                })
            };
            let hits = (tail.len()..tail.len() + current.len())
                .filter(is_hit)
                .count();
            if hits >= MIN_HITS {
                let window_at = addr
                    .saturating_add(current_at)
                    .saturating_sub(tail.len() as u64);
                let runs = frames::find_runs(&window, known, MIN_FRAMES, frames::SINGLE_MIN_FIELDS);
                for run in runs {
                    let first_frame = window_at.saturating_add(run.start as u64);
                    found(run.frames.len(), first_frame);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        let keep = current.len().saturating_sub(BIN_MARGIN);
        tail = Wiped::from(current.get(keep..).unwrap_or(&[]));
        current = next;
        current_at = next_at;
    }
    Ok(any_read)
}

/// Puts a run among the longest so far, if it is one of them. They are kept
/// longest first, and of two that are equally long the one at the higher
/// address first.
fn offer(best: &mut Vec<(usize, u64)>, frames: usize, addr: u64) {
    let run = (frames, addr);
    let place = best.partition_point(|kept| *kept >= run);
    if place < MAX_TRIES {
        best.insert(place, run);
        best.truncate(MAX_TRIES);
    }
}

/// One message from the receive buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Counts the frames that one reader gave, from 1.
    pub seq: u64,
    /// The time that the caller gave to the poll that read this frame.
    pub time: u64,
    /// The message number.
    pub number: u16,
    /// The payload: the frame without its four header bytes.
    pub payload: Wiped,
    /// Whether the frame was in the buffer already when the reader looked
    /// for the first time. Such a frame is history: nobody knows when it
    /// arrived, only that it was before that look.
    pub backlog: bool,
}

/// What one poll gave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Polled {
    /// The frames that are new since the poll before, oldest first.
    pub frames: Vec<Frame>,
    /// How many bytes were passed over because no frame could be made of
    /// them. 0 as long as the reader keeps up with the client.
    pub lost: usize,
}

/// Why a poll gave nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollError {
    /// The memory could not be read. The reader has not changed: the next
    /// poll goes on where the last good one stopped.
    Memory(MemError),
    /// The write position is not inside the buffer. So this address does
    /// not hold the buffer any more, and it has to be looked for again
    /// ([`locate`]).
    Moved,
}

impl fmt::Display for PollError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PollError::Memory(error) => error.fmt(formatter),
            PollError::Moved => {
                formatter.write_str("the write position is out of range: the buffer has moved")
            }
        }
    }
}

impl std::error::Error for PollError {}

impl From<MemError> for PollError {
    fn from(error: MemError) -> PollError {
        PollError::Memory(error)
    }
}

/// What a reader has done so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    /// The address of the buffer's first byte.
    pub start: u64,
    /// Where in the buffer the next unread byte lies. `None` before the
    /// first poll that worked.
    pub pos: Option<usize>,
    /// The write position at the last poll that worked. `None` before it.
    pub write: Option<usize>,
    /// How many frames were given, backlog included.
    pub frames: u64,
    /// How many bytes the client wrote since the first poll, as far as the
    /// polls saw it.
    pub bytes: u64,
    /// How many bytes were passed over in all (see [`Polled::lost`]).
    pub lost_bytes: u64,
    /// How many times the reader had to look for the next frame.
    pub resyncs: u64,
    /// How many times the reader waited one poll at bytes that were no
    /// frame.
    pub stalls: u64,
    /// The time of the poll that last saw the write position move. Before
    /// that: the time the reader was made.
    pub last_moved: u64,
}

/// Gives the frames of one receive buffer, each of them once and in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RingReader {
    shape: RingShape,
    start: u64,
    /// Where in the buffer the next unread byte lies. As far as the reader
    /// knows, a frame starts there. `None` before the first poll.
    pos: Option<usize>,
    seq: u64,
    last_write: Option<usize>,
    bytes: u64,
    lost_bytes: u64,
    resyncs: u64,
    stalls: u64,
    /// Where the reader last waited at bytes that were no frame, and the
    /// first bytes it saw there.
    stuck: Option<(usize, Wiped)>,
    last_moved: u64,
}

impl RingReader {
    /// A reader for the buffer whose first byte is at `start`. `now` is the
    /// caller's time. `None` when the shape is not usable
    /// ([`RingShape::usable`]).
    pub fn new(shape: RingShape, start: u64, now: u64) -> Option<RingReader> {
        shape.usable().then_some(RingReader {
            shape,
            start,
            pos: None,
            seq: 0,
            last_write: None,
            bytes: 0,
            lost_bytes: 0,
            resyncs: 0,
            stalls: 0,
            stuck: None,
            last_moved: now,
        })
    }

    /// The shape of the buffer this reader reads.
    pub fn shape(&self) -> &RingShape {
        &self.shape
    }

    /// Reads what is new in the buffer.
    ///
    /// `now` is the caller's time. It is put into every frame of this
    /// poll. The unit is the caller's: milliseconds are a good choice.
    ///
    /// **The first poll** gives every frame that is in the buffer already,
    /// oldest first, marked as backlog (see [`chain_from_end`]). Reading
    /// then goes on from the write position.
    ///
    /// **Every later poll** gives the frames between the place where the
    /// poll before stopped and the write position. A frame that has not
    /// arrived whole is left for the next poll. The write position is read
    /// before the buffer, so every byte before it was written.
    ///
    /// When the bytes at the reading place are no frame, the poll stops
    /// there and counts a stall: the client may be in the middle of
    /// writing. When the next poll finds the same bytes there, they are
    /// passed over up to the next place from which frames follow each
    /// other, and their number is given as [`Polled::lost`]. This is what
    /// happens when the client wrote all the way round the buffer between
    /// two polls: bytes are lost, the loss is counted, and reading goes on
    /// in step with the client. Nothing else tells the reader that the
    /// client went round.
    ///
    /// On an error the reader has not changed.
    pub fn poll(&mut self, memory: &dyn Memory, now: u64) -> Result<Polled, PollError> {
        let size = self.shape.size;
        let field_at = offset(self.start, self.shape.write_field).ok_or(MemError::Unreadable)?;
        let field = mem::read_whole(memory, field_at, 8)?;
        let stored = u64_at(&field, 0).ok_or(MemError::Unreadable)?;
        let write = usize::try_from(stored)
            .ok()
            .filter(|&write| write < size)
            .ok_or(PollError::Moved)?;

        let Some(pos) = self.pos else {
            let ring = mem::read_whole(memory, self.start, size)?;
            let frames = self.backlog(&straightened(&ring, write), now);
            self.pos = Some(write);
            self.last_write = Some(write);
            return Ok(Polled { frames, lost: 0 });
        };

        // Everything is read before the reader changes, so that a read that
        // fails changes nothing.
        let data = if write == pos {
            Wiped::default()
        } else {
            self.unread(memory, pos, write)?
        };
        if self.last_write != Some(write) {
            let last = self.last_write.unwrap_or(write);
            self.bytes += ((write + size - last) % size) as u64;
            self.last_write = Some(write);
            self.last_moved = now;
        }
        if write == pos {
            return Ok(Polled::default());
        }

        let end = data.len();
        let mut frames = Vec::new();
        let mut lost = 0;
        let mut at = 0;
        while at + HEADER <= end {
            let length = header_ok(&self.shape, &data, at);
            if length.is_some_and(|length| at + length > end) {
                // A frame that is still arriving. The rest comes with a
                // later poll.
                break;
            }
            // A frame is believed only when what follows it can be a frame
            // too, or is not there yet.
            let whole = length.filter(|&length| {
                at + length + HEADER > end || header_ok(&self.shape, &data, at + length).is_some()
            });
            let Some(length) = whole else {
                // No frame here. Either the client is in the middle of
                // writing, or the thread is lost.
                let seen = Wiped::from(data.get(at..end.min(at + 16)).unwrap_or(&[]));
                let stuck = ((pos + at) % size, seen);
                if self.stuck.as_ref() != Some(&stuck) {
                    // The client gets one poll to finish.
                    self.stuck = Some(stuck);
                    self.stalls += 1;
                    break;
                }
                let next = resync(&self.shape, &data, at);
                lost += next - at;
                self.lost_bytes += (next - at) as u64;
                self.resyncs += 1;
                self.stuck = None;
                at = next;
                continue;
            };
            let header = frames::header_at(&data, at);
            let payload = data.get(at + HEADER..at + length);
            let (Some((_, number)), Some(payload)) = (header, payload) else {
                break;
            };
            self.seq += 1;
            frames.push(Frame {
                seq: self.seq,
                time: now,
                number,
                payload: Wiped::from(payload),
                backlog: false,
            });
            at += length;
            self.stuck = None;
        }
        self.pos = Some((pos + at) % size);
        Ok(Polled { frames, lost })
    }

    /// The frames that lead up to the end of `linear`, as backlog.
    fn backlog(&mut self, linear: &[u8], now: u64) -> Vec<Frame> {
        let mut frames = Vec::new();
        for at in chain_from_end(&self.shape, linear) {
            let Some((length, number)) = frames::header_at(linear, at) else {
                continue;
            };
            let Some(payload) = linear.get(at + HEADER..at + length) else {
                continue;
            };
            self.seq += 1;
            frames.push(Frame {
                seq: self.seq,
                time: now,
                number,
                payload: Wiped::from(payload),
                backlog: true,
            });
        }
        frames
    }

    /// The bytes of the buffer from `pos` up to `write`. When `write` is
    /// not after `pos`, they go round the end of the buffer.
    fn unread(&self, memory: &dyn Memory, pos: usize, write: usize) -> Result<Wiped, MemError> {
        let from = offset(self.start, pos).ok_or(MemError::Unreadable)?;
        if pos < write {
            return mem::read_whole(memory, from, write - pos);
        }
        let mut data = mem::read_whole(memory, from, self.shape.size.saturating_sub(pos))?;
        if write > 0 {
            data.add(&mem::read_whole(memory, self.start, write)?);
        }
        Ok(data)
    }

    /// What this reader has done so far.
    pub fn stats(&self) -> Stats {
        Stats {
            start: self.start,
            pos: self.pos,
            write: self.last_write,
            frames: self.seq,
            bytes: self.bytes,
            lost_bytes: self.lost_bytes,
            resyncs: self.resyncs,
            stalls: self.stalls,
            last_moved: self.last_moved,
        }
    }
}

/// The first place after `at` from which headers follow each other for
/// three frames, or up to exactly the end of `data`. The end of `data` when
/// there is no such place.
fn resync(shape: &RingShape, data: &[u8], at: usize) -> usize {
    let end = data.len();
    for from in at + 1..end.saturating_sub(HEADER - 1) {
        let mut next = from;
        let mut frames = 0;
        while frames < 3 {
            match header_ok(shape, data, next) {
                Some(length) if next + length <= end => {
                    next += length;
                    frames += 1;
                }
                _ => break,
            }
        }
        if frames >= 3 || (frames > 0 && next == end) {
            return from;
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::frame_bytes;
    use crate::mem::testkit::FakeMemory;
    use crate::mem::{
        Region, MAX_READ, MEM_IMAGE, MEM_MAPPED, MEM_PRIVATE, PAGE, PAGE_READONLY, PAGE_READWRITE,
    };
    use crate::pb::{self, Value};

    /// A small generator of test input (xorshift). The same seed gives the
    /// same input on every run. The seed must not be 0.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        /// A number from 0 to `bound - 1`.
        fn below(&mut self, bound: usize) -> usize {
            ((self.roll() >> 11) % bound as u64) as usize
        }

        fn bytes(&mut self, length: usize) -> Vec<u8> {
            (0..length).map(|_| (self.roll() >> 24) as u8).collect()
        }
    }

    /// The message numbers that the tests treat as known. They are made up.
    const KNOWN: [u16; 8] = [1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008];

    fn known() -> KnownNumbers {
        KNOWN.into_iter().collect()
    }

    fn frame(number: u16, payload: &[u8]) -> Vec<u8> {
        frame_bytes(number, payload).expect("a payload that fits a frame")
    }

    /// A payload of a few made-up fields, 5 to 29 bytes long.
    fn payload(dice: &mut Dice) -> Vec<u8> {
        match dice.below(4) {
            0 => pb::encode(&[(1, Value::Varint(3_000_000 + dice.below(1_000_000) as u64))]),
            1 => pb::encode(&[
                (1, Value::Varint(dice.below(500) as u64)),
                (2, Value::Bytes(b"Alpha")),
                (3, Value::Varint(10)),
            ]),
            2 => pb::encode(&[
                (1, Value::Bytes(b"Bravo")),
                (2, Value::Bytes(b"Charlie")),
                (4, Value::Fixed32(dice.roll() as u32)),
            ]),
            _ => {
                let inner = pb::encode(&[
                    (1, Value::Varint(100_000 + dice.below(50_000) as u64)),
                    (2, Value::Varint(20)),
                ]);
                pb::encode(&[
                    (1, Value::Bytes(&inner)),
                    (1, Value::Bytes(&inner)),
                    (7, Value::Varint(dice.roll())),
                ])
            }
        }
    }

    /// One message with a known number.
    fn message(dice: &mut Dice) -> (u16, Vec<u8>) {
        (KNOWN[dice.below(KNOWN.len())], payload(dice))
    }

    /// A frame of exactly `length` bytes, 8 to 100, that holds protobuf.
    fn filler(length: usize) -> (u16, Vec<u8>) {
        assert!((8..=100).contains(&length));
        (
            1001,
            pb::enc_field(1, Value::Bytes(&vec![b'x'; length - 6])),
        )
    }

    /// A frame with a good header and a payload that is not protobuf.
    fn broken(length: usize) -> Vec<u8> {
        frame(1001, &vec![0xFF; length - 4])
    }

    /// Frames laid back to back, and where each of them starts.
    fn laid(frames: &[Vec<u8>]) -> (Vec<u8>, Vec<usize>) {
        let mut bytes = Vec::new();
        let mut starts = Vec::new();
        for one in frames {
            starts.push(bytes.len());
            bytes.extend(one);
        }
        (bytes, starts)
    }

    /// `count` frames with known numbers and payloads of protobuf.
    fn good_frames(dice: &mut Dice, count: usize) -> Vec<Vec<u8>> {
        (0..count)
            .map(|_| {
                let (number, payload) = message(dice);
                frame(number, &payload)
            })
            .collect()
    }

    /// A small buffer, so that the write position comes round soon.
    fn small() -> RingShape {
        RingShape {
            size: 512,
            write_field: 524,
            max_frame: 128,
            min_number: 1000,
            max_number: 30_000,
        }
    }

    /// The handle that the stand-in client keeps before its buffer. It is
    /// made up. Like every handle, it is a multiple of 4.
    const HANDLE: u64 = 0x3A4;

    /// A stand-in for the game client: one receive buffer in a
    /// `FakeMemory`, and the writing into it.
    struct Client<'a> {
        memory: &'a FakeMemory,
        shape: RingShape,
        /// The address of the buffer's first byte.
        start: u64,
        /// The write position.
        write: usize,
        /// Every frame sent so far, as (number, payload).
        sent: Vec<(u16, Vec<u8>)>,
        /// How many bytes had been put when each of them was sent.
        sent_at: Vec<u64>,
        /// How many bytes were put in all.
        total: u64,
    }

    impl<'a> Client<'a> {
        /// Maps a region at `base` and lays an empty buffer out in it. The
        /// buffer's first byte is `lead` bytes into the region. `tail` more
        /// bytes follow the write position.
        fn roomy(
            memory: &'a FakeMemory,
            shape: RingShape,
            base: u64,
            lead: usize,
            tail: usize,
        ) -> Client<'a> {
            assert!(memory.map(base, &vec![0; lead + shape.write_field + 8 + tail]));
            Client::at(memory, shape, base + lead as u64)
        }

        fn new(memory: &'a FakeMemory, shape: RingShape, base: u64, lead: usize) -> Client<'a> {
            Client::roomy(memory, shape, base, lead, 0)
        }

        /// Lays an empty buffer out at `start`, in memory that is mapped
        /// already.
        fn at(memory: &'a FakeMemory, shape: RingShape, start: u64) -> Client<'a> {
            let client = Client {
                memory,
                shape,
                start,
                write: 0,
                sent: Vec::new(),
                sent_at: Vec::new(),
                total: 0,
            };
            client.set_handle(HANDLE);
            client.set_mark(1);
            client
        }

        /// The address where the write position is kept.
        fn write_at(&self) -> u64 {
            self.start + self.shape.write_field as u64
        }

        fn set_handle(&self, handle: u64) {
            assert!(self.memory.write(self.start - 12, &handle.to_le_bytes()));
        }

        fn set_mark(&self, mark: u32) {
            assert!(self.memory.write(self.start - 4, &mark.to_le_bytes()));
        }

        /// Sets the number before the write position, which should be 0.
        fn set_zero(&self, zero: u64) {
            assert!(self.memory.write(self.write_at() - 8, &zero.to_le_bytes()));
        }

        /// Sets the number in memory that says where the write position is.
        fn set_write_field(&self, value: u64) {
            assert!(self.memory.write(self.write_at(), &value.to_le_bytes()));
        }

        /// Puts the true write position back into memory.
        fn store_write(&self) {
            self.set_write_field(self.write as u64);
        }

        /// Lays bytes into the buffer from `at` on, round the end if need
        /// be. The write position stays.
        fn lay(&self, at: usize, bytes: &[u8]) {
            let size = self.shape.size;
            assert!(bytes.len() <= size);
            let at = at % size;
            let first = bytes.len().min(size - at);
            assert!(self.memory.write(self.start + at as u64, &bytes[..first]));
            if first < bytes.len() {
                assert!(self.memory.write(self.start, &bytes[first..]));
            }
        }

        /// Puts bytes at the write position and moves it, as the client
        /// does when bytes arrive.
        fn put(&mut self, bytes: &[u8]) {
            self.lay(self.write, bytes);
            self.write = (self.write + bytes.len()) % self.shape.size;
            self.total += bytes.len() as u64;
            self.store_write();
        }

        /// Puts one whole frame and notes it.
        fn send(&mut self, number: u16, payload: &[u8]) {
            self.sent_at.push(self.total);
            self.sent.push((number, payload.to_vec()));
            self.put(&frame(number, payload));
        }

        /// Sends frames until at least `bytes` more bytes are in.
        fn send_about(&mut self, dice: &mut Dice, bytes: usize) {
            let until = self.total + bytes as u64;
            while self.total < until {
                let (number, payload) = message(dice);
                self.send(number, &payload);
            }
        }

        /// Sends frames so that the write position comes to be `target`.
        fn send_up_to(&mut self, target: usize) {
            let size = self.shape.size;
            let mut left = (target + size - self.write) % size;
            assert!(left == 0 || left >= 8);
            while left > 0 {
                let length = if left >= 24 { 16 } else { left };
                let (number, payload) = filler(length);
                self.send(number, &payload);
                left -= length;
            }
            assert_eq!(self.write, target);
        }

        /// How many of the frames sent are still whole in the buffer, and
        /// the index of the first of them.
        fn still_whole(&self) -> (usize, usize) {
            let oldest = self.total.saturating_sub(self.shape.size as u64);
            let first = self.sent_at.partition_point(|&at| at < oldest);
            (self.sent.len() - first, first)
        }
    }

    /// A reader for a client's buffer.
    fn reader_for(client: &Client<'_>, now: u64) -> RingReader {
        RingReader::new(client.shape, client.start, now).expect("a usable shape")
    }

    /// What a poll gave, as (number, payload).
    fn pairs(frames: &[Frame]) -> Vec<(u16, Vec<u8>)> {
        frames
            .iter()
            .map(|one| (one.number, one.payload.to_vec()))
            .collect()
    }

    /// A poll that must work.
    fn poll(reader: &mut RingReader, memory: &FakeMemory, now: u64) -> Polled {
        reader.poll(memory, now).expect("memory that can be read")
    }

    // ---- The shape ----

    #[test]
    fn the_default_shape_is_the_measured_one() {
        let shape = RingShape::default();
        assert_eq!(shape.size, 65_536);
        assert_eq!(shape.write_field, 65_548);
        assert_eq!(shape.max_frame, 16_384);
        assert_eq!((shape.min_number, shape.max_number), (1000, 30_000));
        assert!(shape.usable());
        assert!(small().usable());
        assert_eq!(MIN_FRAMES, 8);
    }

    #[test]
    fn shape_needs_room_for_its_numbers() {
        let shape = |size: usize, write_field: usize| RingShape {
            size,
            write_field,
            ..RingShape::default()
        };
        let most = RingShape::MAX_SIZE;
        let gap = RingShape::MAX_GAP;
        assert_eq!((most, gap), (16 << 20, 4096));
        // The smallest and the largest there can be.
        assert!(shape(1, 9).usable());
        assert!(shape(1, 1 + gap).usable());
        assert!(shape(most, most + 8).usable());
        assert!(shape(most, most + gap).usable());
        // No buffer, or too long a one.
        assert!(!shape(0, 12).usable());
        assert!(!shape(most + 1, most + 13).usable());
        assert!(!shape(usize::MAX, usize::MAX).usable());
        // The write position too near, or too far.
        assert!(!shape(512, 519).usable());
        assert!(!shape(512, 0).usable());
        assert!(!shape(512, 512 + gap + 1).usable());
        assert!(!shape(512, usize::MAX).usable());
        // The other three numbers may be anything.
        let odd = RingShape {
            max_frame: 0,
            min_number: 9,
            max_number: 3,
            ..small()
        };
        assert!(odd.usable());
    }

    // ---- One header ----

    #[test]
    fn header_believed_by_length_and_number() {
        let shape = RingShape::default();
        let header = |length: u16, number: u16| {
            let mut bytes = length.to_le_bytes().to_vec();
            bytes.extend(number.to_le_bytes());
            bytes
        };
        // The length: from 4, a frame with no payload, to the longest
        // frame.
        assert_eq!(header_ok(&shape, &header(0, 1001), 0), None);
        assert_eq!(header_ok(&shape, &header(3, 1001), 0), None);
        assert_eq!(header_ok(&shape, &header(4, 1001), 0), Some(4));
        assert_eq!(header_ok(&shape, &header(0x4000, 1001), 0), Some(0x4000));
        assert_eq!(header_ok(&shape, &header(0x4001, 1001), 0), None);
        assert_eq!(header_ok(&shape, &header(0xFFFF, 1001), 0), None);
        // The number: from 1000 to 30000.
        assert_eq!(header_ok(&shape, &header(8, 0), 0), None);
        assert_eq!(header_ok(&shape, &header(8, 999), 0), None);
        assert_eq!(header_ok(&shape, &header(8, 1000), 0), Some(8));
        assert_eq!(header_ok(&shape, &header(8, 30_000), 0), Some(8));
        assert_eq!(header_ok(&shape, &header(8, 30_001), 0), None);
        assert_eq!(header_ok(&shape, &header(8, 0xFFFF), 0), None);

        // Anywhere in the bytes. The frame itself need not be there.
        let bytes = [vec![0xFF; 5], header(12, 2000), vec![0; 3]].concat();
        assert_eq!(header_ok(&shape, &bytes, 5), Some(12));
        assert_eq!(header_ok(&shape, &bytes, 4), None);
        assert_eq!(header_ok(&shape, &bytes, 6), None);
        // Fewer than four bytes are no header.
        assert_eq!(header_ok(&shape, &bytes[..8], 5), None);
        assert_eq!(header_ok(&shape, &bytes, bytes.len() - 3), None);
        assert_eq!(header_ok(&shape, &bytes, bytes.len()), None);
        assert_eq!(header_ok(&shape, &bytes, usize::MAX), None);
        assert_eq!(header_ok(&shape, &[], 0), None);

        // Another shape has other bounds.
        let narrow = RingShape {
            max_frame: 40,
            min_number: 10,
            max_number: 20,
            ..shape
        };
        assert_eq!(header_ok(&narrow, &header(40, 10), 0), Some(40));
        assert_eq!(header_ok(&narrow, &header(41, 10), 0), None);
        assert_eq!(header_ok(&narrow, &header(8, 9), 0), None);
        assert_eq!(header_ok(&narrow, &header(8, 20), 0), Some(8));
        assert_eq!(header_ok(&narrow, &header(8, 21), 0), None);
        assert_eq!(header_ok(&narrow, &header(8, 1001), 0), None);
        // A longest frame beyond what a length can say changes nothing.
        let wide = RingShape {
            max_frame: usize::MAX,
            ..shape
        };
        assert_eq!(header_ok(&wide, &header(0xFFFF, 1001), 0), Some(0xFFFF));
        // A shape whose lowest number is above its highest believes none.
        let none = RingShape {
            min_number: 2000,
            max_number: 1999,
            ..shape
        };
        assert_eq!(header_ok(&none, &header(8, 1999), 0), None);
        assert_eq!(header_ok(&none, &header(8, 2000), 0), None);
    }

    // ---- The frames that lead up to the end ----

    #[test]
    fn bytes_without_frames_hold_no_chain() {
        let shape = RingShape::default();
        let mut dice = Dice(20);
        assert!(chain_from_end(&shape, &[]).is_empty());
        assert!(chain_from_end(&shape, &[0x08, 0x00, 0xE9]).is_empty());
        assert!(chain_from_end(&shape, &[0; 100]).is_empty());
        assert!(chain_from_end(&shape, &vec![0; 0x1_0000]).is_empty());
        assert!(chain_from_end(&shape, &vec![0xFF; 3000]).is_empty());
        assert!(chain_from_end(&shape, &dice.bytes(3000)).is_empty());
    }

    #[test]
    fn a_clean_chain_is_found_whole() {
        let shape = RingShape::default();
        let mut dice = Dice(21);
        let (linear, starts) = laid(&good_frames(&mut dice, 40));
        assert_eq!(chain_from_end(&shape, &linear), starts);
        // One frame is a chain.
        let (linear, starts) = laid(&good_frames(&mut dice, 1));
        assert_eq!(chain_from_end(&shape, &linear), starts);
        // So is a frame with no payload: no bytes are protobuf with no
        // field.
        assert_eq!(chain_from_end(&shape, &frame(1001, &[])), [0]);
        let empties = frame(1001, &[]).repeat(5);
        assert_eq!(chain_from_end(&shape, &empties), [0, 4, 8, 12, 16]);
    }

    #[test]
    fn the_chain_must_end_exactly_at_the_end() {
        let shape = RingShape::default();
        let mut dice = Dice(22);
        let (linear, _) = laid(&good_frames(&mut dice, 12));
        // One byte more, or one byte less, and no frame ends at the end.
        let longer = [linear.clone(), vec![0]].concat();
        assert!(chain_from_end(&shape, &longer).is_empty());
        assert!(chain_from_end(&shape, &linear[..linear.len() - 1]).is_empty());
        // Four bytes more that are a frame with no payload: a chain again.
        let longer = [linear.clone(), frame(1002, &[])].concat();
        assert_eq!(chain_from_end(&shape, &longer).len(), 13);
    }

    #[test]
    fn chain_starts_at_first_whole_frame() {
        let shape = RingShape::default();
        let mut dice = Dice(23);
        let (linear, starts) = laid(&good_frames(&mut dice, 40));
        // In front: five bytes that are left of a frame that was written
        // over.
        let with_rest = [vec![0xFF; 5], linear.clone()].concat();
        let moved: Vec<usize> = starts.iter().map(|start| start + 5).collect();
        assert_eq!(chain_from_end(&shape, &with_rest), moved);
        // In front: the second half of a real frame.
        let cut = good_frames(&mut dice, 1).concat();
        let half = cut.len() / 2;
        let with_half = [cut[half..].to_vec(), linear].concat();
        let moved: Vec<usize> = starts
            .iter()
            .map(|start| start + cut.len() - half)
            .collect();
        assert_eq!(chain_from_end(&shape, &with_half), moved);
    }

    #[test]
    fn leftover_of_an_old_frame_is_no_start() {
        let shape = RingShape::default();
        let mut dice = Dice(24);
        // Two real frames. The first is 14 bytes long.
        let first = frame(1003, &pb::enc_field(1, Value::Bytes(b"Alpha123")));
        assert_eq!(first.len(), 14);
        let second = good_frames(&mut dice, 1).concat();
        let rest = good_frames(&mut dice, 14);
        // In front of them, four bytes that are left of an older frame.
        // They read as a header, and its length ends exactly where the
        // third frame starts. So by lengths alone the chain would start
        // there, and the two real frames would be its payload.
        let inside = [first.clone(), second.clone()].concat();
        let false_frame = frame(1005, &inside);
        assert!(pb::fields(&inside).is_err(), "frames are not protobuf");
        let (tail, tail_starts) = laid(&rest);
        let linear = [false_frame.clone(), tail].concat();

        let mut expected = vec![4, 4 + first.len()];
        expected.extend(tail_starts.iter().map(|start| start + false_frame.len()));
        assert_eq!(chain_from_end(&shape, &linear), expected);
    }

    #[test]
    fn nine_in_ten_frames_must_be_protobuf() {
        let shape = RingShape::default();
        let mut dice = Dice(25);
        // `count` frames of which those at `bad` do not hold protobuf.
        let mut with_broken = |count: usize, bad: &[usize]| {
            let mut frames = good_frames(&mut dice, count);
            for &index in bad {
                frames[index] = broken(12);
            }
            laid(&frames)
        };

        // 2 of 20 broken: 18 is nine in ten. The chain is given whole, the
        // broken frames with it.
        let (linear, starts) = with_broken(20, &[5, 6]);
        assert_eq!(chain_from_end(&shape, &linear), starts);
        // 3 of 20 broken: too many, from every start before them. The
        // chain starts after them.
        let (linear, starts) = with_broken(20, &[5, 6, 7]);
        assert_eq!(chain_from_end(&shape, &linear), starts[8..]);
        // 1 of 10 is just enough. 1 of 9 is not.
        let (linear, starts) = with_broken(10, &[4]);
        assert_eq!(chain_from_end(&shape, &linear), starts);
        let (linear, starts) = with_broken(9, &[4]);
        assert_eq!(chain_from_end(&shape, &linear), starts[5..]);
        // 1 of 11 is enough, 2 of 11 are not.
        let (linear, starts) = with_broken(11, &[9]);
        assert_eq!(chain_from_end(&shape, &linear), starts);
        let (linear, starts) = with_broken(11, &[2, 3]);
        assert_eq!(chain_from_end(&shape, &linear), starts[4..]);
        // A chain cannot start at a broken frame.
        let (linear, starts) = with_broken(30, &[0]);
        assert_eq!(chain_from_end(&shape, &linear), starts[1..]);
        // Nothing but broken frames: no chain.
        let (linear, _) = with_broken(6, &[0, 1, 2, 3, 4, 5]);
        assert!(chain_from_end(&shape, &linear).is_empty());
    }

    #[test]
    fn only_64_frames_of_a_chain_are_opened() {
        let shape = RingShape::default();
        let mut dice = Dice(26);
        let mut frames = good_frames(&mut dice, 100);
        // Broken frames after the 64th change nothing.
        for one in &mut frames[70..96] {
            *one = broken(12);
        }
        let (linear, starts) = laid(&frames);
        assert_eq!(chain_from_end(&shape, &linear), starts);
        // Eleven broken ones among the first 64 are too many: the chain
        // starts after them.
        let mut frames = good_frames(&mut dice, 100);
        for one in &mut frames[10..21] {
            *one = broken(12);
        }
        let (linear, starts) = laid(&frames);
        assert_eq!(chain_from_end(&shape, &linear), starts[21..]);
    }

    #[test]
    fn frame_shape_does_not_believe_cuts_chain() {
        let mut dice = Dice(27);
        // A message number above the range.
        let shape = RingShape::default();
        let mut frames = good_frames(&mut dice, 10);
        frames[4] = frame(30_001, &[0x08, 0x01]);
        let (linear, starts) = laid(&frames);
        assert_eq!(chain_from_end(&shape, &linear), starts[5..]);
        // A frame longer than the longest: 41 bytes where 40 are allowed.
        let narrow = RingShape {
            max_frame: 40,
            ..shape
        };
        let mut frames = good_frames(&mut dice, 8);
        frames[3] = frame(filler(41).0, &filler(41).1);
        let (linear, starts) = laid(&frames);
        assert_eq!(chain_from_end(&narrow, &linear), starts[4..]);
        assert_eq!(chain_from_end(&shape, &linear), starts);
    }

    // ---- The reader ----

    #[test]
    fn first_poll_gives_the_backlog() {
        let memory = FakeMemory::new();
        let mut dice = Dice(31);
        let mut client = Client::new(&memory, small(), 0x50_0000, 16);
        for _ in 0..9 {
            let (number, payload) = message(&mut dice);
            client.send(number, &payload);
        }
        let mut reader = reader_for(&client, 100);
        assert_eq!(reader.shape(), &small());

        let first = poll(&mut reader, &memory, 105);
        assert_eq!(first.lost, 0);
        assert_eq!(pairs(&first.frames), client.sent);
        for (index, one) in first.frames.iter().enumerate() {
            assert_eq!(one.seq, index as u64 + 1);
            assert_eq!(one.time, 105);
            assert!(one.backlog);
        }
        // Nothing new: nothing is given.
        assert_eq!(reader.poll(&memory, 106), Ok(Polled::default()));

        for _ in 0..3 {
            let (number, payload) = message(&mut dice);
            client.send(number, &payload);
        }
        let second = poll(&mut reader, &memory, 107);
        assert_eq!(second.lost, 0);
        assert_eq!(pairs(&second.frames), client.sent[9..]);
        for (index, one) in second.frames.iter().enumerate() {
            assert_eq!(one.seq, index as u64 + 10);
            assert_eq!(one.time, 107);
            assert!(!one.backlog);
        }
        assert_eq!(reader.poll(&memory, 108), Ok(Polled::default()));
    }

    #[test]
    fn an_empty_buffer_has_no_backlog() {
        let memory = FakeMemory::new();
        let mut client = Client::new(&memory, small(), 0x50_0000, 16);
        let mut reader = reader_for(&client, 7);
        let fresh = reader.stats();
        assert_eq!(
            (fresh.start, fresh.pos, fresh.write),
            (client.start, None, None)
        );
        assert_eq!((fresh.frames, fresh.bytes, fresh.last_moved), (0, 0, 7));

        assert_eq!(reader.poll(&memory, 8), Ok(Polled::default()));
        let stats = reader.stats();
        assert_eq!(
            (stats.pos, stats.write, stats.frames),
            (Some(0), Some(0), 0)
        );
        // The first poll does not count as the write position moving.
        assert_eq!(stats.last_moved, 7);

        client.send(1001, &[0x08, 0x01]);
        client.send(1002, &[]);
        let polled = poll(&mut reader, &memory, 9);
        assert_eq!(pairs(&polled.frames), client.sent);
        assert!(polled.frames.iter().all(|one| !one.backlog));
        let stats = reader.stats();
        assert_eq!((stats.pos, stats.write), (Some(10), Some(10)));
        assert_eq!((stats.frames, stats.bytes, stats.last_moved), (2, 10, 9));
        // A poll that finds nothing new leaves the time as it was.
        assert_eq!(reader.poll(&memory, 10), Ok(Polled::default()));
        assert_eq!(reader.stats().last_moved, 9);
    }

    #[test]
    fn backlog_after_a_lap_is_what_is_whole() {
        for (shape, seed) in [(small(), 32), (RingShape::default(), 33)] {
            let memory = FakeMemory::new();
            let mut dice = Dice(seed);
            let mut client = Client::new(&memory, shape, 0x50_0000, 16);
            client.send_about(&mut dice, 3 * shape.size + shape.size / 5);
            let (whole, first) = client.still_whole();
            assert!(whole >= 10 && first > 0);

            let mut reader = reader_for(&client, 0);
            let polled = poll(&mut reader, &memory, 1);
            assert_eq!(pairs(&polled.frames), client.sent[first..]);
            assert!(polled.frames.iter().all(|one| one.backlog));
            assert_eq!(polled.lost, 0);
            let stats = reader.stats();
            assert_eq!(stats.pos, Some(client.write));
            assert_eq!(stats.frames, whole as u64);
            // What was there before the reader came is not counted as
            // written.
            assert_eq!(stats.bytes, 0);
        }
    }

    #[test]
    fn frames_come_once_however_bytes_arrive() {
        for (shape, seed) in [(small(), 34), (RingShape::default(), 35)] {
            let memory = FakeMemory::new();
            let mut dice = Dice(seed);
            let mut client = Client::new(&memory, shape, 0x50_0000, 0x14);
            let mut reader = reader_for(&client, 0);
            assert_eq!(reader.poll(&memory, 0), Ok(Polled::default()));

            // What the client is to receive: frames back to back, seven
            // times the buffer.
            let mut stream = Vec::new();
            let mut expected = Vec::new();
            while stream.len() < 7 * shape.size {
                let (number, payload) = message(&mut dice);
                stream.extend(frame(number, &payload));
                expected.push((number, payload));
            }

            // It arrives in pieces of any length, cut anywhere. Now and
            // then the reader misses a turn, but never so long that the
            // client comes round to where the reader is.
            let mut got = Vec::new();
            let mut now = 0;
            let mut unread = 0;
            let mut idle = 0;
            let mut arrived = 0;
            while arrived < stream.len() {
                let most = (shape.size - 1 - unread).min(stream.len() - arrived);
                let piece = 1 + dice.below(most.min(shape.size / 6));
                client.put(&stream[arrived..arrived + piece]);
                arrived += piece;
                unread += piece;
                if dice.below(3) == 0 && unread < shape.size / 2 {
                    continue;
                }
                now += 1;
                let polled = poll(&mut reader, &memory, now);
                assert_eq!(polled.lost, 0);
                for one in polled.frames {
                    assert_eq!(one.seq, got.len() as u64 + 1);
                    assert_eq!(one.time, now);
                    assert!(!one.backlog);
                    got.push((one.number, one.payload.to_vec()));
                }
                unread = 0;
                if dice.below(5) == 0 {
                    assert_eq!(reader.poll(&memory, now), Ok(Polled::default()));
                    idle += 1;
                }
            }
            let polled = poll(&mut reader, &memory, now + 1);
            got.extend(pairs(&polled.frames));

            assert_eq!(got.len(), expected.len());
            assert!(got == expected, "the frames differ from what was sent");
            let stats = reader.stats();
            assert_eq!(stats.frames, expected.len() as u64);
            assert_eq!(stats.bytes, stream.len() as u64);
            assert_eq!((stats.lost_bytes, stats.resyncs, stats.stalls), (0, 0, 0));
            assert_eq!(stats.pos, Some(client.write));
            assert_eq!(stats.write, Some(client.write));
            assert!(idle > 3, "{idle} polls found nothing new");
        }
    }

    #[test]
    fn frame_round_the_end_is_given_whole() {
        let shape = small();
        let payload = pb::encode(&[
            (1, Value::Bytes(b"Alpha")),
            (2, Value::Bytes(b"Bravo")),
            (3, Value::Bytes(b"Charlie")),
            (4, Value::Varint(77)),
        ]);
        assert_eq!(payload.len(), 25);
        for before_end in [1, 2, 3, 4, 5, 9, 28] {
            let memory = FakeMemory::new();
            let mut client = Client::new(&memory, shape, 0x50_0000, 16);
            let mut reader = reader_for(&client, 0);
            // Up to a few bytes before the end, and the reader has seen
            // all of that.
            client.send_up_to(shape.size - before_end);
            let seen = client.sent.len();
            assert_eq!(poll(&mut reader, &memory, 1).frames.len(), seen);

            // A frame of 29 bytes: its first bytes lie at the end of the
            // buffer and the others at the start.
            client.send(1003, &payload);
            assert_eq!(client.write, 29 - before_end);
            let polled = poll(&mut reader, &memory, 2);
            assert_eq!(pairs(&polled.frames), [(1003, payload.clone())]);
            assert_eq!(polled.lost, 0);
            // And the frame after it.
            client.send(1004, &payload);
            let polled = poll(&mut reader, &memory, 3);
            assert_eq!(pairs(&polled.frames), [(1004, payload.clone())]);
            assert_eq!(polled.frames[0].seq, seen as u64 + 2);
        }

        // A frame that ends exactly at the end of the buffer: the write
        // position is 0 after it.
        let memory = FakeMemory::new();
        let mut client = Client::new(&memory, shape, 0x50_0000, 16);
        let mut reader = reader_for(&client, 0);
        client.send_up_to(shape.size - 29);
        poll(&mut reader, &memory, 1);
        client.send(1003, &payload);
        assert_eq!(client.write, 0);
        let polled = poll(&mut reader, &memory, 2);
        assert_eq!(pairs(&polled.frames), [(1003, payload.clone())]);
        assert_eq!(reader.stats().pos, Some(0));
        client.send(1004, &payload);
        let polled = poll(&mut reader, &memory, 3);
        assert_eq!(pairs(&polled.frames), [(1004, payload)]);
    }

    #[test]
    fn partial_frame_waits_for_the_next_poll() {
        let shape = small();
        let payload = pb::encode(&[
            (1, Value::Bytes(b"Alpha")),
            (2, Value::Varint(1_000_000)),
            (3, Value::Bytes(b"Bravo")),
        ]);
        let whole = frame(1002, &payload);
        for cut in [1, 2, 3, 4, 5, whole.len() / 2, whole.len() - 1] {
            let memory = FakeMemory::new();
            let mut client = Client::new(&memory, shape, 0x50_0000, 16);
            let mut reader = reader_for(&client, 0);
            client.send(1001, &[0x08, 0x01]);
            client.send(1001, &[0x08, 0x02]);
            assert_eq!(poll(&mut reader, &memory, 1).frames.len(), 2);

            // One whole frame, and the first bytes of the next.
            client.send(1005, &[0x08, 0x03]);
            client.put(&whole[..cut]);
            let polled = poll(&mut reader, &memory, 2);
            assert_eq!(
                pairs(&polled.frames),
                [(1005, vec![0x08, 0x03])],
                "cut at {cut}"
            );
            assert_eq!(polled.lost, 0);
            // As long as the rest is not there, nothing is given.
            assert_eq!(reader.poll(&memory, 3), Ok(Polled::default()));
            assert_eq!(reader.poll(&memory, 4), Ok(Polled::default()));
            assert_eq!(reader.stats().pos, Some(18));

            client.put(&whole[cut..]);
            let polled = poll(&mut reader, &memory, 5);
            assert_eq!(
                pairs(&polled.frames),
                [(1002, payload.clone())],
                "cut at {cut}"
            );
            assert_eq!((polled.frames[0].seq, polled.frames[0].time), (4, 5));
            assert_eq!(polled.lost, 0);
            let stats = reader.stats();
            assert_eq!((stats.lost_bytes, stats.resyncs, stats.stalls), (0, 0, 0));
            assert_eq!(stats.pos, Some(18 + whole.len()));
        }
    }

    #[test]
    fn write_position_is_read_before_buffer() {
        let memory = FakeMemory::new();
        let mut client = Client::new(&memory, small(), 0x50_0000, 16);
        let mut reader = reader_for(&client, 0);
        assert_eq!(reader.poll(&memory, 0), Ok(Polled::default()));
        client.send(1001, &[0x08, 0x01]);

        // While the poll is under way, right after its first read, the
        // client receives one more frame.
        let late = frame(1002, &[0x10, 0x02]);
        let after = (client.write + late.len()) as u64;
        memory.write_after(1, client.start + client.write as u64, &late);
        memory.write_after(1, client.write_at(), &after.to_le_bytes());
        memory.clear_log();
        let polled = poll(&mut reader, &memory, 1);
        assert_eq!(memory.reads()[0], (client.write_at(), 8));
        // The poll goes by the write position that it read. So it gives
        // the first frame only, and nothing that is half written.
        assert_eq!(pairs(&polled.frames), [(1001, vec![0x08, 0x01])]);
        assert_eq!((polled.lost, reader.stats().stalls), (0, 0));
        // The next poll gives the late frame.
        let polled = poll(&mut reader, &memory, 2);
        assert_eq!(pairs(&polled.frames), [(1002, vec![0x10, 0x02])]);
        assert_eq!(reader.stats().stalls, 0);
    }

    #[test]
    fn bytes_that_are_no_frame_wait_one_poll() {
        for shape in [small(), RingShape::default()] {
            let memory = FakeMemory::new();
            let mut dice = Dice(36);
            let mut client = Client::new(&memory, shape, 0x50_0000, 16);
            let mut reader = reader_for(&client, 0);
            client.send(1001, &[0x08, 0x01]);
            client.send(1001, &[0x08, 0x02]);
            assert_eq!(poll(&mut reader, &memory, 1).frames.len(), 2);

            // Twenty bytes that are no frame, then four frames.
            client.put(&[0xFF; 20]);
            for _ in 0..4 {
                let (number, payload) = message(&mut dice);
                client.send(number, &payload);
            }
            // The first poll waits: the client may still be writing.
            assert_eq!(reader.poll(&memory, 2), Ok(Polled::default()));
            let stats = reader.stats();
            assert_eq!((stats.stalls, stats.resyncs, stats.lost_bytes), (1, 0, 0));
            assert_eq!(stats.pos, Some(12));
            // The bytes are the same at the next poll: they are passed
            // over, and the frames after them are given.
            let polled = poll(&mut reader, &memory, 3);
            assert_eq!(polled.lost, 20);
            assert_eq!(pairs(&polled.frames), client.sent[2..]);
            assert_eq!(polled.frames[0].seq, 3);
            let stats = reader.stats();
            assert_eq!((stats.stalls, stats.resyncs, stats.lost_bytes), (1, 1, 20));
            assert_eq!(stats.pos, Some(client.write));
            // Reading goes on.
            client.send(1002, &[0x08, 0x09]);
            let polled = poll(&mut reader, &memory, 4);
            assert_eq!(pairs(&polled.frames), [(1002, vec![0x08, 0x09])]);
            assert_eq!((polled.lost, polled.frames[0].seq), (0, 7));
        }
    }

    #[test]
    fn reading_starts_again_after_three_frames() {
        let shape = small();
        let one = frame(1001, &[0x08, 0x01]);
        let two = frame(1002, &[0x08, 0x02]);
        let three = frame(1003, &[0x08, 0x03]);
        let part = &frame(1004, &[0x08, 0x04, 0x10, 0x05])[..5];
        // After the bytes that are no frame: what lies there, how many
        // bytes are passed over, and which frames are given.
        let cases: [(Vec<u8>, usize, Vec<u16>); 5] = [
            // Two frames up to the write position: enough.
            ([one.clone(), two.clone()].concat(), 9, vec![1001, 1002]),
            // One frame up to the write position: enough.
            (one.clone(), 9, vec![1001]),
            // Three frames and the start of a fourth: enough, and the
            // fourth waits.
            (
                [one.clone(), two.clone(), three.clone(), part.to_vec()].concat(),
                9,
                vec![1001, 1002, 1003],
            ),
            // Two frames and the start of a third are not enough to go
            // by: all of it is passed over.
            (
                [one.clone(), two.clone(), part.to_vec()].concat(),
                9 + 6 + 6 + 5,
                vec![],
            ),
            // No frame at all: everything is passed over.
            (vec![0xEE; 7], 16, vec![]),
        ];
        for (index, (after, lost, numbers)) in cases.into_iter().enumerate() {
            let memory = FakeMemory::new();
            let mut client = Client::new(&memory, shape, 0x50_0000, 16);
            let mut reader = reader_for(&client, 0);
            assert_eq!(reader.poll(&memory, 0), Ok(Polled::default()));
            client.put(&[0xFF; 9]);
            client.put(&after);
            assert_eq!(
                reader.poll(&memory, 1),
                Ok(Polled::default()),
                "case {index}"
            );
            let polled = poll(&mut reader, &memory, 2);
            assert_eq!(polled.lost, lost, "case {index}");
            let got: Vec<u16> = polled.frames.iter().map(|one| one.number).collect();
            assert_eq!(got, numbers, "case {index}");
            assert_eq!(reader.stats().resyncs, 1);
        }
    }

    #[test]
    fn frame_needs_a_believable_next_one() {
        let shape = small();
        let memory = FakeMemory::new();
        let mut client = Client::new(&memory, shape, 0x50_0000, 16);
        let mut reader = reader_for(&client, 0);
        assert_eq!(reader.poll(&memory, 0), Ok(Polled::default()));

        // A good frame, and after it four bytes that are no header.
        client.send(1001, &[0x08, 0x01]);
        client.put(&[0, 0, 0, 0]);
        assert_eq!(reader.poll(&memory, 1), Ok(Polled::default()));
        assert_eq!(reader.stats().stalls, 1);
        // The four bytes turn into the header of a frame that is still
        // arriving. Now the first frame is given.
        let next = frame(1002, &[0x08, 0x02, 0x10, 0x03]);
        client.lay(6, &next[..4]);
        let polled = poll(&mut reader, &memory, 2);
        assert_eq!(pairs(&polled.frames), [(1001, vec![0x08, 0x01])]);
        assert_eq!(polled.lost, 0);
        client.put(&next[4..]);
        let polled = poll(&mut reader, &memory, 3);
        assert_eq!(
            pairs(&polled.frames),
            [(1002, vec![0x08, 0x02, 0x10, 0x03])]
        );
        let stats = reader.stats();
        assert_eq!((stats.stalls, stats.resyncs, stats.lost_bytes), (1, 0, 0));

        // Fewer than four bytes after a frame say nothing yet: the frame
        // is given.
        client.send(1003, &[0x08, 0x04]);
        client.put(&[0, 0, 0]);
        let polled = poll(&mut reader, &memory, 4);
        assert_eq!(pairs(&polled.frames), [(1003, vec![0x08, 0x04])]);
    }

    #[test]
    fn a_stall_that_heals_loses_nothing() {
        let memory = FakeMemory::new();
        let mut client = Client::new(&memory, small(), 0x50_0000, 16);
        let mut reader = reader_for(&client, 0);
        client.send(1001, &[0x08, 0x01]);
        assert_eq!(poll(&mut reader, &memory, 1).frames.len(), 1);

        // The write position has moved on, but the bytes before it are
        // not the frame yet.
        let payload = pb::encode(&[(1, Value::Bytes(b"Charlie")), (2, Value::Varint(5))]);
        let whole = frame(1002, &payload);
        let at = client.write;
        client.put(&vec![0; whole.len()]);
        assert_eq!(reader.poll(&memory, 2), Ok(Polled::default()));
        assert_eq!(reader.stats().stalls, 1);
        // Now they are.
        client.lay(at, &whole);
        let polled = poll(&mut reader, &memory, 3);
        assert_eq!(pairs(&polled.frames), [(1002, payload)]);
        assert_eq!(polled.lost, 0);
        let stats = reader.stats();
        assert_eq!((stats.stalls, stats.resyncs, stats.lost_bytes), (1, 0, 0));
    }

    #[test]
    fn write_position_outside_means_it_moved() {
        let shape = small();
        let memory = FakeMemory::new();
        let mut client = Client::new(&memory, shape, 0x50_0000, 16);
        client.send(1001, &[0x08, 0x01]);
        let mut reader = reader_for(&client, 0);

        // At the first poll.
        for outside in [512, 513, 0x1_0000, u64::MAX] {
            client.set_write_field(outside);
            assert_eq!(reader.poll(&memory, 1), Err(PollError::Moved), "{outside}");
            assert_eq!(reader.stats().pos, None);
        }
        client.set_write_field(511);
        assert!(reader.poll(&memory, 1).is_ok());

        // At a later poll. The reader stays as it was.
        let mut reader = reader_for(&client, 0);
        client.store_write();
        assert_eq!(poll(&mut reader, &memory, 2).frames.len(), 1);
        client.send(1002, &[0x08, 0x02]);
        let before = reader.stats();
        client.set_write_field(512);
        assert_eq!(reader.poll(&memory, 3), Err(PollError::Moved));
        assert_eq!(reader.stats(), before);
        // With the write position back in the buffer, reading goes on.
        client.store_write();
        let polled = poll(&mut reader, &memory, 4);
        assert_eq!(pairs(&polled.frames), [(1002, vec![0x08, 0x02])]);
        assert_eq!(polled.frames[0].seq, 2);
    }

    #[test]
    fn overrun_is_counted_and_reading_goes_on() {
        // Once round the buffer and half of it more, and the same with
        // twice and with three times round.
        let cases = [
            (small(), 37, 1),
            (small(), 71, 2),
            (small(), 72, 3),
            (RingShape::default(), 38, 1),
            (RingShape::default(), 73, 2),
        ];
        for (shape, seed, times) in cases {
            let memory = FakeMemory::new();
            let mut dice = Dice(seed);
            let mut client = Client::new(&memory, shape, 0x50_0000, 16);
            let mut reader = reader_for(&client, 0);
            client.send_about(&mut dice, shape.size / 3);
            let seen = client.sent.len();
            assert_eq!(poll(&mut reader, &memory, 1).frames.len(), seen);
            let read_up_to = client.total;

            // Where the reader will stand in all that the client receives:
            // `times` times round from where it is now.
            let size = shape.size as u64;
            let reading_place = read_up_to + times as u64 * size;
            // No poll while the client writes up to shortly before that
            // place, then one frame that lies across it, then half a buffer
            // more.
            client.send_about(&mut dice, times * shape.size - 60);
            assert!(client.total < reading_place);
            let (number, payload) = filler(61);
            client.send(number, &payload);
            assert!(client.total > reading_place);
            client.send_about(&mut dice, shape.size / 2);
            let rounds = (client.total - read_up_to) / size;
            assert_eq!(rounds, times as u64);
            // The buffer holds the last `size` bytes of all that. The
            // reading place is among them, in the middle of that one frame.
            let next = client.sent_at.partition_point(|&at| at < reading_place);
            let to_pass = (client.sent_at[next] - reading_place) as usize;
            assert!((1..=61).contains(&to_pass));

            // One poll waits, the next passes over the rest of that frame.
            assert_eq!(reader.poll(&memory, 2), Ok(Polled::default()));
            let polled = poll(&mut reader, &memory, 3);
            assert_eq!(polled.lost, to_pass);
            assert!(pairs(&polled.frames) == client.sent[next..]);
            assert_eq!(polled.frames[0].seq, seen as u64 + 1);

            // From here on the reader is in step with the client again.
            for round in 0..20 {
                let sent = client.sent.len();
                client.send_about(&mut dice, shape.size / 5);
                let polled = poll(&mut reader, &memory, 4 + round);
                assert!(pairs(&polled.frames) == client.sent[sent..]);
                assert_eq!(polled.lost, 0);
            }
            let stats = reader.stats();
            assert_eq!(stats.lost_bytes, to_pass as u64);
            assert_eq!((stats.resyncs, stats.stalls), (1, 1));
            // What the polls saw of the client's writing since the first
            // poll: every time round the buffer is missing from it.
            assert_eq!(stats.bytes + rounds * size, client.total - read_up_to);
        }
    }

    #[test]
    fn client_back_at_the_same_place() {
        let shape = small();
        let memory = FakeMemory::new();
        let mut client = Client::new(&memory, shape, 0x50_0000, 16);
        let mut reader = reader_for(&client, 0);
        assert_eq!(reader.poll(&memory, 0), Ok(Polled::default()));
        // Exactly one time round: 32 frames of 16 bytes.
        for _ in 0..32 {
            let (number, payload) = filler(16);
            client.send(number, &payload);
        }
        assert_eq!(client.write, 0);
        assert_eq!(reader.poll(&memory, 1), Ok(Polled::default()));
        let stats = reader.stats();
        assert_eq!((stats.bytes, stats.lost_bytes, stats.frames), (0, 0, 0));
    }

    #[test]
    fn a_poll_that_cannot_read_changes_nothing() {
        let shape = small();
        let memory = FakeMemory::new();
        // The buffer lies across two regions that touch: its first 300
        // bytes in one, the rest and the write position in the other.
        let base = 0x50_0000;
        assert!(memory.map(base, &vec![0; PAGE as usize]));
        assert!(memory.map(base + PAGE, &vec![0; PAGE as usize]));
        let mut client = Client::at(&memory, shape, base + PAGE - 300);
        let mut reader = reader_for(&client, 0);
        let take_first_region = || {
            let kept = memory.read(base, PAGE as usize).expect("a mapped page");
            assert!(memory.unmap(base));
            kept
        };

        // The very first poll cannot read the buffer.
        client.send(1001, &[0x08, 0x01]);
        let kept = take_first_region();
        let fresh = reader.stats();
        let unreadable = Err(PollError::Memory(MemError::Unreadable));
        assert_eq!(reader.poll(&memory, 1), unreadable);
        assert_eq!(reader.stats(), fresh);
        assert!(memory.map(base, &kept));
        assert_eq!(poll(&mut reader, &memory, 2).frames.len(), 1);

        client.send(1002, &[0x08, 0x02]);
        client.send(1003, &[0x08, 0x03]);
        let before = reader.stats();
        // The client is gone.
        memory.set_gone(true);
        assert_eq!(
            reader.poll(&memory, 3),
            Err(PollError::Memory(MemError::Gone))
        );
        assert_eq!(reader.stats(), before);
        memory.set_gone(false);
        // The write position can be read, the new bytes cannot.
        let kept = take_first_region();
        assert_eq!(reader.poll(&memory, 4), unreadable);
        assert_eq!(reader.stats(), before);
        assert!(memory.map(base, &kept));
        // The client goes away between the two reads of one poll.
        memory.set_gone_after(1);
        assert_eq!(
            reader.poll(&memory, 5),
            Err(PollError::Memory(MemError::Gone))
        );
        assert_eq!(reader.stats(), before);
        memory.set_gone(false);
        // One read gives fewer bytes than the write position has.
        memory.set_max_read(4);
        assert_eq!(
            reader.poll(&memory, 6),
            Err(PollError::Memory(MemError::TooLarge))
        );
        assert_eq!(reader.stats(), before);
        memory.set_max_read(MAX_READ);

        // Nothing was lost and nothing comes twice.
        let polled = poll(&mut reader, &memory, 7);
        assert_eq!(pairs(&polled.frames), client.sent[1..]);
        assert_eq!(polled.frames[0].seq, 2);
        assert_eq!(reader.stats().last_moved, 7);
    }

    #[test]
    fn poll_reads_only_what_is_new() {
        let shape = RingShape::default();
        let memory = FakeMemory::new();
        let mut dice = Dice(39);
        let mut client = Client::new(&memory, shape, 0x50_0000, 0x14);
        client.send_about(&mut dice, 30_000);
        let field = (client.write_at(), 8);
        let mut reader = reader_for(&client, 0);

        // The first poll: the whole buffer.
        memory.clear_log();
        poll(&mut reader, &memory, 1);
        assert_eq!(memory.reads(), [field, (client.start, shape.size)]);
        // Nothing new: eight bytes.
        memory.clear_log();
        assert_eq!(reader.poll(&memory, 2), Ok(Polled::default()));
        assert_eq!(memory.reads(), [field]);
        // New frames: the bytes from the old write position to the new.
        let from = client.write;
        client.send_about(&mut dice, 5000);
        memory.clear_log();
        assert!(!poll(&mut reader, &memory, 3).frames.is_empty());
        let span = (client.start + from as u64, client.write - from);
        assert_eq!(memory.reads(), [field, span]);
        // Round the end of the buffer: two ranges.
        let from = client.write;
        client.send_about(&mut dice, shape.size - from + 100);
        assert!(client.write > 0 && client.write < from);
        memory.clear_log();
        assert!(!poll(&mut reader, &memory, 4).frames.is_empty());
        let to_end = (client.start + from as u64, shape.size - from);
        let from_start = (client.start, client.write);
        assert_eq!(memory.reads(), [field, to_end, from_start]);
        // The regions are never listed.
        assert_eq!(memory.listings(), 0);
        assert_eq!(reader.stats().lost_bytes, 0);
    }

    #[test]
    fn long_buffer_is_read_in_pieces() {
        let shape = RingShape {
            size: 0x1_8000,
            write_field: 0x1_800C,
            ..RingShape::default()
        };
        let memory = FakeMemory::new();
        let mut dice = Dice(40);
        let mut client = Client::new(&memory, shape, 0x50_0000, 0x14);
        client.send_about(&mut dice, 0x1000);
        let field = (client.write_at(), 8);
        let mut reader = reader_for(&client, 0);
        memory.clear_log();
        let first = poll(&mut reader, &memory, 1);
        assert!(pairs(&first.frames) == client.sent);
        let second_piece = (client.start + 0x1_0000, 0x8000);
        assert_eq!(
            memory.reads(),
            [field, (client.start, 0x1_0000), second_piece]
        );

        // New bytes that are more than one read gives.
        let from = client.write;
        let sent = client.sent.len();
        client.send_about(&mut dice, 0x1_1000);
        assert!(client.write > from);
        memory.clear_log();
        let polled = poll(&mut reader, &memory, 2);
        assert!(pairs(&polled.frames) == client.sent[sent..]);
        let rest = (
            client.start + from as u64 + 0x1_0000,
            client.write - from - 0x1_0000,
        );
        assert_eq!(
            memory.reads(),
            [field, (client.start + from as u64, 0x1_0000), rest]
        );
    }

    #[test]
    fn buffer_of_another_shape_is_read() {
        let shape = RingShape {
            size: 300,
            write_field: 308,
            max_frame: 40,
            min_number: 10,
            max_number: 20,
        };
        let memory = FakeMemory::new();
        let mut dice = Dice(41);
        let mut client = Client::new(&memory, shape, 0x50_0000, 12);
        let mut reader = reader_for(&client, 0);
        assert_eq!(reader.poll(&memory, 0), Ok(Polled::default()));
        // Five times round, in steps that the reader keeps up with.
        while client.total < 1500 {
            let sent = client.sent.len();
            for _ in 0..1 + dice.below(4) {
                let number = 10 + dice.below(11) as u16;
                client.send(number, &payload(&mut dice));
            }
            let polled = poll(&mut reader, &memory, client.total);
            assert_eq!(pairs(&polled.frames), client.sent[sent..]);
            assert_eq!(polled.lost, 0);
        }
        // A message number above this shape's range is no frame here.
        client.put(&frame(21, &[0x08, 0x01]));
        client.send(12, &[0x08, 0x02]);
        assert_eq!(reader.poll(&memory, 1), Ok(Polled::default()));
        let polled = poll(&mut reader, &memory, 2);
        assert_eq!((polled.lost, polled.frames.len()), (6, 1));
        assert_eq!(polled.frames[0].number, 12);
        // Nor is a frame of 41 bytes, where 40 is the longest.
        client.put(&frame(12, &filler(41).1));
        client.send(13, &[0x08, 0x03]);
        assert_eq!(reader.poll(&memory, 3), Ok(Polled::default()));
        let polled = poll(&mut reader, &memory, 4);
        assert_eq!((polled.lost, polled.frames.len()), (41, 1));
        assert_eq!(polled.frames[0].number, 13);
    }

    #[test]
    fn errors_of_a_poll_read_as_sentences() {
        assert_eq!(
            PollError::Moved.to_string(),
            "the write position is out of range: the buffer has moved"
        );
        assert_eq!(
            PollError::Memory(MemError::Gone).to_string(),
            MemError::Gone.to_string()
        );
        assert_eq!(
            PollError::from(MemError::TooLarge),
            PollError::Memory(MemError::TooLarge)
        );
    }

    // ---- Finding the buffer ----

    /// A client with the real shape whose buffer has been written all the
    /// way round. `tail` bytes of the region follow the write position.
    fn busy_client<'a>(
        memory: &'a FakeMemory,
        base: u64,
        lead: usize,
        tail: usize,
        dice: &mut Dice,
    ) -> Client<'a> {
        let shape = RingShape::default();
        let mut client = Client::roomy(memory, shape, base, lead, tail);
        client.send_about(dice, shape.size + shape.size / 3);
        client
    }

    /// Frames back to back, `length` bytes of them, with nothing of a
    /// buffer around them.
    fn dense(dice: &mut Dice, length: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        while bytes.len() < length {
            let (number, payload) = message(dice);
            bytes.extend(frame(number, &payload));
        }
        bytes.truncate(length);
        bytes
    }

    /// `locate` without a hint and with no buffer known to be silent.
    fn find(memory: &dyn Memory) -> Option<u64> {
        locate(memory, &RingShape::default(), &known(), None, &Stale::new())
            .expect("memory that can be read")
            .map(|found| found.start)
    }

    #[test]
    fn check_looks_at_numbers_around_buffer() {
        let memory = FakeMemory::new();
        let mut dice = Dice(51);
        let shape = RingShape::default();
        let client = busy_client(&memory, 0x200_0000, 0x14, 0, &mut dice);
        let start = client.start;

        memory.clear_log();
        assert!(check(&memory, &shape, start));
        // It read the connected mark, and the 0 with the write position.
        assert_eq!(memory.reads(), [(start - 4, 4), (start + 0x1_0004, 16)]);

        // Not connected any more: still a buffer.
        client.set_mark(0);
        assert!(check(&memory, &shape, start));
        client.set_mark(2);
        assert!(!check(&memory, &shape, start));
        client.set_mark(0x100);
        assert!(!check(&memory, &shape, start));
        client.set_mark(1);
        // The number that is always 0.
        client.set_zero(1);
        assert!(!check(&memory, &shape, start));
        client.set_zero(1 << 40);
        assert!(!check(&memory, &shape, start));
        client.set_zero(0);
        // The write position.
        client.set_write_field(0xFFFF);
        assert!(check(&memory, &shape, start));
        client.set_write_field(0x1_0000);
        assert!(!check(&memory, &shape, start));
        client.set_write_field(u64::MAX);
        assert!(!check(&memory, &shape, start));
        client.store_write();
        assert!(check(&memory, &shape, start));
        // The handle is not looked at here.
        client.set_handle(0);
        assert!(check(&memory, &shape, start));

        // Other addresses, and addresses that cannot be read.
        assert!(!check(&memory, &shape, start + 4));
        assert!(!check(&memory, &shape, start - 4));
        assert!(!check(&memory, &shape, 0));
        assert!(!check(&memory, &shape, 3));
        assert!(!check(&memory, &shape, u64::MAX));
        assert!(!check(&memory, &shape, 0x900_0000));
        // A client that is gone.
        memory.set_gone(true);
        assert!(!check(&memory, &shape, start));
    }

    #[test]
    fn confirm_counts_frames_up_to_the_end() {
        for (shape, seed) in [(small(), 52), (RingShape::default(), 53)] {
            let memory = FakeMemory::new();
            let mut dice = Dice(seed);
            let mut client = Client::new(&memory, shape, 0x200_0000, 0x14);
            let start = client.start;
            let none = Stale::new();
            let count = |min_frames: usize, stale: &Stale| {
                confirm(&memory, &shape, start, min_frames, stale).expect("a client that is there")
            };

            // An empty buffer: no frames.
            assert_eq!(count(MIN_FRAMES, &none), 0);
            assert_eq!(count(0, &none), 0);
            for _ in 0..7 {
                let (number, payload) = message(&mut dice);
                client.send(number, &payload);
            }
            // Seven frames are one too few.
            assert_eq!(count(MIN_FRAMES, &none), 0);
            assert_eq!(count(7, &none), 7);
            assert_eq!(count(0, &none), 7);
            let (number, payload) = message(&mut dice);
            client.send(number, &payload);
            assert_eq!(count(MIN_FRAMES, &none), 8);
            assert_eq!(count(9, &none), 0);

            // Gone round: the frames that are still whole.
            client.send_about(&mut dice, 2 * shape.size + 77);
            let (whole, _) = client.still_whole();
            assert_eq!(count(MIN_FRAMES, &none), whole);

            // Noted as silent at this write position: it counts for
            // nothing.
            let mut stale = Stale::new();
            stale.insert(start, client.write as u64);
            assert_eq!(count(MIN_FRAMES, &stale), 0);
            // Another buffer in the list changes nothing.
            let mut other = Stale::new();
            other.insert(start + 4, client.write as u64);
            assert_eq!(count(MIN_FRAMES, &other), whole);
            // One more frame: the write position has moved, it counts.
            let (number, payload) = message(&mut dice);
            client.send(number, &payload);
            let (whole, _) = client.still_whole();
            assert_eq!(count(MIN_FRAMES, &stale), whole);

            // The write position is read before the buffer.
            memory.clear_log();
            count(MIN_FRAMES, &none);
            let field = start + shape.write_field as u64;
            let mut expected = vec![(start - 4, 4), (field - 8, 16)];
            expected.push((start, shape.size));
            assert_eq!(memory.reads(), expected);

            // Where check says no, the answer is 0.
            assert_eq!(confirm(&memory, &shape, start + 4, 0, &none), Ok(0));
            assert_eq!(confirm(&memory, &shape, 0, 0, &none), Ok(0));
            client.set_mark(7);
            assert_eq!(count(0, &none), 0);
            client.set_mark(1);
            // The write position in the middle of a frame: no frame ends
            // there.
            client.set_write_field((client.write as u64 + 3) % shape.size as u64);
            assert_eq!(count(0, &none), 0);
            client.store_write();
            assert_eq!(count(0, &none), whole);

            // A client that is gone, before the look or during it: an error.
            memory.set_gone(true);
            assert_eq!(
                confirm(&memory, &shape, start, 0, &none),
                Err(MemError::Gone)
            );
            memory.set_gone(false);
            memory.set_gone_after(2);
            assert_eq!(
                confirm(&memory, &shape, start, 0, &none),
                Err(MemError::Gone)
            );
        }
    }

    #[test]
    fn locate_with_a_good_hint_reads_no_more() {
        let memory = FakeMemory::new();
        let mut dice = Dice(54);
        let shape = RingShape::default();
        assert!(memory.map(0x100_0000, &dense(&mut dice, 0x2_0000)));
        let client = busy_client(&memory, 0x200_0000, 0x14, 0, &mut dice);
        let start = client.start;
        let (whole, _) = client.still_whole();

        memory.clear_log();
        let found = locate(&memory, &shape, &known(), Some(start), &Stale::new());
        assert_eq!(
            found,
            Ok(Some(Located {
                start,
                frames: whole
            }))
        );
        assert_eq!(memory.listings(), 0);
        assert_eq!(
            memory.reads(),
            [(start - 4, 4), (start + 0x1_0004, 16), (start, 0x1_0000)]
        );
    }

    #[test]
    fn locate_finds_buffer_by_what_is_in_it() {
        let shape = RingShape::default();
        // Wherever the buffer lies in its region.
        for lead in [0x10, 0x14, 0x1000, 0x7FF4, 0xFFFC, 0x1_0024, 0x2_8000] {
            let memory = FakeMemory::new();
            let mut dice = Dice(55);
            let client = busy_client(&memory, 0x200_0000, lead, 0x1_1000, &mut dice);
            let found = locate(&memory, &shape, &known(), None, &Stale::new())
                .expect("memory that can be read")
                .expect("a buffer");
            assert_eq!(found.start, client.start, "lead {lead:#x}");
            assert!(found.frames >= 100, "{} frames", found.frames);
            // A hint that does not hold is no obstacle.
            for hint in [client.start + 4, client.start - 4, 0x900_0000, 0, u64::MAX] {
                let again = locate(&memory, &shape, &known(), Some(hint), &Stale::new());
                assert_eq!(again, Ok(Some(found)), "hint {hint:#x}");
            }
        }
    }

    #[test]
    fn locate_finds_nothing_without_a_buffer() {
        let memory = FakeMemory::new();
        let mut dice = Dice(56);
        // Nothing at all.
        assert_eq!(find(&memory), None);
        // Zeros, noise, and frames with nothing of a buffer around them.
        assert!(memory.map(0x100_0000, &vec![0; 0x2_0000]));
        assert!(memory.map(0x110_0000, &dice.bytes(0x2_0000)));
        assert!(memory.map(0x120_0000, &dense(&mut dice, 0x2_8000)));
        assert_eq!(find(&memory), None);
        // A buffer with only seven frames in it.
        let mut client = Client::new(&memory, RingShape::default(), 0x200_0000, 0x14);
        for _ in 0..7 {
            let (number, payload) = message(&mut dice);
            client.send(number, &payload);
        }
        assert_eq!(find(&memory), None);
    }

    #[test]
    fn locate_finds_the_buffer_among_others() {
        let memory = FakeMemory::new();
        let mut dice = Dice(57);
        let frames_only = dense(&mut dice, 0x2_0000);
        // Regions that are not looked into: not private, not plain
        // read-write, or shorter than a buffer.
        assert!(memory.map_as(0x100_0000, &frames_only, PAGE_READWRITE, MEM_MAPPED));
        assert!(memory.map_as(0x110_0000, &frames_only, PAGE_READWRITE, MEM_IMAGE));
        assert!(memory.map_as(0x120_0000, &frames_only, PAGE_READONLY, MEM_PRIVATE));
        assert!(memory.map_as(
            0x130_0000,
            &frames_only,
            PAGE_READWRITE | 0x400,
            MEM_PRIVATE
        ));
        assert!(memory.map(0x140_0000, &frames_only[..0xF000]));
        // Regions that are looked into and are not the buffer.
        assert!(memory.map(0x150_0000, &dice.bytes(0x3_0000)));
        assert!(memory.map(0x160_0000, &vec![0; 0x2_0000]));
        assert!(memory.map(0x170_0000, &frames_only));
        let client = busy_client(&memory, 0x180_0000, 0x2014, 0, &mut dice);
        assert!(memory.map(0x1A0_0000, &frames_only));

        memory.clear_log();
        assert_eq!(find(&memory), Some(client.start));
        // Not one byte of the first five regions was read.
        let reads = memory.reads();
        assert!(reads.len() > 10);
        let lowest = reads.iter().map(|&(addr, _)| addr).min();
        assert!(lowest >= Some(0x150_0000 - 0x1_0100), "{lowest:x?}");
        for (addr, len) in reads {
            let end = addr + len as u64;
            assert!(end <= 0x100_0000 || addr >= 0x14F_0000, "{addr:#x}");
        }
        // Without the buffer nothing is found.
        assert!(memory.unmap(client.start));
        assert_eq!(find(&memory), None);
    }

    #[test]
    fn region_only_looks_like_buffer_refused() {
        let shape = RingShape::default();
        // A real buffer each time, with one thing wrong. With the handle
        // wrong, a hint is still believed: the handle is only looked at
        // when the buffer is searched for.
        type Spoil = fn(&Client<'_>);
        let cases: [(&str, Spoil, bool); 9] = [
            ("the handle is 0", |client| client.set_handle(0), true),
            (
                "the handle is no multiple of 4",
                |client| client.set_handle(HANDLE + 1),
                true,
            ),
            (
                "the handle is too large",
                |client| client.set_handle(1 << 32),
                true,
            ),
            (
                "the connected mark is 2",
                |client| client.set_mark(2),
                false,
            ),
            (
                "the number before the write position is not 0",
                |client| client.set_zero(1),
                false,
            ),
            (
                "the write position is the size",
                |client| client.set_write_field(0x1_0000),
                false,
            ),
            (
                "the write position is beyond all",
                |client| client.set_write_field(u64::MAX),
                false,
            ),
            (
                "the write position is in the middle of a frame",
                |client| client.set_write_field((client.write as u64 + 3) % 0x1_0000),
                false,
            ),
            (
                "the frames were written over",
                |client| client.lay(0, &vec![0xEE; 0x1_0000]),
                false,
            ),
        ];
        for (what, spoil, hint_holds) in cases {
            let memory = FakeMemory::new();
            let mut dice = Dice(58);
            let client = busy_client(&memory, 0x200_0000, 0x14, 0, &mut dice);
            assert_eq!(find(&memory), Some(client.start), "{what}: before");
            spoil(&client);
            assert_eq!(find(&memory), None, "{what}");
            let hinted = locate(&memory, &shape, &known(), Some(client.start), &Stale::new())
                .expect("memory that can be read");
            assert_eq!(hinted.is_some(), hint_holds, "{what}: with a hint");
        }
    }

    #[test]
    fn unaligned_buffer_is_not_found() {
        // The numbers before the buffer are eight and four bytes long, so
        // the buffer starts at a multiple of 4. Other places are not
        // tried.
        let memory = FakeMemory::new();
        let mut dice = Dice(59);
        let client = busy_client(&memory, 0x200_0000, 0x15, 0, &mut dice);
        assert_eq!(find(&memory), None);
        // A hint is looked at as it is.
        let shape = RingShape::default();
        let hinted = locate(&memory, &shape, &known(), Some(client.start), &Stale::new());
        assert!(matches!(hinted, Ok(Some(found)) if found.start == client.start));
    }

    #[test]
    fn silent_buffer_waits_until_it_moves() {
        let memory = FakeMemory::new();
        let mut dice = Dice(60);
        let shape = RingShape::default();
        let mut client = busy_client(&memory, 0x200_0000, 0x14, 0, &mut dice);
        let start = client.start;
        let mut stale = Stale::new();
        stale.insert(start, client.write as u64);
        assert_eq!(locate(&memory, &shape, &known(), None, &stale), Ok(None));
        assert_eq!(
            locate(&memory, &shape, &known(), Some(start), &stale),
            Ok(None)
        );
        assert_eq!(derive_start(&memory, &shape, start + 100, &stale), Ok(None));
        // Noted with another write position: it is not that silent one.
        let mut other = Stale::new();
        other.insert(start, client.write as u64 + 1);
        let found = locate(&memory, &shape, &known(), None, &other);
        assert!(matches!(found, Ok(Some(found)) if found.start == start));
        // One more frame arrives: the buffer lives.
        client.send(1001, &[0x08, 0x01]);
        let found = locate(&memory, &shape, &known(), None, &stale);
        assert!(matches!(found, Ok(Some(found)) if found.start == start));
        assert_eq!(
            derive_start(&memory, &shape, start + 100, &stale),
            Ok(Some(start))
        );
    }

    #[test]
    fn a_young_buffer_is_found_behind_old_one() {
        let memory = FakeMemory::new();
        let mut dice = Dice(61);
        let shape = RingShape::default();
        // The old buffer is full, so the longest runs of frames lie in it.
        let old = busy_client(&memory, 0x200_0000, 0x14, 0, &mut dice);
        let mut young = Client::new(&memory, shape, 0x300_0000, 0x14);
        young.send_about(&mut dice, 4000);
        assert_eq!(find(&memory), Some(old.start));

        let mut stale = Stale::new();
        stale.insert(old.start, old.write as u64);
        memory.clear_log();
        let found = locate(&memory, &shape, &known(), None, &stale)
            .expect("memory that can be read")
            .expect("the young buffer");
        assert_eq!(found.start, young.start);
        assert_eq!(found.frames, young.sent.len());
        let reads = memory.reads();

        // The old buffer holds two of the three longest runs, and neither was
        // looked at. A look reads the bytes around a run, and the last read
        // of those is 0x8C bytes long.
        let runs = sweep(&memory, &shape, &known(), SWEEP_ROUND, &[]).expect("a client");
        let in_old = |&&(_, addr): &&(usize, u64)| addr >= old.start && addr < young.start;
        assert_eq!(runs.len(), 3);
        assert_eq!(runs.iter().filter(in_old).count(), 2);
        let at_old = |&&(addr, len): &&(u64, usize)| len == 0x8C && addr < young.start - 0x10_0000;
        assert_eq!(reads.iter().filter(at_old).count(), 0);
        let left = sweep(&memory, &shape, &known(), SWEEP_ROUND, &[old.start]);
        assert_eq!(left.map(|runs| runs.len()), Ok(1));
    }

    #[test]
    fn many_silent_buffers_hide_nothing() {
        let memory = FakeMemory::new();
        let mut dice = Dice(64);
        let mut stale = Stale::new();
        for index in 0..16 {
            let at = 0x200_0000 + index * 0x10_0000;
            let old = busy_client(&memory, at, 0x14, 0, &mut dice);
            stale.insert(old.start, old.write as u64);
        }
        let mut young = Client::new(&memory, RingShape::default(), 0x100_0000, 0x14);
        young.send_about(&mut dice, 4000);
        let found = locate(&memory, &RingShape::default(), &known(), None, &stale);
        assert_eq!(
            found.map(|one| one.map(|one| one.start)),
            Ok(Some(young.start))
        );
    }

    #[test]
    fn only_twelve_longest_runs_are_looked_at() {
        let memory = FakeMemory::new();
        let mut dice = Dice(62);
        // A buffer that is a third full: its run is a short one.
        let mut client = Client::new(&memory, RingShape::default(), 0x200_0000, 0x14);
        client.send_about(&mut dice, 20_000);
        assert_eq!(find(&memory), Some(client.start));
        // Six regions of nothing but frames. Each holds two runs that are
        // longer: twelve in all.
        let frames_only = dense(&mut dice, 0x2_0000);
        for index in 0..6 {
            assert!(memory.map(0x300_0000 + index * 0x10_0000, &frames_only));
        }
        assert_eq!(find(&memory), None);
        // With one of them gone, the buffer's run is among the twelve.
        assert!(memory.unmap(0x300_0000));
        assert_eq!(find(&memory), Some(client.start));
    }

    #[test]
    fn start_is_found_from_any_address_inside() {
        let memory = FakeMemory::new();
        let mut dice = Dice(63);
        let shape = RingShape::default();
        let client = busy_client(&memory, 0x200_0000, 0x14, 0, &mut dice);
        let start = client.start;
        let none = Stale::new();
        for inside in [0, 1, 2, 3, 4, 0x7FFF, 0x8000, 0xFFFC, 0xFFFF] {
            assert_eq!(
                derive_start(&memory, &shape, start + inside, &none),
                Ok(Some(start)),
                "{inside:#x} bytes in"
            );
        }
        for outside in [start - 1, start - 4, start + 0x1_0000, start + 0x1_0004] {
            assert_eq!(derive_start(&memory, &shape, outside, &none), Ok(None));
        }
        for far in [0, 5, 0xFFFF, 0x900_0000, u64::MAX - 2, u64::MAX] {
            assert_eq!(
                derive_start(&memory, &shape, far, &none),
                Ok(None),
                "{far:#x}"
            );
        }
        memory.set_gone(true);
        assert_eq!(
            derive_start(&memory, &shape, start, &none),
            Err(MemError::Gone)
        );
    }

    #[test]
    fn locate_reads_each_region_once() {
        let memory = FakeMemory::new();
        let mut dice = Dice(64);
        let shape = RingShape::default();
        assert!(memory.map(0x150_0000, &dice.bytes(0x3_0000)));
        assert!(memory.map(0x160_0000, &vec![0; 0x1_2345]));
        // The buffer lies in the middle of its region, so that everything
        // around it can be read.
        let client = busy_client(&memory, 0x180_0000, 0x2_0014, 0x2_0000, &mut dice);

        memory.clear_log();
        let found = locate(&memory, &shape, &known(), None, &Stale::new());
        assert!(matches!(found, Ok(Some(found)) if found.start == client.start));
        assert_eq!(memory.listings(), 1);
        let reads = memory.reads();

        // First every region from its first byte to its last, 64 KiB at a
        // time.
        let want = RegionFilter::private_read_write(0x1_0000, u64::MAX);
        let regions = memory.regions(want).expect("a client that is there");
        assert_eq!(regions.len(), 3);
        let mut sweep = Vec::new();
        for region in regions {
            let mut done = 0;
            while done < region.size {
                let len = (region.size - done).min(0x1_0000);
                sweep.push((region.base + done, len as usize));
                done += len;
            }
        }
        assert_eq!(reads[..sweep.len()], sweep[..]);
        // Then the bytes around the longest run, in three reads, one that asks
        // whether the client is still there, and the three reads of confirm.
        let after: Vec<usize> = reads[sweep.len()..].iter().map(|&(_, len)| len).collect();
        assert_eq!(after, [0x1_0000, 0x1_0000, 0x8C, 4, 4, 16, 0x1_0000]);
    }

    #[test]
    fn long_sweep_lists_regions_each_round() {
        let memory = FakeMemory::new();
        let mut dice = Dice(65);
        let shape = RingShape::default();
        assert!(memory.map(0x150_0000, &dice.bytes(0x2_8000)));
        let client = busy_client(&memory, 0x180_0000, 0x1_4014, 0x1_0000, &mut dice);
        let ring_region = 0x180_0000_u64;

        // In one round: one listing.
        memory.clear_log();
        let whole = sweep(&memory, &shape, &known(), SWEEP_ROUND, &[]).expect("a client");
        assert_eq!(memory.listings(), 1);
        assert!(!whole.is_empty() && whole.len() <= 12);
        assert!(
            whole.windows(2).all(|pair| pair[0] >= pair[1]),
            "longest first"
        );
        let in_buffer =
            |&(_, addr): &(usize, u64)| addr >= client.start && addr < client.start + 0x1_0000;
        assert!(whole.iter().all(in_buffer));

        // In rounds of 96 KiB: the first region is 160 KiB, so the first
        // round ends inside it, and the pieces of a round start where the
        // round before stopped.
        memory.clear_log();
        let cut = sweep(&memory, &shape, &known(), 0x1_8000, &[]).expect("a client");
        let total: u64 = [0x2_8000, 0x1_4014 + 0x1_000C + 8 + 0x1_0000_u64]
            .iter()
            .map(|size| size.next_multiple_of(PAGE))
            .sum();
        assert_eq!(memory.listings() as u64, total.div_ceil(0x1_8000));
        let reads = memory.reads();
        assert_eq!(
            reads,
            [
                // The first round: 96 KiB of the first region.
                (0x150_0000, 0x1_0000),
                (0x151_0000, 0x8000),
                // The second: the other 64 KiB of it, and 32 KiB of the
                // buffer's region.
                (0x151_8000, 0x1_0000),
                (ring_region, 0x8000),
                // The third and the fourth.
                (ring_region + 0x8000, 0x1_0000),
                (ring_region + 0x1_8000, 0x8000),
                (ring_region + 0x2_0000, 0x1_0000),
                (ring_region + 0x3_0000, 0x5000),
            ]
        );
        // Every byte was read once.
        let read: u64 = reads.iter().map(|&(_, len)| len as u64).sum();
        assert_eq!(read, total);
        // The buffer is found all the same.
        assert!(!cut.is_empty() && cut.iter().all(in_buffer));
        assert_eq!(find(&memory), Some(client.start));
    }

    /// Memory that lists one region more than it holds.
    struct Listing<'a> {
        memory: &'a FakeMemory,
        extra: Region,
    }

    impl Memory for Listing<'_> {
        fn read(&self, addr: u64, len: usize) -> Result<Wiped, MemError> {
            self.memory.read(addr, len)
        }

        fn regions(&self, want: RegionFilter) -> Result<Vec<Region>, MemError> {
            let mut regions = self.memory.regions(want)?;
            regions.push(self.extra);
            Ok(regions)
        }
    }

    #[test]
    fn region_that_cannot_be_read_passed_over() {
        let memory = FakeMemory::new();
        let mut dice = Dice(66);
        let shape = RingShape::default();
        let client = busy_client(&memory, 0x180_0000, 0x14, 0, &mut dice);
        // A region that is listed and cannot be read. It is given last,
        // though its address is the lowest.
        let listing = Listing {
            memory: &memory,
            extra: Region {
                base: 0x100_0000,
                size: 0x2_0000,
                protect: PAGE_READWRITE,
                kind: MEM_PRIVATE,
            },
        };
        assert_eq!(find(&listing), Some(client.start));

        // It does not count towards a round: with a round as long as the
        // buffer's region, one listing is enough for both.
        let round = (0x14 + 0x1_000C + 8_u64).next_multiple_of(PAGE);
        memory.clear_log();
        let found = sweep(&listing, &shape, &known(), round, &[]).expect("a client");
        assert!(!found.is_empty());
        assert_eq!(memory.listings(), 1);
        // The regions are read in the order of their addresses.
        assert_eq!(memory.reads()[0], (0x100_0000, 0x1_0000));

        // Regions that make no sense do no harm: one of no length, one
        // that reaches past the last address, one of another kind.
        for extra in [
            Region {
                base: 0x100_0000,
                size: 0,
                protect: PAGE_READWRITE,
                kind: MEM_PRIVATE,
            },
            Region {
                base: u64::MAX - 0x10,
                size: u64::MAX,
                protect: PAGE_READWRITE,
                kind: MEM_PRIVATE,
            },
            Region {
                base: 0x100_0000,
                size: 0x2_0000,
                protect: PAGE_READWRITE,
                kind: MEM_IMAGE,
            },
            Region {
                base: 0x180_0000,
                size: 0x3_0000,
                protect: PAGE_READWRITE,
                kind: MEM_PRIVATE,
            },
        ] {
            let listing = Listing {
                memory: &memory,
                extra,
            };
            assert_eq!(find(&listing), Some(client.start), "{extra:?}");
        }
    }

    #[test]
    fn a_client_that_is_gone_is_an_error() {
        let memory = FakeMemory::new();
        let mut dice = Dice(67);
        let shape = RingShape::default();
        let client = busy_client(&memory, 0x200_0000, 0x14, 0, &mut dice);
        let none = Stale::new();
        memory.set_gone(true);
        assert_eq!(
            locate(&memory, &shape, &known(), None, &none),
            Err(MemError::Gone)
        );
        let hint = Some(client.start);
        assert_eq!(
            locate(&memory, &shape, &known(), hint, &none),
            Err(MemError::Gone)
        );
        // Gone at any moment of the search.
        memory.set_gone(false);
        memory.clear_log();
        assert_eq!(find(&memory), Some(client.start));
        let reads = memory.reads().len();
        for after in 0..reads {
            memory.set_gone(false);
            memory.set_gone_after(after);
            assert_eq!(
                locate(&memory, &shape, &known(), None, &none),
                Err(MemError::Gone),
                "gone after {after} reads"
            );
        }
    }

    #[test]
    fn nothing_found_with_shape_not_usable() {
        let memory = FakeMemory::new();
        let mut dice = Dice(68);
        let client = busy_client(&memory, 0x200_0000, 0x14, 0, &mut dice);
        let none = Stale::new();
        let good = RingShape::default();
        let unusable = [
            RingShape { size: 0, ..good },
            RingShape {
                write_field: 0x1_0007,
                ..good
            },
            RingShape {
                write_field: 0x2_0000,
                ..good
            },
            RingShape {
                size: usize::MAX,
                write_field: usize::MAX,
                ..good
            },
            RingShape {
                size: RingShape::MAX_SIZE + 1,
                write_field: RingShape::MAX_SIZE + 13,
                ..good
            },
        ];
        memory.clear_log();
        for shape in unusable {
            assert!(!shape.usable());
            assert!(!check(&memory, &shape, client.start));
            assert_eq!(confirm(&memory, &shape, client.start, 0, &none), Ok(0));
            assert_eq!(
                derive_start(&memory, &shape, client.start + 9, &none),
                Ok(None)
            );
            assert_eq!(locate(&memory, &shape, &known(), None, &none), Ok(None));
            let hint = Some(client.start);
            assert_eq!(locate(&memory, &shape, &known(), hint, &none), Ok(None));
            assert!(RingReader::new(shape, client.start, 0).is_none());
            assert!(sweep(&memory, &shape, &known(), SWEEP_ROUND, &[])
                .expect("no error")
                .is_empty());
        }
        // Not one byte was read for that.
        assert!(memory.reads().is_empty());
        assert_eq!(memory.listings(), 0);
        assert!(RingReader::new(good, client.start, 0).is_some());
    }

    // ---- Any bytes at all ----

    /// The bytes of a buffer made in one of several ways, and a write
    /// position that suits them.
    fn arbitrary_ring(dice: &mut Dice, shape: &RingShape, size: usize) -> (Vec<u8>, usize) {
        let mut ring = vec![0; size];
        let mut write = dice.below(size);
        match dice.below(6) {
            0 => {}
            1 => ring = dice.bytes(size),
            recipe => {
                // Frames from some place on, round the end, up to the write
                // position. Short ones in half of the cases, so that many
                // fit.
                let mut at = dice.below(size);
                let room = size - dice.below(size / 2 + 1);
                let mut used = 0;
                loop {
                    let number = match dice.below(12) {
                        0 => dice.roll() as u16,
                        1 => shape.max_number,
                        2 => shape.min_number,
                        _ => KNOWN[dice.below(KNOWN.len())],
                    };
                    let body = match (recipe, dice.below(10)) {
                        (_, 0) => {
                            let length = dice.below(9);
                            dice.bytes(length)
                        }
                        (_, 1) => Vec::new(),
                        (2 | 3, _) => vec![0x08, dice.roll() as u8 & 0x7F, 0x10, 0x01],
                        _ => payload(dice),
                    };
                    let one = frame(number, &body);
                    if used + one.len() > room {
                        break;
                    }
                    for (index, &byte) in one.iter().enumerate() {
                        ring[(at + index) % size] = byte;
                    }
                    at += one.len();
                    used += one.len();
                }
                write = at % size;
            }
        }
        // Now and then a few bytes are not what they were.
        for _ in 0..dice.below(3) * dice.below(2) {
            let at = dice.below(size);
            ring[at] = dice.roll() as u8;
        }
        (ring, write)
    }

    /// Puts `value` at `at` when it fits there.
    fn put_at(bytes: &mut [u8], at: Option<usize>, value: &[u8]) {
        let slot = at.and_then(|at| bytes.get_mut(at..at.checked_add(value.len())?));
        if let Some(slot) = slot {
            slot.copy_from_slice(value);
        }
    }

    #[test]
    fn any_buffer_and_position_never_panics() {
        let mut dice = Dice(86_243);
        let known = known();
        let mut cases = 0_u32;
        let mut real_shape = 0_u32;
        let mut polls_with_frames = 0_u32;
        let mut polls_with_loss = 0_u32;
        let mut moved = 0_u32;
        let mut located = 0_u32;
        let mut confirmed = 0_u32;
        let mut derived_some = 0_u32;
        for _ in 0..5_400 {
            // Mostly small buffers, so that the test is quick. Now and then
            // the real shape, and now and then a shape that makes no sense.
            let shape = match dice.below(450) {
                0 => RingShape::default(),
                1..=4 => RingShape {
                    size: dice.below(3) * 0x1_0000 * 300,
                    write_field: dice.below(0x2_0000),
                    ..RingShape::default()
                },
                5..=8 => RingShape {
                    size: 1 + dice.below(8),
                    write_field: 9 + dice.below(8),
                    max_frame: dice.below(12),
                    min_number: dice.below(3) as u16,
                    max_number: dice.roll() as u16,
                },
                _ => {
                    let size = 16 + dice.below(1500);
                    RingShape {
                        size,
                        write_field: size + 8 + 4 * dice.below(8),
                        max_frame: 4 + dice.below(200),
                        min_number: 1000 - dice.below(3) as u16,
                        max_number: 1000 + dice.below(2000) as u16,
                    }
                }
            };
            real_shape += u32::from(shape == RingShape::default());

            // The region: some bytes, the buffer, and the numbers after
            // it. The test maps at most 64 KiB, whatever the shape says,
            // and little for a shape that nothing is read with.
            let most = if shape.usable() { 0x1_0000 } else { 0x800 };
            let size = shape.size.clamp(1, most);
            let gap = shape.write_field.saturating_sub(size).min(0x1100);
            let lead = 4 * dice.below(24);
            let (ring, natural_write) = arbitrary_ring(&mut dice, &shape, size);
            let mut bytes = vec![0; lead];
            bytes.extend(&ring);
            bytes.resize(lead + size + gap + 16 + dice.below(64), 0);

            // The numbers around the buffer: mostly as they should be.
            let handle = match dice.below(6) {
                0 => 0,
                1 => dice.roll(),
                _ => 4 * (1 + dice.below(5000)) as u64,
            };
            let mark = match dice.below(6) {
                0 => dice.roll() as u32,
                1 => 0,
                _ => 1,
            };
            let zero = if dice.below(8) == 0 { dice.roll() } else { 0 };
            let mut write_now = match dice.below(8) {
                0 => dice.roll(),
                1 => size as u64,
                2 => dice.below(size) as u64,
                _ => natural_write as u64,
            };
            let field = lead.checked_add(shape.write_field);
            put_at(&mut bytes, lead.checked_sub(12), &handle.to_le_bytes());
            put_at(&mut bytes, lead.checked_sub(4), &mark.to_le_bytes());
            put_at(
                &mut bytes,
                field.and_then(|at| at.checked_sub(8)),
                &zero.to_le_bytes(),
            );
            put_at(&mut bytes, field, &write_now.to_le_bytes());

            let memory = FakeMemory::new();
            let base = 0x40_0000 + PAGE * dice.below(16) as u64;
            assert!(memory.map(base, &bytes));
            let start = base + lead as u64;
            let mut stale = Stale::new();
            if dice.below(10) == 0 {
                stale.insert(start, write_now);
            }
            let inside = start + dice.below(size) as u64;
            let hint = match dice.below(4) {
                0 => None,
                1 => Some(dice.roll()),
                _ => Some(start),
            };

            // Everything is asked. Nothing may panic, and what is said must
            // fit together.
            let checked = check(&memory, &shape, start);
            let counted = confirm(&memory, &shape, start, dice.below(10), &stale);
            let derived = derive_start(&memory, &shape, inside, &stale);
            let found = locate(&memory, &shape, &known, hint, &stale);
            let counted = counted.expect("a client that is there");
            if counted > 0 {
                assert!(checked && shape.usable());
                confirmed += 1;
            }
            if let Some(derived) = derived.expect("a client that is there") {
                assert!(check(&memory, &shape, derived));
                assert!(derived <= inside && inside - derived < shape.size as u64);
                assert!(!stale.contains_key(&derived));
                derived_some += 1;
            }
            if let Some(found) = found.expect("a client that is there") {
                assert!(check(&memory, &shape, found.start));
                assert!(found.frames >= 1);
                assert!(!stale.contains_key(&found.start));
                located += 1;
            }
            if !shape.usable() {
                assert!(!checked);
                assert!(RingReader::new(shape, start, 0).is_none());
            }

            // The frames that lead up to the write position, and up to any
            // other place.
            for turn in [natural_write, dice.below(size)] {
                let linear = [&ring[turn..], &ring[..turn]].concat();
                let chain = chain_from_end(&shape, &linear);
                let mut next = chain.first().copied();
                for &at in &chain {
                    assert_eq!(Some(at), next);
                    let length = header_ok(&shape, &linear, at).expect("a header");
                    next = Some(at + length);
                }
                assert!(chain.is_empty() || next == Some(linear.len()));
                let cut = &linear[..dice.below(linear.len() + 1)];
                let _ = chain_from_end(&shape, cut);
                let _ = header_ok(&shape, cut, dice.below(cut.len() + 8));
            }

            // A reader, polled while the client goes on in arbitrary ways.
            if let Some(mut reader) = RingReader::new(shape, start, 0) {
                let mut seq = 0;
                for step in 1..=4 {
                    match reader.poll(&memory, step) {
                        Ok(polled) => {
                            assert!(polled.lost < shape.size);
                            for one in &polled.frames {
                                seq += 1;
                                assert_eq!((one.seq, one.time), (seq, step));
                                assert!(one.number >= shape.min_number);
                                assert!(one.number <= shape.max_number);
                                assert!(one.payload.len() + 4 <= shape.max_frame);
                                assert_eq!(one.backlog, polled.frames[0].backlog);
                            }
                            let stats = reader.stats();
                            assert!(stats.pos.is_some_and(|pos| pos < shape.size));
                            assert!(stats.write.is_some_and(|write| write < shape.size));
                            assert_eq!(stats.frames, seq);
                            polls_with_frames += u32::from(!polled.frames.is_empty());
                            polls_with_loss += u32::from(polled.lost > 0);
                        }
                        Err(PollError::Moved) => {
                            assert!(write_now >= shape.size as u64);
                            moved += 1;
                        }
                        Err(PollError::Memory(error)) => panic!("{error} in memory that is there"),
                    }
                    // The client goes on.
                    match dice.below(7) {
                        0..=2 if write_now < size as u64 => {
                            // Whole frames at the write position.
                            let mut at = write_now as usize;
                            for _ in 0..1 + dice.below(4) {
                                let one =
                                    frame(KNOWN[dice.below(KNOWN.len())], &payload(&mut dice));
                                for &byte in one.iter().take(size) {
                                    assert!(memory.write(start + at as u64, &[byte]));
                                    at = (at + 1) % size;
                                }
                            }
                            write_now = at as u64;
                        }
                        3 => {
                            // Arbitrary bytes anywhere in the region.
                            let at = dice.below(bytes.len());
                            let length = 1 + dice.below(12);
                            let scrap = dice.bytes(length);
                            let _ = memory.write(base + at as u64, &scrap);
                            if let Ok(field) = memory.read(start + shape.write_field as u64, 8) {
                                write_now =
                                    u64::from_le_bytes(field[..].try_into().expect("8 bytes"));
                            }
                            continue;
                        }
                        4 => {
                            // A write position from anywhere.
                            write_now = match dice.below(3) {
                                0 => dice.roll(),
                                1 => size as u64 + dice.below(3) as u64,
                                _ => dice.below(size) as u64,
                            };
                        }
                        _ => {}
                    }
                    assert!(
                        memory.write(start + shape.write_field as u64, &write_now.to_le_bytes())
                    );
                }
            }
            cases += 1;
        }
        assert!(cases >= 5_000, "only {cases} cases");
        assert!(real_shape >= 5, "{real_shape} cases had the real shape");
        assert!(
            polls_with_frames > 2_000,
            "{polls_with_frames} polls gave frames"
        );
        assert!(
            polls_with_loss > 100,
            "{polls_with_loss} polls passed bytes over"
        );
        assert!(
            moved > 300,
            "{moved} polls found the write position outside"
        );
        assert!(confirmed > 300, "{confirmed} buffers were confirmed");
        assert!(derived_some > 100, "{derived_some} starts were worked out");
        assert!(located > 100, "{located} buffers were found");
    }
}
