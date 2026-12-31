//! A game client's memory, reached through a trait.
//!
//! CCOmem only reads. This crate makes no Windows calls, so it never reads
//! memory itself. The code that looks at a client's memory is handed
//! something that implements [`Memory`]. In the program that is a running
//! game client, opened for reading. In tests it is a stand-in made of byte
//! vectors (`testkit::FakeMemory`), so every test runs without the game.
//!
//! - [`Memory::read`] gives the bytes at an address: all of them or an
//!   error, never a part.
//! - [`Memory::regions`] lists the stretches of memory that are in use.
//! - [`read_whole`], [`read_filled`] and [`read_filled_counted`] read a
//!   range of any length through a [`Memory`]. They never ask it for more
//!   than [`MAX_READ`] bytes in one call.

#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic
    )
)]

use std::fmt;
use std::ops::{Deref, DerefMut};

/// The size of a page of memory, in bytes. Windows decides page by page
/// whether memory can be read.
pub const PAGE: u64 = 4096;

/// The most bytes this crate asks a [`Memory`] for in one call: 64 KiB.
pub const MAX_READ: usize = 0x1_0000;

/// A Windows page protection: the bytes may be read and not written.
pub const PAGE_READONLY: u32 = 0x02;

/// A Windows page protection: the bytes may be read and written.
pub const PAGE_READWRITE: u32 = 0x04;

/// A kind of region: memory that the process asked for, for its own data.
pub const MEM_PRIVATE: u32 = 0x2_0000;

/// A kind of region: the view of a file, or memory shared with others.
pub const MEM_MAPPED: u32 = 0x4_0000;

/// A kind of region: part of a program file that was loaded to be run.
pub const MEM_IMAGE: u32 = 0x100_0000;

/// Bytes that were read from a game client's memory. What the game received
/// lies there, chat among it, so the bytes do not outlast their use: they are
/// overwritten with zeros before the memory they lie in is given back.
///
/// It reads as a slice of bytes. Printing it shows only how many there are.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Wiped(Vec<u8>);

#[cfg(test)]
thread_local! {
    /// How many times a value that went away was wiped on this thread.
    static WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Wiped {
    /// No bytes yet, and room for `len` of them.
    pub fn with_room(len: usize) -> Wiped {
        Wiped(Vec::with_capacity(len))
    }

    /// `len` zeros, to be filled.
    pub fn zeros(len: usize) -> Wiped {
        Wiped(vec![0; len])
    }

    /// Adds bytes at the end.
    pub fn add(&mut self, bytes: &[u8]) {
        let len = self.0.len().saturating_add(bytes.len());
        if len > self.0.capacity() {
            // The vector would move by itself and leave the bytes behind.
            // The old place is wiped here instead.
            let mut larger = Wiped::with_room(len.max(self.0.capacity().saturating_mul(2)));
            larger.0.extend_from_slice(&self.0);
            std::mem::swap(self, &mut larger);
        }
        self.0.extend_from_slice(bytes);
    }

    /// Adds `count` zeros at the end.
    fn add_zeros(&mut self, count: usize) {
        self.add(&Wiped::zeros(count));
    }

    /// Overwrites all of the memory that it holds with zeros, also what lies
    /// after its last byte.
    pub fn wipe(&mut self) {
        self.0.clear();
        self.0.resize(self.0.capacity(), 0);
        // Nobody reads the zeros. This keeps the compiler from leaving them
        // out for that.
        std::hint::black_box(self.0.as_mut_slice());
    }
}

impl Drop for Wiped {
    fn drop(&mut self) {
        self.wipe();
        #[cfg(test)]
        WIPES.with(|wipes| wipes.set(wipes.get() + 1));
    }
}

impl From<Vec<u8>> for Wiped {
    fn from(bytes: Vec<u8>) -> Wiped {
        Wiped(bytes)
    }
}

impl From<&[u8]> for Wiped {
    fn from(bytes: &[u8]) -> Wiped {
        Wiped(bytes.to_vec())
    }
}

impl Deref for Wiped {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl DerefMut for Wiped {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

impl PartialEq<Vec<u8>> for Wiped {
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.0 == *other
    }
}

impl fmt::Debug for Wiped {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} bytes", self.0.len())
    }
}

/// Why memory could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemError {
    /// The game client has ended. Nothing more can be read from it.
    Gone,
    /// Not every byte of the range could be read: a part of it is not in
    /// use, or may not be read.
    Unreadable,
    /// More bytes were asked for than one read gives.
    TooLarge,
}

impl fmt::Display for MemError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            MemError::Gone => "the game client is gone",
            MemError::Unreadable => "the range could not be read",
            MemError::TooLarge => "too many bytes were asked for in one read",
        })
    }
}

impl std::error::Error for MemError {}

/// A stretch of memory that is in use. The kind and the page protection
/// are numbers as Windows gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    /// The address of its first byte.
    pub base: u64,
    /// Its length in bytes.
    pub size: u64,
    /// What may be done with its bytes, for example [`PAGE_READWRITE`].
    pub protect: u32,
    /// What it is: [`MEM_PRIVATE`], [`MEM_MAPPED`] or [`MEM_IMAGE`].
    pub kind: u32,
}

/// Which regions are asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionFilter {
    /// Only regions of this kind. `None`: any kind.
    pub kind: Option<u32>,
    /// Only regions with exactly this page protection. `None`: any.
    ///
    /// The whole number must be equal. So [`PAGE_READWRITE`] finds plain
    /// read-write memory and leaves out read-write memory that has one more
    /// flag set, such as the memory a graphics card is written through.
    pub protect: Option<u32>,
    /// Only regions of at least this many bytes.
    pub min_size: u64,
    /// Only regions of at most this many bytes. `u64::MAX`: no limit.
    pub max_size: u64,
}

impl RegionFilter {
    /// Private read-write regions whose size is from `min_size` to
    /// `max_size` bytes. This is where a program keeps its own data.
    pub fn private_read_write(min_size: u64, max_size: u64) -> RegionFilter {
        RegionFilter {
            kind: Some(MEM_PRIVATE),
            protect: Some(PAGE_READWRITE),
            min_size,
            max_size,
        }
    }

    /// Whether a region is one of those asked for. Everything that
    /// implements [`Memory`] should use this, so that all of them choose
    /// alike.
    pub fn passes(&self, region: &Region) -> bool {
        self.kind.is_none_or(|kind| kind == region.kind)
            && self.protect.is_none_or(|protect| protect == region.protect)
            && self.min_size <= region.size
            && region.size <= self.max_size
    }
}

impl Default for RegionFilter {
    /// Every region.
    fn default() -> RegionFilter {
        RegionFilter {
            kind: None,
            protect: None,
            min_size: 0,
            max_size: u64::MAX,
        }
    }
}

