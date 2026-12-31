//! A made-up receive buffer, as a game client keeps it, and made-up messages to put into it.

#![allow(dead_code)]

use ccomem_core::frames::frame_bytes;
use ccomem_core::mem::testkit::FakeMemory;
use ccomem_core::pb::{encode, Value};
use ccomem_core::ring::RingShape;

/// How many bytes the buffer takes with the numbers around it.
pub const BLOCK: usize = 0x1_1000;

/// How many messages are in a new one. A search takes no notice of a buffer with few.
pub const HISTORY: usize = 100;

/// A receive buffer. It says what to write and where; a test writes it.
pub struct FakeRing {
    /// The address of its first byte.
    pub start: u64,
    write: usize,
}

impl FakeRing {
    /// A buffer in the block of [`BLOCK`] bytes at `block`, with [`HISTORY`] messages of no
    /// interest in it already.
    pub fn new(block: u64) -> (FakeRing, Vec<(u64, Vec<u8>)>) {
        let mut ring = FakeRing {
            start: block + 0x40,
            write: 0,
        };
        let mut writes = vec![
            (ring.start - 12, 0x1A4_u64.to_le_bytes().to_vec()),
            (ring.start - 4, 1_u32.to_le_bytes().to_vec()),
        ];
        for number in 0..HISTORY as u64 {
            let fields = [1, 2, 3].map(|field| (field, Value::Varint(1_000 + number)));
            writes.extend(ring.push(1010, &encode(&fields)));
        }
        (ring, writes)
    }

    /// The same, written into a region of its own.
    pub fn lay(memory: &FakeMemory, block: u64) -> FakeRing {
        assert!(memory.map(block, &vec![0; BLOCK]));
        let (ring, writes) = FakeRing::new(block);
        put(memory, &writes);
        ring
    }

    /// One more message arrives. A message that does not fit goes on at the start.
    pub fn push(&mut self, number: u16, payload: &[u8]) -> Vec<(u64, Vec<u8>)> {
        self.raw(&frame_bytes(number, payload).unwrap())
    }

    /// Any bytes arrive.
    pub fn raw(&mut self, bytes: &[u8]) -> Vec<(u64, Vec<u8>)> {
        let shape = RingShape::default();
        let (first, rest) = bytes.split_at(bytes.len().min(shape.size - self.write));
        let at = self.start + self.write as u64;
        self.write = (self.write + bytes.len()) % shape.size;
        let field = self.start + shape.write_field as u64;
        let write = (self.write as u64).to_le_bytes().to_vec();
        vec![
            (at, first.to_vec()),
            (self.start, rest.to_vec()),
            (field, write),
        ]
    }

    /// One more message arrives in a made-up memory.
    pub fn say(&mut self, memory: &FakeMemory, number: u16, payload: &[u8]) {
        put(memory, &self.push(number, payload));
    }
}

/// Writes all of this.
pub fn put(memory: &FakeMemory, writes: &[(u64, Vec<u8>)]) {
    for (addr, bytes) in writes.iter().filter(|(_, bytes)| !bytes.is_empty()) {
        assert!(memory.write(*addr, bytes));
    }
}

/// The record of an item in a warehouse.
fn record(uid: u64) -> Vec<u8> {
    encode(&[(1, Value::Varint(uid)), (2, Value::Varint(1_088_000))])
}

/// Message 1102: the whole list of the open warehouse.
pub fn list(uids: &[u64]) -> (u16, Vec<u8>) {
    let records: Vec<Vec<u8>> = uids.iter().map(|uid| record(*uid)).collect();
    let mut fields = vec![(2, Value::Varint(1)), (6, Value::Varint(60))];
    fields.extend(records.iter().map(|one| (5, Value::Bytes(one))));
    (1102, encode(&fields))
}

/// Message 1102: an item was put into the open warehouse.
pub fn deposit(uid: u64) -> (u16, Vec<u8>) {
    let one = record(uid);
    let fields = [
        (2, Value::Varint(2)),
        (4, Value::Varint(uid)),
        (5, Value::Bytes(&one)),
    ];
    (1102, encode(&fields))
}

/// Message 1009: the gold of the warehouses.
pub fn gold(amount: u64) -> (u16, Vec<u8>) {
    (
        1009,
        encode(&[(2, Value::Varint(amount)), (5, Value::Varint(9))]),
    )
}

/// Message 1009: an item left the bag.
pub fn item_gone(uid: u64) -> (u16, Vec<u8>) {
    (
        1009,
        encode(&[(1, Value::Varint(uid)), (5, Value::Varint(3))]),
    )
}

/// Message 1017: one attribute of a character.
pub fn attribute(uid: u64, which: u64, value: u64) -> (u16, Vec<u8>) {
    let one = encode(&[
        (1, Value::Varint(uid)),
        (2, Value::Varint(which)),
        (3, Value::Varint(value)),
    ]);
    (1017, encode(&[(1, Value::Bytes(&one))]))
}

/// Message 2032: a line that an NPC says.
pub fn line(words: &str) -> (u16, Vec<u8>) {
    let fields = [(6, Value::Varint(1)), (7, Value::Bytes(words.as_bytes()))];
    (2032, encode(&fields))
}

/// Message 7015: the Compose Bank has so much of one category.
pub fn compose(category: u64, amount: u64) -> (u16, Vec<u8>) {
    let one = encode(&[(1, Value::Varint(category)), (2, Value::Varint(amount))]);
    (7015, encode(&[(COMPOSE_FIELD, Value::Bytes(&one))]))
}

const COMPOSE_FIELD: u32 = 2;
