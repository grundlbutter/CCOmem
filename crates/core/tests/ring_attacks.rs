//! Hard cases for the receive buffer, through the public functions only.

use std::cell::Cell;

use ccomem_core::frames::{frame_bytes, KnownNumbers};
use ccomem_core::mem::{
    MemError, Memory, Region, RegionFilter, Wiped, MEM_PRIVATE, PAGE_READWRITE,
};
use ccomem_core::ring::{
    check, confirm, derive_start, locate, PollError, RingReader, RingShape, Stale,
};

const BASE: u64 = 0x200_0000;
const START: u64 = BASE + 0x14;

/// One region. The client can end after a number of reads, and answers can
/// have a wrong length.
struct OneRegion {
    base: u64,
    bytes: Vec<u8>,
    reads: Cell<usize>,
    gone_after: usize,
    wrong_by: isize,
}

impl OneRegion {
    fn new(base: u64, len: usize) -> OneRegion {
        OneRegion {
            base,
            bytes: vec![0; len],
            reads: Cell::new(0),
            gone_after: usize::MAX,
            wrong_by: 0,
        }
    }

    fn put(&mut self, addr: u64, bytes: &[u8]) {
        let at = (addr - self.base) as usize;
        self.bytes[at..at + bytes.len()].copy_from_slice(bytes);
    }
}

impl Memory for OneRegion {
    fn read(&self, addr: u64, len: usize) -> Result<Wiped, MemError> {
        self.reads.set(self.reads.get() + 1);
        if self.reads.get() > self.gone_after {
            return Err(MemError::Gone);
        }
        let at = addr.checked_sub(self.base).ok_or(MemError::Unreadable)? as usize;
        let end = at.checked_add(len).ok_or(MemError::Unreadable)?;
        let mut out = self
            .bytes
            .get(at..end)
            .ok_or(MemError::Unreadable)?
            .to_vec();
        out.resize(len.saturating_add_signed(self.wrong_by), 0xAA);
        Ok(out.into())
    }

    fn regions(&self, _want: RegionFilter) -> Result<Vec<Region>, MemError> {
        if self.reads.get() >= self.gone_after {
            return Err(MemError::Gone);
        }
        // Not filtered, on purpose: the caller must do it again.
        Ok(vec![Region {
            base: self.base,
            size: self.bytes.len() as u64,
            protect: PAGE_READWRITE,
            kind: MEM_PRIVATE,
        }])
    }
}

fn known() -> KnownNumbers {
    [1001].into_iter().collect()
}

/// A frame of 12 bytes with a payload of three fields.
fn small_frame(value: u8) -> Vec<u8> {
    frame_bytes(1001, &[0x08, value & 0x7F, 0x10, 1, 0x18, 1, 0x20, 1]).expect("a short payload")
}

/// A buffer with one run of 60 frames in it, far from the ends of the
/// stretches that the search looks at. So the search has one run to go by.
fn young_buffer() -> OneRegion {
    let mut memory = OneRegion::new(BASE, 0x1_2000);
    memory.put(START - 12, &0x120_u64.to_le_bytes());
    memory.put(START - 4, &1_u32.to_le_bytes());
    let run: Vec<u8> = (0..60).flat_map(small_frame).collect();
    memory.put(START + 0x2000, &run);
    let write = 0x2000 + run.len() as u64;
    memory.put(START + 0x1_000C, &write.to_le_bytes());
    memory
}

#[test]
fn a_client_that_ends_during_the_search_is_an_error_with_one_run_too() {
    let shape = RingShape::default();
    let mut memory = young_buffer();
    let found = locate(&memory, &shape, &known(), None, &Stale::new());
    assert_eq!(found.map(|found| found.map(|f| f.start)), Ok(Some(START)));
    let reads = memory.reads.get();
    let mut wrong = Vec::new();
    for after in 0..reads {
        memory.reads.set(0);
        memory.gone_after = after;
        let found = locate(&memory, &shape, &known(), None, &Stale::new());
        if found != Err(MemError::Gone) {
            wrong.push((after, found));
        }
    }
    assert!(wrong.is_empty(), "of {reads} reads: {wrong:?}");
}

#[test]
fn a_length_that_can_never_be_in_the_buffer_does_not_hold_up_the_reader() {
    // The longest believed frame is longer than the buffer.
    let shape = RingShape {
        size: 512,
        write_field: 524,
        max_frame: 1000,
        ..RingShape::default()
    };
    let mut memory = OneRegion::new(BASE, 0x1000);
    // Such a shape may also be refused as not usable.
    let Some(mut reader) = RingReader::new(shape, START, 0) else {
        return;
    };
    assert_eq!(reader.poll(&memory, 0).expect("a poll").frames.len(), 0);
    // Four bytes that read as the header of a frame of 900 bytes, then good
    // frames, one for each poll.
    memory.put(START, &[0x84, 0x03, 0xE9, 0x03]);
    let mut at = 4;
    let mut got = 0;
    for now in 1..=40 {
        memory.put(START + at, &small_frame(now as u8));
        at += 12;
        memory.put(START + 524, &at.to_le_bytes());
        got += reader.poll(&memory, now).expect("a poll").frames.len();
    }
    assert!(got > 30, "{got} of 40 frames, {:?}", reader.stats());
}

#[test]
fn answers_of_a_wrong_length_and_addresses_at_the_ends_are_refused() {
    let shape = RingShape::default();
    let none = Stale::new();
    for wrong_by in [-1, 1, -70_000] {
        let mut memory = young_buffer();
        memory.wrong_by = wrong_by;
        assert!(!check(&memory, &shape, START));
        assert_eq!(confirm(&memory, &shape, START, 1, &none), Ok(0));
        assert_eq!(locate(&memory, &shape, &known(), None, &none), Ok(None));
        let mut reader = RingReader::new(shape, START, 0).expect("a usable shape");
        assert_eq!(
            reader.poll(&memory, 1),
            Err(PollError::Memory(MemError::Unreadable))
        );
    }
    let memory = young_buffer();
    for start in [0, 1, 3, 4, 12, u64::MAX, u64::MAX - 0x1_0010] {
        assert!(!check(&memory, &shape, start));
        assert_eq!(confirm(&memory, &shape, start, 0, &none), Ok(0));
        assert_eq!(derive_start(&memory, &shape, start, &none), Ok(None));
        let mut reader = RingReader::new(shape, start, 0).expect("a usable shape");
        assert!(reader.poll(&memory, 1).is_err());
    }
}