/// The memory of one game client, for reading only.
pub trait Memory {
    /// The `len` bytes at `addr`: all of them, or an error. Never a part.
    ///
    /// - [`MemError::Unreadable`] when a byte of the range cannot be read.
    /// - [`MemError::Gone`] when the client has ended.
    /// - [`MemError::TooLarge`] when `len` is more than one read gives. A
    ///   read of up to [`MAX_READ`] bytes must not be refused for its
    ///   length.
    fn read(&self, addr: u64, len: usize) -> Result<Wiped, MemError>;

    /// The regions that are in use and can be read, and that pass the
    /// filter, in the order of their addresses.
    fn regions(&self, want: RegionFilter) -> Result<Vec<Region>, MemError>;
}

/// The `len` bytes at `addr`, all of them or an error, like
/// [`Memory::read`]. A long range is read in pieces of at most [`MAX_READ`]
/// bytes, one after the other, from the lowest address up.
///
/// An answer of the wrong length counts as [`MemError::Unreadable`].
pub fn read_whole(memory: &dyn Memory, addr: u64, len: usize) -> Result<Wiped, MemError> {
    let mut out = Wiped::with_room(len.min(MAX_READ));
    while out.len() < len {
        let want = (len - out.len()).min(MAX_READ);
        let at = address(addr, out.len()).ok_or(MemError::Unreadable)?;
        out.add(&read_exactly(memory, at, want)?);
    }
    Ok(out)
}

/// The `len` bytes at `addr`, with zeros in place of every page that cannot
/// be read. So a range that reaches past the memory in use is not an error:
/// the part in use is given, and the rest reads as zeros.
///
/// Whether bytes can be read goes by whole pages of [`PAGE`] bytes: when one
/// byte of a page cannot be read, zeros stand for the whole page. Like
/// [`read_whole`], this never asks for more than [`MAX_READ`] bytes in one
/// call.
///
/// The errors [`MemError::Gone`] and [`MemError::TooLarge`] are passed on.
pub fn read_filled(memory: &dyn Memory, addr: u64, len: usize) -> Result<Wiped, MemError> {
    read_filled_counted(memory, addr, len).map(|(bytes, _)| bytes)
}

/// Like [`read_filled`], and also says how many of the bytes could not be
/// read, so that zeros stand for them. When that number is `len`, not one
/// byte of the range could be read.
pub fn read_filled_counted(
    memory: &dyn Memory,
    addr: u64,
    len: usize,
) -> Result<(Wiped, usize), MemError> {
    let mut out = Wiped::with_room(len.min(MAX_READ));
    let mut missing = 0;
    while out.len() < len {
        let want = (len - out.len()).min(MAX_READ);
        let Some(at) = address(addr, out.len()) else {
            // Past the last address there is nothing to read.
            missing += len - out.len();
            out.add_zeros(len - out.len());
            break;
        };
        match read_exactly(memory, at, want) {
            Ok(bytes) => out.add(&bytes),
            Err(MemError::Unreadable) => {
                missing += fill_page_by_page(memory, at, want, &mut out)?;
            }
            Err(other) => return Err(other),
        }
    }
    Ok((out, missing))
}

/// Adds the `len` bytes at `addr` to `out`, read one page at a time, with
/// zeros for each page that cannot be read. Gives the number of bytes that
/// zeros stand for.
fn fill_page_by_page(
    memory: &dyn Memory,
    addr: u64,
    len: usize,
    out: &mut Wiped,
) -> Result<usize, MemError> {
    let mut done = 0;
    let mut missing = 0;
    while done < len {
        let left = len - done;
        let Some(at) = address(addr, done) else {
            out.add_zeros(left);
            missing += left;
            break;
        };
        // From `at` to the end of the page that it lies in, or less.
        let step =
            usize::try_from(PAGE - at % PAGE).map_or(left, |to_page_end| to_page_end.min(left));
        match read_exactly(memory, at, step) {
            Ok(bytes) => out.add(&bytes),
            Err(MemError::Unreadable) => {
                out.add_zeros(step);
                missing += step;
            }
            Err(other) => return Err(other),
        }
        done += step;
    }
    Ok(missing)
}

/// One call of [`Memory::read`], with the answer held to its length.
fn read_exactly(memory: &dyn Memory, addr: u64, len: usize) -> Result<Wiped, MemError> {
    let bytes = memory.read(addr, len)?;
    if bytes.len() == len {
        Ok(bytes)
    } else {
        Err(MemError::Unreadable)
    }
}

/// The address `by` bytes after `addr`. `None` when there is no such
/// address.
fn address(addr: u64, by: usize) -> Option<u64> {
    addr.checked_add(u64::try_from(by).ok()?)
}

#[cfg(any(test, feature = "testkit"))]
pub mod testkit {
    //! A stand-in for a game client's memory, for tests.

    use super::{
        MemError, Memory, Region, RegionFilter, Wiped, MAX_READ, MEM_PRIVATE, PAGE, PAGE_READWRITE,
    };
    use std::cell::{Cell, RefCell};

    /// One region of a [`FakeMemory`].
    struct Block {
        base: u64,
        bytes: Vec<u8>,
        protect: u32,
        kind: u32,
    }

    impl Block {
        /// Where `addr` lies in this block, if it does.
        fn find(&self, addr: u64) -> Option<usize> {
            let inside = usize::try_from(addr.checked_sub(self.base)?).ok()?;
            (inside < self.bytes.len()).then_some(inside)
        }
    }

    /// The parts of the blocks that a range covers, in order: which block,
    /// where in it, and how many bytes. `None` when a byte of the range is
    /// in no block.
    fn parts(blocks: &[Block], addr: u64, len: usize) -> Option<Vec<(usize, usize, usize)>> {
        let mut out = Vec::new();
        let mut done = 0;
        while done < len {
            let at = addr.checked_add(u64::try_from(done).ok()?)?;
            let (index, inside, block) = blocks
                .iter()
                .enumerate()
                .find_map(|(index, block)| Some((index, block.find(at)?, block)))?;
            let count = (block.bytes.len() - inside).min(len - done);
            out.push((index, inside, count));
            done += count;
        }
        Some(out)
    }

    /// A write that waits for some reads to be answered first.
    struct Later {
        reads: usize,
        addr: u64,
        bytes: Vec<u8>,
    }

    /// Memory made of byte vectors at chosen addresses. Code under test
    /// reads it through [`Memory`]. The test maps regions, writes bytes into
    /// them, and can ask what was read.
    ///
    /// Like real memory, a region covers whole pages: it starts at the page
    /// that its address lies in and ends at the end of a page. The bytes
    /// added for that are zeros.
    ///
    /// Every method takes `&self`, so a test can keep writing while other
    /// parts of the test hold the memory too.
    pub struct FakeMemory {
        blocks: RefCell<Vec<Block>>,
        gone: Cell<bool>,
        /// How many more reads are answered before the client is gone.
        gone_after: Cell<Option<usize>>,
        max_read: Cell<usize>,
        log: RefCell<Vec<(u64, usize)>>,
        listings: Cell<usize>,
        later: RefCell<Vec<Later>>,
    }

    impl FakeMemory {
        /// Memory with no region in it. One read gives up to [`MAX_READ`]
        /// bytes.
        pub fn new() -> FakeMemory {
            FakeMemory {
                blocks: RefCell::new(Vec::new()),
                gone: Cell::new(false),
                gone_after: Cell::new(None),
                max_read: Cell::new(MAX_READ),
                log: RefCell::new(Vec::new()),
                listings: Cell::new(0),
                later: RefCell::new(Vec::new()),
            }
        }

        /// Puts a private read-write region at `addr` that holds `bytes`.
        /// Says whether it did. See [`FakeMemory::map_as`].
        pub fn map(&self, addr: u64, bytes: &[u8]) -> bool {
            self.map_as(addr, bytes, PAGE_READWRITE, MEM_PRIVATE)
        }

        /// Puts a region of the given page protection and kind at `addr` that
        /// holds `bytes`. Says whether it did: nothing is mapped when
        /// `bytes` is empty, when the region would reach past the last
        /// address, or when one of its pages is in a region already.
        pub fn map_as(&self, addr: u64, bytes: &[u8], protect: u32, kind: u32) -> bool {
            self.try_map(addr, bytes, protect, kind).is_some()
        }

        fn try_map(&self, addr: u64, bytes: &[u8], protect: u32, kind: u32) -> Option<()> {
            if bytes.is_empty() {
                return None;
            }
            let page = usize::try_from(PAGE).ok()?;
            let base = addr - addr % PAGE;
            let front = usize::try_from(addr - base).ok()?;
            let used = front.checked_add(bytes.len())?;
            let size = used.checked_next_multiple_of(page)?;
            let end = base.checked_add(u64::try_from(size).ok()?)?;
            let mut blocks = self.blocks.borrow_mut();
            let in_use = blocks.iter().any(|block| {
                let block_end = block.base + block.bytes.len() as u64;
                block.base < end && base < block_end
            });
            if in_use {
                return None;
            }
            let mut padded = vec![0; size];
            padded.get_mut(front..used)?.copy_from_slice(bytes);
            let at = blocks.partition_point(|block| block.base < base);
            blocks.insert(
                at,
                Block {
                    base,
                    bytes: padded,
                    protect,
                    kind,
                },
            );
            Some(())
        }

        /// Takes away the region that `addr` lies in. Says whether there was
        /// one.
        pub fn unmap(&self, addr: u64) -> bool {
            let mut blocks = self.blocks.borrow_mut();
            let before = blocks.len();
            blocks.retain(|block| block.find(addr).is_none());
            blocks.len() < before
        }

        /// Writes `bytes` at `addr`, as the game would. Says whether it did:
        /// when a byte of the range is in no region, nothing is written.
        pub fn write(&self, addr: u64, bytes: &[u8]) -> bool {
            self.try_write(addr, bytes).is_some()
        }

        fn try_write(&self, addr: u64, bytes: &[u8]) -> Option<()> {
            let mut blocks = self.blocks.borrow_mut();
            let parts = parts(&blocks, addr, bytes.len())?;
            let mut rest = bytes;
            for (index, inside, count) in parts {
                let (now, later) = rest.split_at_checked(count)?;
                let block = blocks.get_mut(index)?;
                block
                    .bytes
                    .get_mut(inside..inside + count)?
                    .copy_from_slice(now);
                rest = later;
            }
            Some(())
        }

        /// Writes `bytes` at `addr` later: right after `reads` more reads
        /// were answered. With `reads` of 0 it writes now. This is how a
        /// test lets the game write between two reads of the code under
        /// test.
        pub fn write_after(&self, reads: usize, addr: u64, bytes: &[u8]) {
            if reads == 0 {
                self.write(addr, bytes);
                return;
            }
            self.later.borrow_mut().push(Later {
                reads,
                addr,
                bytes: bytes.to_vec(),
            });
        }

        /// What a read gives, without the log and the later writes.
        fn answer(&self, addr: u64, len: usize) -> Result<Vec<u8>, MemError> {
            if self.gone.get() {
                return Err(MemError::Gone);
            }
            if len > self.max_read.get() {
                return Err(MemError::TooLarge);
            }
            let blocks = self.blocks.borrow();
            let parts = parts(&blocks, addr, len).ok_or(MemError::Unreadable)?;
            let mut out = Vec::with_capacity(len);
            for (index, inside, count) in parts {
                let part = blocks
                    .get(index)
                    .and_then(|block| block.bytes.get(inside..inside + count))
                    .ok_or(MemError::Unreadable)?;
                out.extend_from_slice(part);
            }
            Ok(out)
        }

        /// Counts one read off every later write, and does those whose
        /// reads are all done, in the order they were asked for.
        fn after_a_read(&self) {
            let due: Vec<Later> = {
                let mut later = self.later.borrow_mut();
                for write in later.iter_mut() {
                    write.reads = write.reads.saturating_sub(1);
                }
                let (due, waiting) = later.drain(..).partition(|write| write.reads == 0);
                *later = waiting;
                due
            };
            for write in due {
                self.write(write.addr, &write.bytes);
            }
            if let Some(reads) = self.gone_after.get() {
                if reads <= 1 {
                    self.set_gone(true);
                } else {
                    self.gone_after.set(Some(reads - 1));
                }
            }
        }

        /// From now on every read and every listing fails with
        /// [`MemError::Gone`], or works again. Either way, an end that
        /// [`FakeMemory::set_gone_after`] was still counting down to is
        /// called off.
        pub fn set_gone(&self, gone: bool) {
            self.gone.set(gone);
            self.gone_after.set(None);
        }

        /// Lets the client end later: right after `reads` more reads were
        /// answered. With `reads` of 0 it is gone now. This is how a test
        /// lets the client end in the middle of what the code under test
        /// does.
        pub fn set_gone_after(&self, reads: usize) {
            if reads == 0 {
                self.set_gone(true);
            } else {
                self.gone_after.set(Some(reads));
            }
        }

        /// From now on a read of more than `bytes` bytes fails with
        /// [`MemError::TooLarge`].
        pub fn set_max_read(&self, bytes: usize) {
            self.max_read.set(bytes);
        }

        /// Every read that was asked for since the log was last cleared, as
        /// (address, length), in order. Reads that failed are in it too.
        pub fn reads(&self) -> Vec<(u64, usize)> {
            self.log.borrow().clone()
        }

        /// How many times the regions were listed since the log was last
        /// cleared.
        pub fn listings(&self) -> usize {
            self.listings.get()
        }

        /// Forgets the reads and the listings counted so far.
        pub fn clear_log(&self) {
            self.log.borrow_mut().clear();
            self.listings.set(0);
        }
    }

    impl Default for FakeMemory {
        fn default() -> FakeMemory {
            FakeMemory::new()
        }
    }

    impl Memory for FakeMemory {
        fn read(&self, addr: u64, len: usize) -> Result<Wiped, MemError> {
            self.log.borrow_mut().push((addr, len));
            let answer = self.answer(addr, len);
            self.after_a_read();
            answer.map(Wiped::from)
        }

        fn regions(&self, want: RegionFilter) -> Result<Vec<Region>, MemError> {
            self.listings.set(self.listings.get() + 1);
            if self.gone.get() {
                return Err(MemError::Gone);
            }
            let blocks = self.blocks.borrow();
            Ok(blocks
                .iter()
                .map(|block| Region {
                    base: block.base,
                    size: block.bytes.len() as u64,
                    protect: block.protect,
                    kind: block.kind,
                })
                .filter(|region| want.passes(region))
                .collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::FakeMemory;
    use super::*;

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

    /// Bytes that say where they are: byte `i` is `seed + i`, cut to a
    /// byte.
    fn pattern(seed: u8, length: usize) -> Vec<u8> {
        (0..length).map(|i| seed.wrapping_add(i as u8)).collect()
    }

    const PAGE_SIZE: usize = PAGE as usize;

    // ---- The stand-in memory ----

    #[test]
    fn what_was_read_is_wiped() {
        // A live buffer: every byte of its room is 0 afterwards.
        let mut bytes = Wiped::with_room(16);
        bytes.add(b"what somebody said"); // it had to move for this
        assert_eq!(&bytes[..4], b"what");
        bytes.0.truncate(4);
        bytes.wipe();
        assert!(bytes.len() >= 18 && bytes.iter().all(|byte| *byte == 0));
        assert_eq!(format!("{bytes:?}"), format!("{} bytes", bytes.len()));
    }

    #[test]
    fn a_buffer_that_goes_away_is_wiped() {
        let wipes = || WIPES.with(std::cell::Cell::get);
        let before = wipes();
        drop(Wiped::from(vec![1, 2, 3]));
        assert_eq!(wipes(), before + 1);
        // One that has to move wipes the place it leaves.
        let mut bytes = Wiped::with_room(2);
        bytes.add(&[1, 2]);
        assert_eq!(wipes(), before + 1);
        bytes.add(&[3]);
        assert_eq!(wipes(), before + 2);
        assert_eq!(bytes, vec![1, 2, 3]);
        // Every piece of a long read, and the whole.
        let memory = FakeMemory::new();
        memory.map(0x10_0000, &vec![7; 3 * MAX_READ]);
        let before = wipes();
        let whole = read_whole(&memory, 0x10_0000, 3 * MAX_READ).unwrap();
        assert!(wipes() >= before + 3);
        let before = wipes();
        drop(whole);
        assert_eq!(wipes(), before + 1);
    }

    #[test]
    fn what_is_mapped_can_be_read_back() {
        let memory = FakeMemory::new();
        let bytes = pattern(7, 3 * PAGE_SIZE);
        assert!(memory.map(0x40_0000, &bytes));
        assert_eq!(
            memory.read(0x40_0000, bytes.len()),
            Ok(bytes.clone().into())
        );
        assert_eq!(
            memory.read(0x40_0000 + 100, 50),
            Ok(bytes[100..150].to_vec().into())
        );
        // The last byte, alone.
        let last = 0x40_0000 + bytes.len() as u64 - 1;
        assert_eq!(
            memory.read(last, 1),
            Ok(vec![bytes[bytes.len() - 1]].into())
        );
    }

    #[test]
    fn a_read_is_all_of_the_range_or_an_error() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &pattern(1, PAGE_SIZE)));
        let end = 0x40_0000 + PAGE;
        // Nothing is mapped there at all.
        assert_eq!(memory.read(0x10_0000, 16), Err(MemError::Unreadable));
        // One byte too far at the end, and one byte too early at the start.
        assert_eq!(memory.read(end - 8, 9), Err(MemError::Unreadable));
        assert_eq!(memory.read(0x40_0000 - 1, 8), Err(MemError::Unreadable));
        assert_eq!(memory.read(end, 1), Err(MemError::Unreadable));
        // Up to the very end is fine.
        assert_eq!(memory.read(end - 8, 8).map(|bytes| bytes.len()), Ok(8));
    }

    #[test]
    fn a_read_of_no_bytes_gives_no_bytes() {
        let memory = FakeMemory::new();
        assert_eq!(memory.read(0x10_0000, 0), Ok(Vec::new().into()));
        assert_eq!(memory.read(u64::MAX, 0), Ok(Vec::new().into()));
    }

    #[test]
    fn a_read_can_go_from_one_region_into_the_next() {
        let memory = FakeMemory::new();
        let first = pattern(10, PAGE_SIZE);
        let second = pattern(200, 2 * PAGE_SIZE);
        assert!(memory.map(0x40_0000, &first));
        assert!(memory.map(0x40_0000 + PAGE, &second));
        let got = memory
            .read(0x40_0000 + PAGE - 4, 8)
            .expect("both are mapped");
        assert_eq!(got[..4], first[PAGE_SIZE - 4..]);
        assert_eq!(got[4..], second[..4]);
        // With a page between them that nobody mapped, the read fails.
        let apart = FakeMemory::new();
        assert!(apart.map(0x40_0000, &first));
        assert!(apart.map(0x40_0000 + 2 * PAGE, &second));
        assert_eq!(
            apart.read(0x40_0000 + PAGE - 4, PAGE_SIZE + 8),
            Err(MemError::Unreadable)
        );
    }

    #[test]
    fn a_region_covers_whole_pages() {
        let memory = FakeMemory::new();
        // 100 bytes that start 20 bytes into a page.
        assert!(memory.map(0x40_0014, &pattern(1, 100)));
        assert_eq!(
            memory.regions(RegionFilter::default()),
            Ok(vec![Region {
                base: 0x40_0000,
                size: PAGE,
                protect: PAGE_READWRITE,
                kind: MEM_PRIVATE,
            }])
        );
        let page = memory.read(0x40_0000, PAGE_SIZE).expect("one whole page");
        assert_eq!(page[..0x14], [0; 0x14]);
        assert_eq!(page[0x14..0x14 + 100], pattern(1, 100)[..]);
        assert!(page[0x14 + 100..].iter().all(|&byte| byte == 0));
        // One byte more than a page takes two pages.
        let larger = FakeMemory::new();
        assert!(larger.map(0x80_0000, &pattern(1, PAGE_SIZE + 1)));
        let regions = larger.regions(RegionFilter::default()).expect("not gone");
        assert_eq!(regions[0].size, 2 * PAGE);
    }

    #[test]
    fn regions_may_not_overlap_and_must_fit() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &pattern(1, 2 * PAGE_SIZE)));
        // The same pages, a part of them, or only a part of one page.
        assert!(!memory.map(0x40_0000, &[1]));
        assert!(!memory.map(0x40_0000 + PAGE, &[1]));
        assert!(!memory.map(0x40_0000 - 1, &[1, 2]));
        assert!(!memory.map(0x40_0000 + 2 * PAGE - 1, &[1]));
        // Right before and right after is fine.
        assert!(memory.map(0x40_0000 - PAGE, &[1]));
        assert!(memory.map(0x40_0000 + 2 * PAGE, &[1]));
        // No bytes are no region, and nothing reaches past the last address.
        assert!(!memory.map(0x90_0000, &[]));
        assert!(!memory.map(u64::MAX, &[1]));
        assert!(!memory.map(u64::MAX - PAGE, &pattern(1, PAGE_SIZE)));
        assert_eq!(
            memory
                .regions(RegionFilter::default())
                .map(|list| list.len()),
            Ok(3)
        );
    }

    #[test]
    fn regions_are_listed_in_the_order_of_their_addresses() {
        let memory = FakeMemory::new();
        assert!(memory.map_as(0x90_0000, &[1], PAGE_READONLY, MEM_IMAGE));
        assert!(memory.map(0x40_0000, &pattern(1, 3 * PAGE_SIZE)));
        assert!(memory.map_as(
            0x60_0000,
            &pattern(1, PAGE_SIZE),
            PAGE_READWRITE,
            MEM_MAPPED
        ));
        let all = memory.regions(RegionFilter::default()).expect("not gone");
        assert_eq!(
            all,
            [
                Region {
                    base: 0x40_0000,
                    size: 3 * PAGE,
                    protect: PAGE_READWRITE,
                    kind: MEM_PRIVATE,
                },
                Region {
                    base: 0x60_0000,
                    size: PAGE,
                    protect: PAGE_READWRITE,
                    kind: MEM_MAPPED,
                },
                Region {
                    base: 0x90_0000,
                    size: PAGE,
                    protect: PAGE_READONLY,
                    kind: MEM_IMAGE,
                },
            ]
        );
        // The filter is applied by the memory itself.
        let private = memory
            .regions(RegionFilter::private_read_write(0, u64::MAX))
            .expect("not gone");
        assert_eq!(private, all[..1]);
        let large = RegionFilter {
            min_size: 2 * PAGE,
            ..RegionFilter::default()
        };
        assert_eq!(memory.regions(large), Ok(all[..1].to_vec()));
        assert_eq!(memory.listings(), 3);
    }

    #[test]
    fn the_test_can_write_into_what_is_mapped() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &[0; 64]));
        assert!(memory.write(0x40_0010, b"Alpha"));
        assert_eq!(memory.read(0x40_0010, 5), Ok(b"Alpha".to_vec().into()));
        assert_eq!(memory.read(0x40_000F, 7), Ok(b"\0Alpha\0".to_vec().into()));
        // A write that does not fit changes nothing, not even the part that
        // would fit.
        assert!(!memory.write(0x40_0000 + PAGE - 2, b"Bravo"));
        assert_eq!(memory.read(0x40_0000 + PAGE - 2, 2), Ok(vec![0, 0].into()));
        assert!(!memory.write(0x10_0000, b"Bravo"));
        assert!(!memory.write(u64::MAX, b"Bravo"));
        // A write of no bytes is fine anywhere.
        assert!(memory.write(0x10_0000, b""));
        // Across two regions that touch.
        assert!(memory.map(0x40_0000 + PAGE, &[0; 8]));
        assert!(memory.write(0x40_0000 + PAGE - 2, b"Bravo"));
        assert_eq!(
            memory.read(0x40_0000 + PAGE - 2, 5),
            Ok(b"Bravo".to_vec().into())
        );
    }

    #[test]
    fn a_region_that_was_unmapped_cannot_be_read() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &pattern(1, 2 * PAGE_SIZE)));
        assert!(memory.map(0x80_0000, &[9]));
        // Any address inside names the region.
        assert!(memory.unmap(0x40_0000 + PAGE + 5));
        assert_eq!(memory.read(0x40_0000, 1), Err(MemError::Unreadable));
        assert_eq!(memory.read(0x80_0000, 1), Ok(vec![9].into()));
        assert!(!memory.unmap(0x40_0000));
        assert!(!memory.write(0x40_0000, &[1]));
        // The pages are free again.
        assert!(memory.map(0x40_0000, &[5]));
        assert_eq!(memory.read(0x40_0000, 1), Ok(vec![5].into()));
    }

    #[test]
    fn a_client_that_is_gone_gives_nothing() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &[1, 2, 3]));
        memory.set_gone(true);
        assert_eq!(memory.read(0x40_0000, 3), Err(MemError::Gone));
        assert_eq!(memory.read(0x10_0000, 3), Err(MemError::Gone));
        assert_eq!(memory.regions(RegionFilter::default()), Err(MemError::Gone));
        memory.set_gone(false);
        assert_eq!(memory.read(0x40_0000, 3), Ok(vec![1, 2, 3].into()));
    }

    #[test]
    fn a_client_can_be_gone_after_some_reads() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &pattern(1, 64)));
        memory.set_gone_after(2);
        // Listing the regions is not a read.
        assert!(memory.regions(RegionFilter::default()).is_ok());
        assert!(memory.read(0x40_0000, 4).is_ok());
        // A read that fails is a read too.
        assert_eq!(memory.read(0x10_0000, 4), Err(MemError::Unreadable));
        assert_eq!(memory.read(0x40_0000, 4), Err(MemError::Gone));
        assert_eq!(memory.regions(RegionFilter::default()), Err(MemError::Gone));
        // It can come back, and the count does not start again by itself.
        memory.set_gone(false);
        for _ in 0..5 {
            assert!(memory.read(0x40_0000, 4).is_ok());
        }
        // After no reads: now.
        memory.set_gone_after(0);
        assert_eq!(memory.read(0x40_0000, 4), Err(MemError::Gone));
        // Coming back takes a count that was still running away.
        memory.set_gone(false);
        memory.set_gone_after(3);
        memory.set_gone(false);
        for _ in 0..5 {
            assert!(memory.read(0x40_0000, 4).is_ok());
        }
    }

    #[test]
    fn one_read_gives_up_to_the_most_and_no_more() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &pattern(3, MAX_READ + PAGE_SIZE)));
        assert_eq!(
            memory.read(0x40_0000, MAX_READ).map(|bytes| bytes.len()),
            Ok(MAX_READ)
        );
        assert_eq!(
            memory.read(0x40_0000, MAX_READ + 1),
            Err(MemError::TooLarge)
        );
        assert_eq!(memory.read(0x10_0000, usize::MAX), Err(MemError::TooLarge));
        memory.set_max_read(16);
        assert_eq!(memory.read(0x40_0000, 16).map(|bytes| bytes.len()), Ok(16));
        assert_eq!(memory.read(0x40_0000, 17), Err(MemError::TooLarge));
    }

    #[test]
    fn the_log_says_what_was_asked_for() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &[0; 64]));
        assert!(memory.reads().is_empty());
        let _ = memory.read(0x40_0000, 8);
        let _ = memory.read(0x10_0000, 4);
        let _ = memory.read(0x40_0020, 0);
        assert_eq!(
            memory.reads(),
            [(0x40_0000, 8), (0x10_0000, 4), (0x40_0020, 0)]
        );
        let _ = memory.regions(RegionFilter::default());
        assert_eq!(memory.listings(), 1);
        memory.clear_log();
        assert!(memory.reads().is_empty());
        assert_eq!(memory.listings(), 0);
        // Writing and mapping are the test's own doing and are not logged.
        assert!(memory.write(0x40_0000, &[1]));
        assert!(memory.reads().is_empty());
    }

    #[test]
    fn a_later_write_happens_after_the_reads_it_waits_for() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &[0; 16]));
        memory.write_after(2, 0x40_0000, &[7, 7]);
        memory.write_after(2, 0x40_0004, &[8]);
        memory.write_after(3, 0x40_0000, &[9]);
        // The first read and the second still see the old bytes.
        assert_eq!(memory.read(0x40_0000, 6), Ok(vec![0, 0, 0, 0, 0, 0].into()));
        assert_eq!(memory.read(0x40_0000, 6), Ok(vec![0, 0, 0, 0, 0, 0].into()));
        // Both writes that waited for two reads are done now.
        assert_eq!(memory.read(0x40_0000, 6), Ok(vec![7, 7, 0, 0, 8, 0].into()));
        assert_eq!(memory.read(0x40_0000, 6), Ok(vec![9, 7, 0, 0, 8, 0].into()));
        // A read that fails counts as a read. Waiting for no read is now.
        memory.write_after(1, 0x40_0008, &[5]);
        assert_eq!(memory.read(0x10_0000, 1), Err(MemError::Unreadable));
        assert_eq!(memory.read(0x40_0008, 1), Ok(vec![5].into()));
        memory.write_after(0, 0x40_0009, &[6]);
        assert_eq!(memory.read(0x40_0009, 1), Ok(vec![6].into()));
        // A later write that does not fit is dropped.
        memory.write_after(1, 0x10_0000, &[1]);
        assert_eq!(memory.read(0x40_0009, 1), Ok(vec![6].into()));
        assert_eq!(memory.read(0x10_0000, 1), Err(MemError::Unreadable));
    }

    // ---- The filter ----

    #[test]
    fn the_filter_goes_by_kind_page_protection_and_size() {
        let region = Region {
            base: 0x40_0000,
            size: 0x2_0000,
            protect: PAGE_READWRITE,
            kind: MEM_PRIVATE,
        };
        assert!(RegionFilter::default().passes(&region));
        let exact = RegionFilter {
            kind: Some(MEM_PRIVATE),
            protect: Some(PAGE_READWRITE),
            min_size: 0x2_0000,
            max_size: 0x2_0000,
        };
        assert!(exact.passes(&region));
        assert_eq!(RegionFilter::private_read_write(0x2_0000, 0x2_0000), exact);
        // Each of the four can refuse it alone.
        let other_kind = RegionFilter {
            kind: Some(MEM_MAPPED),
            ..exact
        };
        let other_page_protection = RegionFilter {
            protect: Some(PAGE_READONLY),
            ..exact
        };
        let too_small = RegionFilter {
            min_size: 0x2_0001,
            max_size: u64::MAX,
            ..exact
        };
        let too_large = RegionFilter {
            min_size: 0,
            max_size: 0x1_FFFF,
            ..exact
        };
        for filter in [other_kind, other_page_protection, too_small, too_large] {
            assert!(!filter.passes(&region), "{filter:?}");
        }
        // A size range that is the wrong way round holds no size.
        assert!(!RegionFilter::private_read_write(9, 1).passes(&region));
    }

    #[test]
    fn the_page_protection_must_be_the_same_number() {
        // Read-write with one more flag set is not plain read-write.
        let with_a_flag = Region {
            base: 0x40_0000,
            size: 0x1_0000,
            protect: PAGE_READWRITE | 0x400,
            kind: MEM_PRIVATE,
        };
        let filter = RegionFilter::private_read_write(0, u64::MAX);
        assert!(!filter.passes(&with_a_flag));
        assert!(filter.passes(&Region {
            protect: PAGE_READWRITE,
            ..with_a_flag
        }));
        assert_eq!(
            (
                PAGE_READONLY,
                PAGE_READWRITE,
                MEM_PRIVATE,
                MEM_MAPPED,
                MEM_IMAGE
            ),
            (0x02, 0x04, 0x2_0000, 0x4_0000, 0x100_0000)
        );
    }

    // ---- Reading a range of any length ----

    #[test]
    fn a_long_range_is_read_in_pieces_of_at_most_the_most() {
        let memory = FakeMemory::new();
        let bytes = pattern(5, 2 * MAX_READ + 1234);
        assert!(memory.map(0x40_0000, &bytes));
        assert_eq!(
            read_whole(&memory, 0x40_0000, bytes.len()),
            Ok(bytes.clone().into())
        );
        let at = |offset: usize| 0x40_0000 + offset as u64;
        assert_eq!(
            memory.reads(),
            [
                (at(0), MAX_READ),
                (at(MAX_READ), MAX_READ),
                (at(2 * MAX_READ), 1234)
            ]
        );
        memory.clear_log();
        assert_eq!(
            read_filled(&memory, 0x40_0000, bytes.len()),
            Ok(bytes.clone().into())
        );
        assert_eq!(memory.reads().len(), 3);
        // A short range is one read, and no bytes are no read at all.
        memory.clear_log();
        assert_eq!(
            read_whole(&memory, at(10), 20),
            Ok(bytes[10..30].to_vec().into())
        );
        assert_eq!(
            read_filled(&memory, at(10), 20),
            Ok(bytes[10..30].to_vec().into())
        );
        assert_eq!(memory.reads(), [(at(10), 20), (at(10), 20)]);
        memory.clear_log();
        assert_eq!(read_whole(&memory, at(10), 0), Ok(Vec::new().into()));
        assert_eq!(read_filled(&memory, 0x10_0000, 0), Ok(Vec::new().into()));
        assert!(memory.reads().is_empty());
        assert_eq!(MAX_READ, 65536);
    }

    #[test]
    fn read_whole_fails_when_a_part_cannot_be_read() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &pattern(5, MAX_READ + PAGE_SIZE)));
        let length = MAX_READ + PAGE_SIZE;
        assert_eq!(
            read_whole(&memory, 0x40_0000, length + 1),
            Err(MemError::Unreadable)
        );
        assert_eq!(read_whole(&memory, 0x10_0000, 8), Err(MemError::Unreadable));
        assert_eq!(
            read_whole(&memory, u64::MAX - 3, 8),
            Err(MemError::Unreadable)
        );
        memory.set_gone(true);
        assert_eq!(read_whole(&memory, 0x40_0000, 8), Err(MemError::Gone));
        memory.set_gone(false);
        memory.set_max_read(100);
        assert_eq!(read_whole(&memory, 0x40_0000, 101), Err(MemError::TooLarge));
    }

    #[test]
    fn read_filled_gives_zeros_for_pages_that_cannot_be_read() {
        let memory = FakeMemory::new();
        let low = pattern(1, 2 * PAGE_SIZE);
        let high = pattern(101, PAGE_SIZE);
        assert!(memory.map(0x40_0000, &low));
        // One page is left out between the two.
        assert!(memory.map(0x40_0000 + 3 * PAGE, &high));

        // From half a page before the first region to half a page after the
        // second.
        let half = PAGE_SIZE / 2;
        let start = 0x40_0000 - half as u64;
        let got = read_filled(&memory, start, 5 * PAGE_SIZE).expect("holes are not errors");
        let mut expected = vec![0; half];
        expected.extend(&low);
        expected.extend(vec![0; PAGE_SIZE]);
        expected.extend(&high);
        expected.extend(vec![0; half]);
        assert_eq!(got, expected);

        // A range with nothing in it at all reads as zeros.
        assert_eq!(
            read_filled(&memory, 0x10_0000, 100),
            Ok(vec![0; 100].into())
        );
        // So does a range at the last address there is.
        assert_eq!(read_filled(&memory, u64::MAX - 3, 8), Ok(vec![0; 8].into()));
        // A range that starts and ends inside one page of a region.
        assert_eq!(
            read_filled(&memory, 0x40_0000 + 10, 20),
            Ok(low[10..30].to_vec().into())
        );
    }

    #[test]
    fn read_filled_counted_says_how_many_bytes_could_not_be_read() {
        let memory = FakeMemory::new();
        let low = pattern(1, 2 * PAGE_SIZE);
        let high = pattern(101, PAGE_SIZE);
        assert!(memory.map(0x40_0000, &low));
        assert!(memory.map(0x40_0000 + 3 * PAGE, &high));
        let half = PAGE_SIZE / 2;

        // All of the range can be read.
        let whole = read_filled_counted(&memory, 0x40_0000, 2 * PAGE_SIZE);
        assert_eq!(whole, Ok((low.clone().into(), 0)));
        // Half a page before the first region, the page between the two,
        // and half a page after the second cannot.
        let start = 0x40_0000 - half as u64;
        let (bytes, missing) =
            read_filled_counted(&memory, start, 5 * PAGE_SIZE).expect("holes are not errors");
        assert_eq!(missing, 2 * PAGE_SIZE);
        assert_eq!(read_filled(&memory, start, 5 * PAGE_SIZE), Ok(bytes));
        // Nothing of the range can be read.
        assert_eq!(
            read_filled_counted(&memory, 0x10_0000, 3 * PAGE_SIZE + 5),
            Ok((vec![0; 3 * PAGE_SIZE + 5].into(), 3 * PAGE_SIZE + 5))
        );
        assert_eq!(
            read_filled_counted(&memory, u64::MAX - 3, 8),
            Ok((vec![0; 8].into(), 8))
        );
        // A range longer than one read gives, with a hole in its middle.
        let big = FakeMemory::new();
        let block = pattern(7, MAX_READ);
        assert!(big.map(0x100_0000, &block));
        assert!(big.map(0x100_0000 + 2 * MAX_READ as u64, &block));
        let (bytes, missing) =
            read_filled_counted(&big, 0x100_0000, 3 * MAX_READ).expect("holes are not errors");
        assert_eq!(missing, MAX_READ);
        assert_eq!(bytes.len(), 3 * MAX_READ);
        assert_eq!(bytes[..MAX_READ], block[..]);
        assert!(bytes[MAX_READ..2 * MAX_READ].iter().all(|&byte| byte == 0));
        assert_eq!(bytes[2 * MAX_READ..], block[..]);
        // No bytes asked for: none missing.
        assert_eq!(
            read_filled_counted(&memory, 0x10_0000, 0),
            Ok((Vec::new().into(), 0))
        );
        // The other errors are passed on.
        memory.set_gone(true);
        assert_eq!(
            read_filled_counted(&memory, 0x40_0000, 16),
            Err(MemError::Gone)
        );
    }

    #[test]
    fn read_filled_asks_page_by_page_only_where_it_must() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &pattern(1, 4 * PAGE_SIZE)));
        // Two pages in use, then two that are not.
        let start = 0x40_0000 + 2 * PAGE + 16;
        let got = read_filled(&memory, start, 4 * PAGE_SIZE - 32).expect("holes are not errors");
        assert_eq!(got.len(), 4 * PAGE_SIZE - 32);
        assert_eq!(
            memory.reads(),
            [
                // All of it at once: that fails.
                (start, 4 * PAGE_SIZE - 32),
                // Then to the end of each page.
                (start, PAGE_SIZE - 16),
                (0x40_0000 + 3 * PAGE, PAGE_SIZE),
                (0x40_0000 + 4 * PAGE, PAGE_SIZE),
                (0x40_0000 + 5 * PAGE, PAGE_SIZE - 16),
            ]
        );
    }

    #[test]
    fn read_filled_passes_on_the_other_errors() {
        let memory = FakeMemory::new();
        assert!(memory.map(0x40_0000, &pattern(1, PAGE_SIZE)));
        memory.set_gone(true);
        assert_eq!(read_filled(&memory, 0x40_0000, 8), Err(MemError::Gone));
        assert_eq!(read_filled(&memory, 0x10_0000, 8), Err(MemError::Gone));
        memory.set_gone(false);
        memory.set_max_read(100);
        assert_eq!(
            read_filled(&memory, 0x40_0000, 101),
            Err(MemError::TooLarge)
        );
        assert_eq!(
            read_filled(&memory, 0x40_0000, 100).map(|bytes| bytes.len()),
            Ok(100)
        );
    }

    /// Memory that answers every read with fewer bytes than were asked for.
    struct ShortAnswers;

    impl Memory for ShortAnswers {
        fn read(&self, _addr: u64, len: usize) -> Result<Wiped, MemError> {
            Ok(vec![0xAA; len / 2].into())
        }

        fn regions(&self, _want: RegionFilter) -> Result<Vec<Region>, MemError> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn an_answer_of_the_wrong_length_is_not_believed() {
        assert_eq!(
            read_whole(&ShortAnswers, 0x40_0000, 64),
            Err(MemError::Unreadable)
        );
        // The filled read gives zeros in its place, and the right length.
        assert_eq!(
            read_filled(&ShortAnswers, 0x40_0000, 64),
            Ok(vec![0; 64].into())
        );
        assert_eq!(
            read_filled(&ShortAnswers, 0x40_0000, 3 * PAGE_SIZE + 5).map(|bytes| bytes.len()),
            Ok(3 * PAGE_SIZE + 5)
        );
    }

    #[test]
    fn errors_read_as_sentences() {
        let errors = [MemError::Gone, MemError::Unreadable, MemError::TooLarge];
        let mut seen = Vec::new();
        for error in errors {
            let sentence = error.to_string();
            assert!(sentence.len() > 10, "{error:?}");
            assert!(!seen.contains(&sentence), "{error:?}");
            seen.push(sentence);
        }
        let boxed: Box<dyn std::error::Error> = Box::new(MemError::Gone);
        assert_eq!(boxed.to_string(), "the game client is gone");
    }

    // ---- Any memory, any read ----

    /// What the stand-in memory should hold, kept in the simplest way there
    /// is: one entry for each byte of a small range of addresses, `None`
    /// where nothing is mapped. The range starts one page below `LOW`.
    struct Model(Vec<Option<u8>>);

    const LOW: u64 = 0x40_0000;

    impl Model {
        /// The entries for the `len` bytes at `addr`.
        fn range(&mut self, addr: u64, len: usize) -> &mut [Option<u8>] {
            let start = (addr - (LOW - PAGE)) as usize;
            &mut self.0[start..start + len]
        }

        /// What a read gives that wants every byte.
        fn strict(&mut self, addr: u64, len: usize) -> Option<Vec<u8>> {
            self.range(addr, len).iter().copied().collect()
        }

        /// What a read gives that takes zeros for what is not there.
        fn filled(&mut self, addr: u64, len: usize) -> Vec<u8> {
            let entries = self.range(addr, len).iter();
            entries.map(|entry| entry.unwrap_or(0)).collect()
        }
    }

    #[test]
    fn arbitrary_memory_and_reads_agree_with_a_simple_model() {
        let mut dice = Dice(40_961);
        // Regions start in the first 24 pages above `LOW` and are at most 3
        // pages long. Reads start at most one page below `LOW` and are
        // shorter than 3 pages. So 32 pages hold everything.
        let pages = 24_usize;
        let mut strict_ok = 0_u32;
        let mut strict_refused = 0_u32;
        let mut with_holes = 0_u32;
        for _ in 0..500 {
            let memory = FakeMemory::new();
            let mut model = Model(vec![None; 32 * PAGE_SIZE]);
            // A few regions. One that would overlap another is refused and
            // changes nothing.
            for _ in 0..1 + dice.below(5) {
                let at = dice.below(pages * PAGE_SIZE);
                let length = 1 + dice.below(3 * PAGE_SIZE);
                let bytes = dice.bytes(length);
                let first_page = LOW + (at / PAGE_SIZE) as u64 * PAGE;
                let whole_pages = (at % PAGE_SIZE + length).div_ceil(PAGE_SIZE) * PAGE_SIZE;
                let free = model
                    .range(first_page, whole_pages)
                    .iter()
                    .all(Option::is_none);
                assert_eq!(memory.map(LOW + at as u64, &bytes), free);
                if free {
                    model.range(first_page, whole_pages).fill(Some(0));
                    for (entry, &byte) in
                        model.range(LOW + at as u64, length).iter_mut().zip(&bytes)
                    {
                        *entry = Some(byte);
                    }
                }
            }
            for _ in 0..30 {
                let addr = LOW - PAGE + dice.below((pages + 5) * PAGE_SIZE) as u64;
                let len = match dice.below(4) {
                    0 => dice.below(16),
                    1 => dice.below(PAGE_SIZE),
                    _ => dice.below(3 * PAGE_SIZE),
                };
                match dice.below(5) {
                    0 => {
                        let bytes = dice.bytes(len.min(600));
                        let fits = model.strict(addr, bytes.len()).is_some();
                        assert_eq!(memory.write(addr, &bytes), fits);
                        if fits {
                            for (entry, &byte) in
                                model.range(addr, bytes.len()).iter_mut().zip(&bytes)
                            {
                                *entry = Some(byte);
                            }
                        }
                    }
                    1 | 2 => {
                        let expected = model.strict(addr, len);
                        assert_eq!(memory.read(addr, len).ok().as_deref(), expected.as_deref());
                        assert_eq!(
                            read_whole(&memory, addr, len).ok().as_deref(),
                            expected.as_deref()
                        );
                        if expected.is_some() {
                            strict_ok += 1;
                        } else {
                            strict_refused += 1;
                        }
                    }
                    _ => {
                        let expected = model.filled(addr, len);
                        let got = read_filled(&memory, addr, len).expect("never an error here");
                        assert_eq!(got, expected);
                        let whole = model.strict(addr, len).is_some();
                        with_holes += u32::from(!whole && expected.iter().any(|&byte| byte != 0));
                    }
                }
            }
            // No read ever asked for more than the most.
            assert!(memory.reads().iter().all(|&(_, len)| len <= MAX_READ));
        }
        assert!(strict_ok > 300, "{strict_ok} reads were answered");
        assert!(strict_refused > 300, "{strict_refused} reads were refused");
        assert!(with_holes > 300, "{with_holes} filled reads had a hole");
    }

    #[test]
    fn arbitrary_addresses_and_lengths_never_panic() {
        let mut dice = Dice(8_191);
        let mut answered = 0_u32;
        for _ in 0..120 {
            // Fresh memory now and then, so that it does not fill up with
            // the regions mapped below.
            let memory = FakeMemory::new();
            assert!(memory.map(LOW, &pattern(1, 3 * PAGE_SIZE)));
            assert!(memory.map(u64::MAX - 2 * PAGE + 1, &[1; 16]));
            for _ in 0..50 {
                let addr = match dice.below(6) {
                    0 => dice.roll(),
                    1 => u64::MAX - dice.below(3 * PAGE_SIZE) as u64,
                    2 => dice.below(64) as u64,
                    _ => LOW - PAGE + dice.below(5 * PAGE_SIZE) as u64,
                };
                let len = match dice.below(6) {
                    0 => usize::MAX - dice.below(4),
                    1 => MAX_READ + dice.below(4),
                    2 => dice.below(4),
                    _ => dice.below(2 * PAGE_SIZE),
                };
                match memory.read(addr, len) {
                    Ok(bytes) => {
                        assert_eq!(bytes.len(), len);
                        answered += 1;
                    }
                    Err(error) => {
                        assert!(matches!(error, MemError::Unreadable | MemError::TooLarge))
                    }
                }
                // The two readers of long ranges take lengths that a test
                // can hold in memory.
                let len = len.min(MAX_READ + 2 * PAGE_SIZE);
                if let Ok(bytes) = read_whole(&memory, addr, len) {
                    assert_eq!(bytes.len(), len);
                }
                let filled = read_filled(&memory, addr, len);
                assert_eq!(filled.map(|bytes| bytes.len()), Ok(len));
                let _ = memory.write(addr, &[0xEE; 3]);
                if dice.below(8) == 0 {
                    let _ = memory.unmap(addr);
                    let _ = memory.map(addr, &[1, 2, 3]);
                }
                memory.write_after(dice.below(3), addr, &[0xDD; 2]);
            }
        }
        assert!(answered > 500, "{answered} reads were answered");
    }
}
