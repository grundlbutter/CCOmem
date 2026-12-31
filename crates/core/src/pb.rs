//! Protobuf wire data without a schema: a strict reader and a small writer.
//!
//! The messages that the game client receives are plain protobuf: varints,
//! fixed 32-bit and 64-bit numbers, and length-delimited fields that hold
//! text or a nested message. There are no groups, and field numbers are
//! small.
//!
//! The reader never guesses. Bytes that do not parse exactly to their last
//! byte are refused with [`Malformed`]. That is what lets other code tell a
//! real message from bytes that only look like one. No input makes the
//! reader panic.
//!
//! - [`fields`] gives every field in the order it was written.
//! - [`decode`] gives a map from field number to the values of that field.
//! - [`one`] and [`many`] look a field up in such a map.
//! - [`sint`] and [`text`] read a value as a signed number or as text.
//! - [`encode`] writes fields. Tests and stand-in data use it.
//!
//! ```
//! use ccomem_core::pb::{self, Value};
//!
//! let bytes = pb::encode(&[(1, Value::Varint(150)), (2, Value::Bytes(b"Alpha"))]);
//! assert_eq!(bytes, [0x08, 0x96, 0x01, 0x12, 0x05, b'A', b'l', b'p', b'h', b'a']);
//!
//! let message = pb::decode(&bytes).expect("these bytes are a message");
//! assert_eq!(pb::one(&message, 1), Some(Value::Varint(150)));
//! assert_eq!(pb::text(pb::one(&message, 2)), "Alpha");
//!
//! // One byte too few, and nothing of the message is believed.
//! assert!(pb::try_decode(&bytes[..9]).is_none());
//! ```

use std::collections::BTreeMap;
use std::fmt;

use crate::gbk;

/// The largest field number that the reader accepts. The messages read here
/// use small numbers only, so a large one means "these bytes are not a
/// message".
pub const MAX_FIELD: u32 = 4095;

/// Wire type 0: a varint.
pub const VARINT: u8 = 0;

/// Wire type 1: eight bytes, the low byte first.
pub const FIXED64: u8 = 1;

/// Wire type 2: a length, then that many bytes.
pub const BYTES: u8 = 2;

/// Wire type 5: four bytes, the low byte first.
pub const FIXED32: u8 = 5;

/// Why bytes were refused: they are not a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Malformed {
    /// The bytes end in the middle of a varint.
    VarintCutOff,
    /// A varint goes on after its tenth byte.
    VarintTooLong,
    /// A field number is 0 or above [`MAX_FIELD`].
    FieldNumber,
    /// A wire type is 3, 4, 6 or 7. The reader takes 0, 1, 2 and 5 only.
    WireType,
    /// A length-delimited field says it is longer than the bytes left.
    LengthPastEnd,
    /// Fewer than four bytes are left for a fixed 32-bit value.
    Fixed32CutOff,
    /// Fewer than eight bytes are left for a fixed 64-bit value.
    Fixed64CutOff,
}

impl fmt::Display for Malformed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Malformed::VarintCutOff => "the bytes end in the middle of a varint",
            Malformed::VarintTooLong => "a varint is longer than ten bytes",
            Malformed::FieldNumber => "a field number is 0 or above 4095",
            Malformed::WireType => "a wire type is not 0, 1, 2 or 5",
            Malformed::LengthPastEnd => "a length-delimited field runs past the end",
            Malformed::Fixed32CutOff => "a fixed 32-bit value runs past the end",
            Malformed::Fixed64CutOff => "a fixed 64-bit value runs past the end",
        })
    }
}

impl std::error::Error for Malformed {}

/// The value of one field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value<'a> {
    /// Wire type 0.
    Varint(u64),
    /// Wire type 1.
    Fixed64(u64),
    /// Wire type 2: text, a nested message or any other bytes. The reader
    /// borrows them from its input and does not copy them.
    Bytes(&'a [u8]),
    /// Wire type 5.
    Fixed32(u32),
}

impl<'a> Value<'a> {
    /// The wire type that this kind of value has: 0, 1, 2 or 5.
    pub fn wire_type(self) -> u8 {
        match self {
            Value::Varint(_) => VARINT,
            Value::Fixed64(_) => FIXED64,
            Value::Bytes(_) => BYTES,
            Value::Fixed32(_) => FIXED32,
        }
    }

    /// The number, if the value is one: a varint or a fixed value.
    pub fn int(self) -> Option<u64> {
        match self {
            Value::Varint(number) | Value::Fixed64(number) => Some(number),
            Value::Fixed32(number) => Some(u64::from(number)),
            Value::Bytes(_) => None,
        }
    }

    /// The bytes, if the value is a length-delimited one.
    pub fn bytes(self) -> Option<&'a [u8]> {
        match self {
            Value::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }
}

/// One field of a message: its number and its value. The value says which
/// wire type the field has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field<'a> {
    /// The field number, from 1 to [`MAX_FIELD`].
    pub number: u32,
    /// What the field holds.
    pub value: Value<'a>,
}

impl Field<'_> {
    /// The wire type of the field: 0, 1, 2 or 5.
    pub fn wire_type(self) -> u8 {
        self.value.wire_type()
    }
}

/// A decoded message: for each field number, every value that the message
/// has for it, in the order they were written. Going through the map gives
/// the field numbers from the smallest up.
pub type Message<'a> = BTreeMap<u32, Vec<Value<'a>>>;

/// Reads one varint that starts at `bytes[start]`. Gives the number and the
/// index of the byte after it.
///
/// A varint is at most ten bytes long. One that is longer, or that the end of
/// the bytes cuts off, is refused. It may use more bytes than its number
/// needs. Ten bytes can carry 70 bits; the bits above the 64th are dropped.
pub fn read_varint(bytes: &[u8], start: usize) -> Result<(u64, usize), Malformed> {
    let (number, next) = read_wide(bytes, start)?;
    Ok((low_64(number), next))
}

/// Reads one varint and keeps every bit of it: up to 70 bits from ten bytes.
/// A key or a length with a bit above the 64th must be refused, so the
/// reader has to see those bits.
fn read_wide(bytes: &[u8], start: usize) -> Result<(u128, usize), Malformed> {
    let mut number = 0_u128;
    let mut shift = 0_u32;
    let mut index = start;
    loop {
        let Some(&byte) = bytes.get(index) else {
            return Err(Malformed::VarintCutOff);
        };
        index += 1;
        number |= u128::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Ok((number, index));
        }
        shift += 7;
        if shift > 63 {
            return Err(Malformed::VarintTooLong);
        }
    }
}

/// The low 64 bits of a number.
fn low_64(number: u128) -> u64 {
    (number & u128::from(u64::MAX)) as u64
}

/// Every field of a message, in the order they were written.
///
/// The bytes must be fields from the first byte to the last. Refused are: a
/// field number of 0 or above [`MAX_FIELD`], the wire types 3, 4, 6 and 7, a
/// value or a length that the end of the bytes cuts off, and a varint longer
/// than ten bytes. No bytes at all are a message with no fields.
///
/// A varint value keeps its low 64 bits, as [`read_varint`] says. A key or a
/// length is taken whole: with a bit above the 64th the field number is too
/// large, or the length runs past the end.
pub fn fields(bytes: &[u8]) -> Result<Vec<Field<'_>>, Malformed> {
    let mut out = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (field, after) = first_field(rest)?;
        out.push(field);
        rest = after;
    }
    Ok(out)
}

/// The field at the start of `bytes`, and the bytes after it.
fn first_field(bytes: &[u8]) -> Result<(Field<'_>, &[u8]), Malformed> {
    let (key, key_length) = read_wide(bytes, 0)?;
    let number = match u32::try_from(key >> 3) {
        Ok(number) if (1..=MAX_FIELD).contains(&number) => number,
        _ => return Err(Malformed::FieldNumber),
    };
    let after_key = bytes.get(key_length..).unwrap_or_default();
    let (value, value_length) = match (key & 7) as u8 {
        VARINT => {
            let (number, length) = read_wide(after_key, 0)?;
            (Value::Varint(low_64(number)), length)
        }
        BYTES => {
            let (length, length_length) = read_wide(after_key, 0)?;
            let after_length = after_key.get(length_length..).unwrap_or_default();
            // A length that does not fit in a `usize` is past the end of
            // any bytes there can be.
            let body = usize::try_from(length)
                .ok()
                .and_then(|length| after_length.get(..length))
                .ok_or(Malformed::LengthPastEnd)?;
            (Value::Bytes(body), length_length + body.len())
        }
        FIXED32 => {
            let raw = after_key
                .first_chunk::<4>()
                .ok_or(Malformed::Fixed32CutOff)?;
            (Value::Fixed32(u32::from_le_bytes(*raw)), raw.len())
        }
        FIXED64 => {
            let raw = after_key
                .first_chunk::<8>()
                .ok_or(Malformed::Fixed64CutOff)?;
            (Value::Fixed64(u64::from_le_bytes(*raw)), raw.len())
        }
        _ => return Err(Malformed::WireType),
    };
    let rest = after_key.get(value_length..).unwrap_or_default();
    Ok((Field { number, value }, rest))
}

/// Says of many stretches of the same bytes whether each is a message.
///
/// The stretches can overlap, and all of them can be long. Bytes can be made
/// so that every place starts such a stretch, and to go through each one
/// field by field would then take seconds. So only the first fields are read
/// like that: as many as there are bytes. If that is not enough, it is noted
/// for every place, once, where a field that starts there ends. From then on
/// an answer takes a few steps, however many fields the stretch has.
pub(crate) struct Stretches<'a> {
    bytes: &'a [u8],
    /// How many fields may still be read one by one.
    left: usize,
    steps: Option<Steps>,
}

impl<'a> Stretches<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Stretches<'a> {
        Stretches {
            bytes,
            left: bytes.len(),
            steps: None,
        }
    }

    /// How many fields the bytes from `start` up to `end` have as a message.
    /// `None` when [`fields`] refuses them, and when they are not all there.
    pub(crate) fn count(&mut self, start: usize, end: usize) -> Option<usize> {
        let mut rest = self.bytes.get(start..end)?;
        if self.steps.is_none() {
            let mut count = 0;
            while self.left > 0 {
                if rest.is_empty() {
                    return Some(count);
                }
                self.left -= 1;
                (_, rest) = first_field(rest).ok()?;
                count += 1;
            }
        }
        let bytes = self.bytes;
        self.steps
            .get_or_insert_with(|| Steps::new(bytes))
            .count(start, end)
    }
}

/// For every place in some bytes: where a field that starts there ends.
///
/// Where a field ends does not depend on where the message ends. So a stretch
/// is a message when the steps from field to field come to exactly its end.
struct Steps {
    places: Vec<Step>,
}

/// One place. The place after the last byte is one too, and behind it lies
/// one more, "nowhere": there a step leads from where no field starts.
#[derive(Clone, Copy, Default)]
struct Step {
    /// The place after the field that starts here.
    next: usize,
    /// A place farther on, on the same way. These are laid so that a few of
    /// them lead to any place of the way.
    far: usize,
    /// How many steps it is to nowhere.
    depth: usize,
}

impl Steps {
    fn new(bytes: &[u8]) -> Steps {
        let nowhere = bytes.len() + 1;
        let end = Step {
            next: nowhere,
            far: nowhere,
            depth: 0,
        };
        let mut steps = Steps {
            places: vec![end; nowhere + 1],
        };
        for place in (0..nowhere).rev() {
            let field = bytes.get(place..).filter(|rest| !rest.is_empty());
            let after = field.and_then(|rest| first_field(rest).ok());
            let next = after.map_or(nowhere, |(_, rest)| bytes.len() - rest.len());
            let one = steps.at(next);
            let two = steps.at(one.far);
            let three = steps.at(two.far);
            // Two far steps of the same length become one of twice the length.
            let same = one.depth - two.depth == two.depth - three.depth;
            if let Some(slot) = steps.places.get_mut(place) {
                *slot = Step {
                    next,
                    far: if same { two.far } else { next },
                    depth: one.depth + 1,
                };
            }
        }
        steps
    }

    fn at(&self, place: usize) -> Step {
        self.places.get(place).copied().unwrap_or_default()
    }

    fn count(&self, start: usize, end: usize) -> Option<usize> {
        let mut place = start;
        while place < end {
            let step = self.at(place);
            place = if step.far <= end { step.far } else { step.next };
        }
        (place == end).then(|| self.at(start).depth - self.at(end).depth)
    }
}

/// A message as a map from field number to the values of that field, each
/// list in the order the values were written. Refuses what [`fields`]
/// refuses.
pub fn decode(bytes: &[u8]) -> Result<Message<'_>, Malformed> {
    let mut message = Message::new();
    for field in fields(bytes)? {
        message.entry(field.number).or_default().push(field.value);
    }
    Ok(message)
}

/// The same as [`decode`], with `None` for bytes that are refused.
pub fn try_decode(bytes: &[u8]) -> Option<Message<'_>> {
    decode(bytes).ok()
}

/// The value of a field that should be there once: the last one written, as
/// the protobuf rules say. `None` when the message has no such field, so the
/// caller chooses what a missing field reads as.
pub fn one<'a>(message: &Message<'a>, number: u32) -> Option<Value<'a>> {
    many(message, number).last().copied()
}

/// Every value of a field, in the order they were written. Empty when the
/// message has no such field.
pub fn many<'m, 'a>(message: &'m Message<'a>, number: u32) -> &'m [Value<'a>] {
    message.get(&number).map(Vec::as_slice).unwrap_or_default()
}

/// Reads an unsigned number as a signed one that is `bits` bits wide (two's
/// complement): a value of 2^(bits-1) or more stands for itself minus
/// 2^bits.
///
/// A negative number in a varint field is written as a 64-bit number, so
/// read it with `bits` of 64.
///
/// A width of 0, or one above 64, leaves the value as it is. A result too
/// large for an `i64` is given as `i64::MAX`. That only happens to a value
/// far outside the width.
pub fn sint(value: u64, bits: u32) -> i64 {
    // An i128 holds every step of this without overflow.
    let mut signed = i128::from(value);
    if (1..=64).contains(&bits) && signed >= 1_i128 << (bits - 1) {
        signed -= 1_i128 << bits;
    }
    i64::try_from(signed).unwrap_or(i64::MAX)
}

/// A length-delimited value as text. `""` when `value` is `None` or is not
/// bytes. See [`text_or`] for how the bytes are read.
pub fn text(value: Option<Value<'_>>) -> String {
    text_or(value, "")
}

/// A length-delimited value as text, or `default` when `value` is `None` or
/// is not bytes.
///
/// The text ends before the first zero byte, if there is one. What is left is
/// read as UTF-8. If it is not UTF-8 it is read as GBK, which some text of
/// the game client is written in. If it is not GBK either, each byte becomes
/// the character with that number (Latin-1). So bytes always give some text.
pub fn text_or(value: Option<Value<'_>>, default: &str) -> String {
    let Some(Value::Bytes(bytes)) = value else {
        return default.to_owned();
    };
    let raw = bytes.split(|&byte| byte == 0).next().unwrap_or_default();
    if let Ok(text) = std::str::from_utf8(raw) {
        return text.to_owned();
    }
    if let Some(text) = gbk::decode(raw) {
        return text;
    }
    raw.iter().map(|&byte| char::from(byte)).collect()
}

/// Whether bytes look like text and not like a nested message or a number:
/// there is at least one byte, and each is a printable ASCII character (32
/// to 126), a tab, a line feed, a carriage return, or 0x80 or above.
pub fn looks_like_text(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && bytes
            .iter()
            .all(|&byte| matches!(byte, b'\t' | b'\n' | b'\r' | 32..=126 | 0x80..))
}

/// A number as a varint: one to ten bytes, never more than the number needs.
/// A negative number goes in as its 64-bit form (`as u64`) and takes ten
/// bytes.
pub fn enc_varint(value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    push_varint(&mut out, value);
    out
}

fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    while value > 0x7F {
        out.push((value & 0x7F) as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn push_field(out: &mut Vec<u8>, number: u32, value: Value<'_>) {
    push_varint(out, (u64::from(number) << 3) | u64::from(value.wire_type()));
    match value {
        Value::Varint(number) => push_varint(out, number),
        Value::Fixed64(number) => out.extend_from_slice(&number.to_le_bytes()),
        Value::Bytes(bytes) => {
            push_varint(out, bytes.len() as u64);
            out.extend_from_slice(bytes);
        }
        Value::Fixed32(number) => out.extend_from_slice(&number.to_le_bytes()),
    }
}

/// One field: its key, then its value in the wire type that the kind of
/// value has. For text, give its bytes. For a nested message, give the bytes
/// that [`encode`] made of it.
///
/// The writer does not check the field number. The reader refuses 0 and
/// numbers above [`MAX_FIELD`].
pub fn enc_field(number: u32, value: Value<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    push_field(&mut out, number, value);
    out
}

/// One fixed 32-bit field. The same as [`enc_field`] with a
/// [`Value::Fixed32`].
pub fn enc_fixed32(number: u32, value: u32) -> Vec<u8> {
    enc_field(number, Value::Fixed32(value))
}

/// A message from its fields, written in the order given. A number may come
/// more than once. With field numbers that the reader accepts, [`decode`]
/// gives the same values back.
pub fn encode(fields: &[(u32, Value<'_>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for &(number, value) in fields {
        push_field(&mut out, number, value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The largest 64-bit number as a varint.
    const LARGEST: [u8; 10] = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01];

    /// A second varint writer, made another way, so that the reader is not
    /// only checked against the writer it ships with: seven bits to a byte,
    /// the lowest seven first, and the top bit set on every byte but the
    /// last.
    fn leb(value: u64) -> Vec<u8> {
        let bits = 64 - value.leading_zeros();
        let groups = bits.div_ceil(7).max(1);
        (0..groups)
            .map(|group| {
                let seven = ((value >> (7 * group)) & 0x7F) as u8;
                if group + 1 < groups {
                    seven | 0x80
                } else {
                    seven
                }
            })
            .collect()
    }

    /// The key that starts a field: its number and its wire type.
    fn key(number: u64, wire_type: u8) -> Vec<u8> {
        leb((number << 3) | u64::from(wire_type))
    }

    fn join(parts: &[&[u8]]) -> Vec<u8> {
        parts.concat()
    }

    fn field(number: u32, value: Value<'_>) -> Field<'_> {
        Field { number, value }
    }

    fn bytes(value: &[u8]) -> Option<Value<'_>> {
        Some(Value::Bytes(value))
    }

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

        fn byte(&mut self) -> u8 {
            (self.roll() >> 24) as u8
        }

        fn bytes(&mut self, length: usize) -> Vec<u8> {
            (0..length).map(|_| self.byte()).collect()
        }

        /// A number that is often near an edge of the varint format.
        fn number(&mut self) -> u64 {
            match self.below(8) {
                0 => 0,
                1 => 1,
                2 => 127,
                3 => 128,
                4 => self.roll() >> 32,
                5 => u64::MAX,
                6 => 1 << self.below(64),
                _ => self.roll(),
            }
        }
    }

    /// A value that owns its bytes, for building test messages.
    enum Owned {
        Varint(u64),
        Fixed64(u64),
        Fixed32(u32),
        Bytes(Vec<u8>),
    }

    impl Owned {
        fn value(&self) -> Value<'_> {
            match self {
                Owned::Varint(number) => Value::Varint(*number),
                Owned::Fixed64(number) => Value::Fixed64(*number),
                Owned::Fixed32(number) => Value::Fixed32(*number),
                Owned::Bytes(bytes) => Value::Bytes(bytes),
            }
        }
    }

    fn borrowed(message: &[(u32, Owned)]) -> Vec<(u32, Value<'_>)> {
        message
            .iter()
            .map(|(number, value)| (*number, value.value()))
            .collect()
    }

    /// A message of one to eight fields. Up to `depth` levels of it are
    /// nested messages.
    fn message(dice: &mut Dice, depth: u32) -> Vec<(u32, Owned)> {
        let count = 1 + dice.below(8);
        (0..count)
            .map(|_| {
                let number = match dice.below(10) {
                    0 => MAX_FIELD,
                    1 => 1 + u32::try_from(dice.below(4095)).expect("a small number"),
                    _ => 1 + u32::try_from(dice.below(40)).expect("a small number"),
                };
                let value = match dice.below(12) {
                    0..=4 => Owned::Varint(dice.number()),
                    5 => Owned::Fixed32((dice.roll() >> 32) as u32),
                    6 => Owned::Fixed64(dice.roll()),
                    7 | 8 => {
                        let length = dice.below(40);
                        Owned::Bytes(dice.bytes(length))
                    }
                    9 => Owned::Bytes(b"Charlie has 3 new messages.".to_vec()),
                    _ if depth > 0 => {
                        let inner = message(dice, depth - 1);
                        Owned::Bytes(encode(&borrowed(&inner)))
                    }
                    _ => Owned::Bytes(Vec::new()),
                };
                (number, value)
            })
            .collect()
    }

    // ---- Varints ----

    #[test]
    fn varint_of_one_byte_and_of_several() {
        assert_eq!(read_varint(&[0x00], 0), Ok((0, 1)));
        assert_eq!(read_varint(&[0x7F], 0), Ok((127, 1)));
        assert_eq!(read_varint(&[0x80, 0x01], 0), Ok((128, 2)));
        assert_eq!(read_varint(&[0x96, 0x01], 0), Ok((150, 2)));
        assert_eq!(read_varint(&[0xE8, 0x07], 0), Ok((1000, 2)));
    }

    #[test]
    fn varint_says_where_it_ended() {
        // One byte to skip, then 1000, then 42.
        let bytes = [0xFF, 0xE8, 0x07, 0x2A];
        assert_eq!(read_varint(&bytes, 1), Ok((1000, 3)));
        assert_eq!(read_varint(&bytes, 3), Ok((42, 4)));
    }

    #[test]
    fn varint_holds_all_64_bits() {
        assert_eq!(read_varint(&LARGEST, 0), Ok((u64::MAX, 10)));
        let numbers = [
            0,
            1,
            127,
            128,
            16_383,
            16_384,
            1 << 31,
            u64::from(u32::MAX),
            1 << 32,
            3_000_000_000,
            1 << 45,
            1 << 63,
            u64::MAX,
        ];
        for number in numbers {
            let bytes = leb(number);
            assert_eq!(
                read_varint(&bytes, 0),
                Ok((number, bytes.len())),
                "{number}"
            );
        }
    }

    #[test]
    fn varint_may_use_more_bytes_than_it_needs() {
        assert_eq!(read_varint(&[0x80, 0x00], 0), Ok((0, 2)));
        assert_eq!(read_varint(&[0x96, 0x81, 0x80, 0x00], 0), Ok((150, 4)));
        let ten = [0x85, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00];
        assert_eq!(read_varint(&ten, 0), Ok((5, 10)));
    }

    #[test]
    fn varint_cut_off_by_the_end_is_refused() {
        let cut_off: [&[u8]; 4] = [&[], &[0x80], &[0xFF, 0xFF], &[0x80; 9]];
        for bytes in cut_off {
            assert_eq!(
                read_varint(bytes, 0),
                Err(Malformed::VarintCutOff),
                "{bytes:?}"
            );
        }
        // A start at the end or after it leaves nothing to read.
        assert_eq!(read_varint(&[0x05], 1), Err(Malformed::VarintCutOff));
        assert_eq!(read_varint(&[0x05], 2), Err(Malformed::VarintCutOff));
        assert_eq!(
            read_varint(&[0x05], usize::MAX),
            Err(Malformed::VarintCutOff)
        );
    }

    #[test]
    fn varint_longer_than_ten_bytes_is_refused() {
        let mut eleven = vec![0xFF; 10];
        eleven.push(0x01);
        assert_eq!(read_varint(&eleven, 0), Err(Malformed::VarintTooLong));
        // Ten bytes that all say "more follows" are too long, even when
        // nothing follows.
        assert_eq!(read_varint(&[0x80; 10], 0), Err(Malformed::VarintTooLong));
        // The same inside a message: field 1, then such a value.
        let message = join(&[&key(1, VARINT), &[0xFF; 10]]);
        assert_eq!(fields(&message), Err(Malformed::VarintTooLong));
    }

    #[test]
    fn varint_bits_above_the_64th_are_dropped() {
        // The tenth byte carries seven bits, and only the lowest fits.
        let all_ones = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F];
        assert_eq!(read_varint(&all_ones, 0), Ok((u64::MAX, 10)));
        let high_only = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x7E];
        assert_eq!(read_varint(&high_only, 0), Ok((0, 10)));
        let both = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x03];
        assert_eq!(read_varint(&both, 0), Ok((1 << 63, 10)));
    }

    #[test]
    fn writer_agrees_with_the_second_writer() {
        for number in [0, 1, 127, 128, 150, 1000, 1 << 32, 1 << 45, u64::MAX] {
            assert_eq!(enc_varint(number), leb(number), "{number}");
        }
        assert_eq!(enc_varint(0), [0x00]);
        assert_eq!(enc_varint(127), [0x7F]);
        assert_eq!(enc_varint(128), [0x80, 0x01]);
        assert_eq!(enc_varint(1000), [0xE8, 0x07]);
        assert_eq!(enc_varint(1 << 32), [0x80, 0x80, 0x80, 0x80, 0x10]);
    }

    #[test]
    fn negative_number_takes_ten_bytes() {
        // -1 as a 64-bit number is all ones.
        assert_eq!(enc_varint(-1_i64 as u64), LARGEST);
        assert_eq!(enc_varint(u64::MAX).len(), 10);
        assert_eq!(enc_varint(1 << 63).len(), 10);
        assert_eq!(enc_varint((1 << 63) - 1).len(), 9);
    }

    #[test]
    fn every_number_writer_writes_is_read_back() {
        let mut dice = Dice(71);
        for _ in 0..5_000 {
            let number = dice.number();
            let bytes = enc_varint(number);
            assert!((1..=10).contains(&bytes.len()));
            assert_eq!(
                read_varint(&bytes, 0),
                Ok((number, bytes.len())),
                "{number}"
            );
        }
    }

    // ---- Reading fields ----

    #[test]
    fn fields_come_in_order_they_were_written() {
        let message = join(&[
            &key(1, VARINT),
            &leb(150),
            &key(2, BYTES),
            &leb(5),
            b"Alpha",
            &key(3, FIXED32),
            &0x1122_3344_u32.to_le_bytes(),
            &key(4, FIXED64),
            &0x0102_0304_0506_0708_u64.to_le_bytes(),
            &key(1, VARINT),
            &leb(7),
        ]);
        let read = fields(&message).expect("a good message");
        assert_eq!(
            read,
            [
                field(1, Value::Varint(150)),
                field(2, Value::Bytes(b"Alpha")),
                field(3, Value::Fixed32(0x1122_3344)),
                field(4, Value::Fixed64(0x0102_0304_0506_0708)),
                field(1, Value::Varint(7)),
            ]
        );
        let wire_types: Vec<u8> = read.iter().map(|one_field| one_field.wire_type()).collect();
        assert_eq!(wire_types, [VARINT, BYTES, FIXED32, FIXED64, VARINT]);
        assert_eq!((VARINT, FIXED64, BYTES, FIXED32), (0, 1, 2, 5));
    }

    #[test]
    fn fixed_values_have_the_low_byte_first() {
        let message = [
            0x0D, 0x01, 0x00, 0x00, 0x00, 0x11, 0x02, 0, 0, 0, 0, 0, 0, 0x80,
        ];
        assert_eq!(
            fields(&message),
            Ok(vec![
                field(1, Value::Fixed32(1)),
                field(2, Value::Fixed64((1 << 63) + 2)),
            ])
        );
    }

    #[test]
    fn bytes_values_are_borrowed_from_input() {
        let message = join(&[&key(2, BYTES), &leb(5), b"Bravo", &key(3, BYTES), &leb(0)]);
        let read = fields(&message).expect("a good message");
        assert_eq!(
            read,
            [
                field(2, Value::Bytes(b"Bravo")),
                field(3, Value::Bytes(b""))
            ]
        );
        let input = message.as_ptr_range();
        for one_field in read {
            let part = one_field.value.bytes().expect("a bytes value");
            let part = part.as_ptr_range();
            assert!(input.start <= part.start && part.end <= input.end);
        }
    }

    #[test]
    fn no_bytes_are_a_message_with_no_fields() {
        assert_eq!(fields(&[]), Ok(Vec::new()));
        assert_eq!(decode(&[]), Ok(Message::new()));
        assert_eq!(try_decode(&[]), Some(Message::new()));
    }

    #[test]
    fn decode_keeps_values_in_order() {
        let message = join(&[
            &key(7, VARINT),
            &leb(1),
            &key(7, VARINT),
            &leb(2),
            &key(3, VARINT),
            &leb(9),
            &key(7, VARINT),
            &leb(3),
        ]);
        let decoded = decode(&message).expect("a good message");
        let numbers: Vec<u32> = decoded.keys().copied().collect();
        assert_eq!(numbers, [3, 7]);
        assert_eq!(decoded[&3], [Value::Varint(9)]);
        assert_eq!(
            decoded[&7],
            [Value::Varint(1), Value::Varint(2), Value::Varint(3)]
        );
        assert_eq!(try_decode(&message), Some(decoded));
    }

    #[test]
    fn one_last_value_and_many_all_of_them() {
        let message = join(&[
            &key(7, VARINT),
            &leb(1),
            &key(7, VARINT),
            &leb(2),
            &key(3, VARINT),
            &leb(9),
            &key(7, VARINT),
            &leb(3),
        ]);
        let decoded = decode(&message).expect("a good message");
        assert_eq!(
            many(&decoded, 7),
            [Value::Varint(1), Value::Varint(2), Value::Varint(3)]
        );
        assert!(many(&decoded, 8).is_empty());
        assert_eq!(one(&decoded, 7), Some(Value::Varint(3)));
        assert_eq!(one(&decoded, 3), Some(Value::Varint(9)));
        assert_eq!(one(&decoded, 8), None);
        // A field that is not there reads as whatever the caller chooses.
        assert_eq!(one(&decoded, 8).and_then(Value::int).unwrap_or(0), 0);
        assert_eq!(one(&decoded, 3).and_then(Value::int).unwrap_or(0), 9);
        // A number with no values behaves like one that is not there.
        let mut emptied = decoded.clone();
        emptied.insert(7, Vec::new());
        assert_eq!(one(&emptied, 7), None);
        assert!(many(&emptied, 7).is_empty());
    }

    #[test]
    fn values_say_what_they_are() {
        assert_eq!(Value::Varint(9).int(), Some(9));
        assert_eq!(Value::Fixed32(9).int(), Some(9));
        assert_eq!(Value::Fixed64(u64::MAX).int(), Some(u64::MAX));
        assert_eq!(Value::Bytes(b"9").int(), None);
        assert_eq!(Value::Bytes(b"Alpha").bytes(), Some(&b"Alpha"[..]));
        assert_eq!(Value::Varint(9).bytes(), None);
        assert_eq!(Value::Fixed32(9).bytes(), None);
        assert_eq!(Value::Fixed64(9).bytes(), None);
        assert_eq!(Value::Varint(0).wire_type(), 0);
        assert_eq!(Value::Fixed64(0).wire_type(), 1);
        assert_eq!(Value::Bytes(b"").wire_type(), 2);
        assert_eq!(Value::Fixed32(0).wire_type(), 5);
    }

    #[test]
    fn every_kind_of_bad_message_is_refused() {
        let above = u64::from(MAX_FIELD) + 1;
        let cases: Vec<(&str, Vec<u8>, Malformed)> = vec![
            ("field number 0", vec![0x00, 0x01], Malformed::FieldNumber),
            (
                "field number above the limit",
                join(&[&key(above, VARINT), &[0x01]]),
                Malformed::FieldNumber,
            ),
            (
                "a very large field number",
                join(&[&key(1 << 40, VARINT), &[0x01]]),
                Malformed::FieldNumber,
            ),
            ("wire type 3", key(1, 3), Malformed::WireType),
            ("wire type 4", key(1, 4), Malformed::WireType),
            (
                "wire type 6",
                join(&[&key(1, 6), &[0x00]]),
                Malformed::WireType,
            ),
            (
                "wire type 7",
                join(&[&key(1, 7), &[0x00]]),
                Malformed::WireType,
            ),
            ("key cut off", vec![0x88], Malformed::VarintCutOff),
            (
                "key longer than ten bytes",
                vec![0x88; 11],
                Malformed::VarintTooLong,
            ),
            (
                "no value after the key",
                key(1, VARINT),
                Malformed::VarintCutOff,
            ),
            (
                "value cut off",
                join(&[&key(1, VARINT), &[0x80, 0x80]]),
                Malformed::VarintCutOff,
            ),
            (
                "value longer than ten bytes",
                join(&[&key(1, VARINT), &[0x80; 10], &[0x01]]),
                Malformed::VarintTooLong,
            ),
            (
                "no length after the key",
                key(1, BYTES),
                Malformed::VarintCutOff,
            ),
            (
                "length cut off",
                join(&[&key(1, BYTES), &[0x80]]),
                Malformed::VarintCutOff,
            ),
            (
                "length longer than ten bytes",
                join(&[&key(1, BYTES), &[0x80; 10], &[0x01]]),
                Malformed::VarintTooLong,
            ),
            (
                "length past the end",
                join(&[&key(1, BYTES), &leb(5), b"abc"]),
                Malformed::LengthPastEnd,
            ),
            (
                "length past the end by one byte",
                join(&[&key(1, BYTES), &leb(4), b"abc"]),
                Malformed::LengthPastEnd,
            ),
            (
                "length with no bytes after it",
                join(&[&key(1, BYTES), &leb(1)]),
                Malformed::LengthPastEnd,
            ),
            (
                "the largest length",
                join(&[&key(1, BYTES), &LARGEST, b"abc"]),
                Malformed::LengthPastEnd,
            ),
            (
                "fixed 32-bit value cut short",
                join(&[&key(1, FIXED32), &[1, 2, 3]]),
                Malformed::Fixed32CutOff,
            ),
            (
                "fixed 32-bit value with no bytes",
                key(1, FIXED32),
                Malformed::Fixed32CutOff,
            ),
            (
                "fixed 64-bit value cut short",
                join(&[&key(1, FIXED64), &[1, 2, 3, 4, 5, 6, 7]]),
                Malformed::Fixed64CutOff,
            ),
            (
                "fixed 64-bit value with no bytes",
                key(1, FIXED64),
                Malformed::Fixed64CutOff,
            ),
            (
                "half a key after a good field",
                join(&[&key(1, VARINT), &[0x05], &[0x80]]),
                Malformed::VarintCutOff,
            ),
            (
                "a bad field after a good one",
                join(&[&key(1, VARINT), &[0x05], &key(2, FIXED32), &[1, 2]]),
                Malformed::Fixed32CutOff,
            ),
        ];
        for (what, message, reason) in cases {
            assert_eq!(fields(&message), Err(reason), "{what}");
            assert_eq!(decode(&message), Err(reason), "{what}");
            assert_eq!(try_decode(&message), None, "{what}");
        }
    }

    #[test]
    fn field_number_looked_at_before_wire_type() {
        // Number 0 with wire type 3, and a number above the limit with wire
        // type 7: both are refused for the number.
        assert_eq!(fields(&key(0, 3)), Err(Malformed::FieldNumber));
        let above = u64::from(MAX_FIELD) + 1;
        assert_eq!(fields(&key(above, 7)), Err(Malformed::FieldNumber));
    }

    #[test]
    fn other_wire_types_are_refused() {
        // Each tail would be a good value if the wire type were read as one
        // of the four: a varint, a length with its bytes, four bytes, eight
        // bytes.
        let tails: [&[u8]; 6] = [&[], &[0x01], &[0x00], &[0x02, b'h', b'i'], &[0; 4], &[0; 8]];
        for wire_type in [3, 4, 6, 7] {
            for tail in tails {
                let message = join(&[&key(1, wire_type), tail]);
                assert_eq!(
                    fields(&message),
                    Err(Malformed::WireType),
                    "wire type {wire_type}, then {tail:?}"
                );
            }
        }
    }

    #[test]
    fn the_largest_field_number_is_accepted() {
        let message = join(&[&key(u64::from(MAX_FIELD), VARINT), &[0x01]]);
        assert_eq!(
            fields(&message),
            Ok(vec![field(MAX_FIELD, Value::Varint(1))])
        );
        assert_eq!(MAX_FIELD, 4095);
    }

    #[test]
    fn length_ends_exactly_at_end_accepted() {
        let message = join(&[&key(1, BYTES), &leb(3), b"abc"]);
        assert_eq!(fields(&message), Ok(vec![field(1, Value::Bytes(b"abc"))]));
        let empty = join(&[&key(1, BYTES), &leb(0)]);
        assert_eq!(fields(&empty), Ok(vec![field(1, Value::Bytes(b""))]));
    }

    #[test]
    fn keys_and_lengths_may_be_overlong() {
        // Field 1 as a varint, the key written in two bytes and in ten.
        assert_eq!(
            fields(&[0x88, 0x00, 0x05]),
            Ok(vec![field(1, Value::Varint(5))])
        );
        let ten = [
            0x88, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00, 0x05,
        ];
        assert_eq!(fields(&ten), Ok(vec![field(1, Value::Varint(5))]));
        // A length of 3 written in two bytes.
        let message = join(&[&key(1, BYTES), &[0x83, 0x00], b"abc"]);
        assert_eq!(fields(&message), Ok(vec![field(1, Value::Bytes(b"abc"))]));
    }

    #[test]
    fn bits_above_the_64th_count() {
        // The low 64 bits of this key say "field 1, varint", but it has one
        // more bit above them. The number is too large.
        let key_with_more = [
            0x88, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02, 0x05,
        ];
        assert_eq!(fields(&key_with_more), Err(Malformed::FieldNumber));
        // The low 64 bits of this length say 3, with one more bit above.
        let length_with_more = join(&[
            &key(1, BYTES),
            &[0x83, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02],
            b"abc",
        ]);
        assert_eq!(fields(&length_with_more), Err(Malformed::LengthPastEnd));
        // In a value such bits are dropped, as `read_varint` drops them.
        let value_with_more = join(&[
            &key(1, VARINT),
            &[0x83, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02],
        ]);
        assert_eq!(
            fields(&value_with_more),
            Ok(vec![field(1, Value::Varint(3))])
        );
    }

    #[test]
    fn one_bad_byte_refuses_the_whole_message() {
        let good = join(&[&key(1, VARINT), &leb(5)]);
        let mut expected = Message::new();
        expected.insert(1, vec![Value::Varint(5)]);
        assert_eq!(try_decode(&good), Some(expected));
        let bad = join(&[&good, &[0x80]]);
        assert_eq!(try_decode(&bad), None);
        assert_eq!(fields(&bad), Err(Malformed::VarintCutOff));
    }

    #[test]
    fn reasons_read_as_sentences() {
        let reasons = [
            Malformed::VarintCutOff,
            Malformed::VarintTooLong,
            Malformed::FieldNumber,
            Malformed::WireType,
            Malformed::LengthPastEnd,
            Malformed::Fixed32CutOff,
            Malformed::Fixed64CutOff,
        ];
        let mut seen = Vec::new();
        for reason in reasons {
            let sentence = reason.to_string();
            assert!(sentence.len() > 10, "{reason:?}");
            assert!(!seen.contains(&sentence), "{reason:?}");
            seen.push(sentence);
        }
        let boxed: Box<dyn std::error::Error> = Box::new(Malformed::WireType);
        assert_eq!(boxed.to_string(), "a wire type is not 0, 1, 2 or 5");
        assert!(Malformed::FieldNumber
            .to_string()
            .contains(&MAX_FIELD.to_string()));
    }

    // ---- Signed numbers ----

    #[test]
    fn sint_reads_a_number_as_signed() {
        assert_eq!(sint(5, 64), 5);
        assert_eq!(sint(u64::MAX, 64), -1);
        assert_eq!(sint(1 << 63, 64), i64::MIN);
        assert_eq!(sint((1 << 63) - 1, 64), i64::MAX);
        assert_eq!(sint(0xFFFF_FFFF, 32), -1);
        assert_eq!(sint(0x8000_0000, 32), -0x8000_0000);
        assert_eq!(sint(0x7FFF_FFFF, 32), 0x7FFF_FFFF);
        assert_eq!(sint(0xFF, 8), -1);
        assert_eq!(sint(0x80, 8), -128);
        assert_eq!(sint(0x7F, 8), 127);
        assert_eq!(sint(1, 1), -1);
        assert_eq!(sint(0, 1), 0);
    }

    #[test]
    fn sint_reads_back_a_negative_number() {
        // A negative number goes on the wire as a 64-bit number: ten bytes.
        let message = encode(&[(1, Value::Varint(-321_i64 as u64))]);
        assert_eq!(message.len(), 11);
        let decoded = decode(&message).expect("a good message");
        let number = one(&decoded, 1).and_then(Value::int);
        assert_eq!(number.map(|number| sint(number, 64)), Some(-321));
    }

    #[test]
    fn sint_takes_a_width_off_once() {
        assert_eq!(sint((1 << 33) + 5, 32), (1 << 32) + 5);
        assert_eq!(sint(0x1FF, 8), 0xFF);
        // The largest value loses 2^63 and is then exactly the largest i64.
        assert_eq!(sint(u64::MAX, 63), i64::MAX);
    }

    #[test]
    fn sint_with_an_odd_width_changes_nothing() {
        assert_eq!(sint(9, 0), 9);
        assert_eq!(sint(0x8000_0000, 65), 0x8000_0000);
        assert_eq!(sint(1 << 62, 200), 1 << 62);
        assert_eq!(sint(1 << 62, u32::MAX), 1 << 62);
    }

    #[test]
    fn sint_stops_at_the_largest_i64() {
        assert_eq!(sint(u64::MAX, 0), i64::MAX);
        assert_eq!(sint(u64::MAX, 100), i64::MAX);
        assert_eq!(sint(u64::MAX, 8), i64::MAX);
        assert_eq!(sint(1 << 63, 65), i64::MAX);
        assert_eq!(sint((1 << 63) + (1 << 32), 32), i64::MAX);
        // One less, and the result is exactly the largest i64. Two less, and
        // it is the number below that.
        assert_eq!(sint((1 << 63) + (1 << 32) - 1, 32), i64::MAX);
        assert_eq!(sint((1 << 63) + (1 << 32) - 2, 32), i64::MAX - 1);
    }

    // ---- Text ----

    #[test]
    fn text_reads_utf8() {
        assert_eq!(text(bytes(b"Alpha")), "Alpha");
        assert_eq!(text(bytes("caf\u{E9}".as_bytes())), "caf\u{E9}");
        assert_eq!(
            text(bytes("\u{4F60}\u{597D}".as_bytes())),
            "\u{4F60}\u{597D}"
        );
        assert_eq!(text(bytes(b"")), "");
        // Control characters are text too.
        assert_eq!(text(bytes(b"a\tb\r\n")), "a\tb\r\n");
    }

    #[test]
    fn text_ends_before_the_first_zero_byte() {
        assert_eq!(text(bytes(b"Bravo\0left over")), "Bravo");
        assert_eq!(text(bytes(b"Bravo\0more\0and more")), "Bravo");
        assert_eq!(text(bytes(b"\0Bravo")), "");
        // What comes after the zero byte is not looked at, so it cannot
        // change how the part before it is read.
        assert_eq!(text(bytes(&[b'A', 0x00, 0xFF, 0xFE])), "A");
    }

    #[test]
    fn text_that_is_not_utf8_is_read_as_gbk() {
        // "hello", two characters of two bytes each.
        assert_eq!(text(bytes(&[0xC4, 0xE3, 0xBA, 0xC3])), "\u{4F60}\u{597D}");
        assert_eq!(text(bytes(&[b'A', 0xD6, 0xD0, b'B'])), "A\u{4E2D}B");
        // "cafes" with an accented letter as the single byte 0xE9. That byte
        // and the "s" after it are a pair in GBK, so that is how it reads.
        assert_eq!(text(bytes(&[b'c', b'a', b'f', 0xE9, b's'])), "caf\u{959F}");
    }

    #[test]
    fn text_not_gbk_either_read_byte_by_byte() {
        assert_eq!(text(bytes(&[0xFF, 0xFE, 0x80])), "\u{FF}\u{FE}\u{80}");
        // "cafe" with the single byte 0xE9 at the end: a lead byte with
        // nothing after it is not GBK.
        assert_eq!(text(bytes(&[b'c', b'a', b'f', 0xE9])), "caf\u{E9}");
        // One pair without a character spoils the GBK reading of all of it.
        assert_eq!(
            text(bytes(&[0xC4, 0xE3, 0xD7, 0xFA])),
            "\u{C4}\u{E3}\u{D7}\u{FA}"
        );
    }

    #[test]
    fn text_of_something_not_bytes_default() {
        assert_eq!(text(None), "");
        assert_eq!(text(Some(Value::Varint(42))), "");
        assert_eq!(text(Some(Value::Fixed32(42))), "");
        assert_eq!(text(Some(Value::Fixed64(42))), "");
        assert_eq!(text_or(None, "?"), "?");
        assert_eq!(text_or(Some(Value::Varint(42)), "?"), "?");
        assert_eq!(text_or(Some(Value::Fixed32(42)), "nothing"), "nothing");
        assert_eq!(text_or(Some(Value::Fixed64(42)), "nothing"), "nothing");
        // Bytes never give the default, not even an empty value.
        assert_eq!(text_or(bytes(b""), "?"), "");
        assert_eq!(text_or(bytes(b"\0"), "?"), "");
        assert_eq!(text_or(bytes(b"Charlie"), "?"), "Charlie");
    }

    #[test]
    fn text_of_a_field_that_is_not_there() {
        let message = encode(&[(2, Value::Bytes(b"Alpha")), (3, Value::Varint(7))]);
        let decoded = decode(&message).expect("a good message");
        assert_eq!(text(one(&decoded, 2)), "Alpha");
        assert_eq!(text(one(&decoded, 3)), "");
        assert_eq!(text(one(&decoded, 4)), "");
        assert_eq!(text_or(one(&decoded, 4), "unknown"), "unknown");
    }

    #[test]
    fn looks_like_text_wants_printable_bytes() {
        assert!(looks_like_text(b"You have 3 new messages."));
        assert!(looks_like_text(b"line one\r\nline two\tend"));
        assert!(looks_like_text(&[0xC4, 0xE3, 0xBA, 0xC3]));
        assert!(!looks_like_text(b""));
        assert!(!looks_like_text(&[0x08, 0x01]));
        assert!(!looks_like_text(b"Alpha\0"));
        assert!(!looks_like_text(b"Alpha\x7F"));
        assert!(!looks_like_text(b"\x1BAlpha"));
        // Byte by byte: printable ASCII, tab, line feed, carriage return and
        // everything from 0x80 up.
        for byte in 0..=0xFF_u8 {
            let expected = matches!(byte, 9 | 10 | 13 | 32..=126 | 128..=255);
            assert_eq!(looks_like_text(&[byte]), expected, "{byte:#04X}");
            assert_eq!(
                looks_like_text(&[b'a', byte, b'z']),
                expected,
                "{byte:#04X}"
            );
        }
    }

    // ---- Writing ----

    #[test]
    fn enc_field_writes_each_kind_of_value() {
        assert_eq!(enc_field(1, Value::Varint(150)), [0x08, 0x96, 0x01]);
        assert_eq!(
            enc_field(2, Value::Bytes(b"abc")),
            [0x12, 0x03, b'a', b'b', b'c']
        );
        assert_eq!(enc_field(2, Value::Bytes(b"")), [0x12, 0x00]);
        assert_eq!(
            enc_field(3, Value::Fixed32(0x1122_3344)),
            [0x1D, 0x44, 0x33, 0x22, 0x11]
        );
        assert_eq!(
            enc_field(4, Value::Fixed64(0x0102_0304_0506_0708)),
            [0x21, 0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01]
        );
        // A number above 15 needs a key of two bytes.
        assert_eq!(enc_field(16, Value::Varint(1)), [0x80, 0x01, 0x01]);
        assert_eq!(
            enc_field(MAX_FIELD, Value::Varint(1)),
            join(&[&key(u64::from(MAX_FIELD), VARINT), &[0x01]])
        );
    }

    #[test]
    fn enc_fixed32_is_a_fixed_32_bit_field() {
        assert_eq!(
            enc_fixed32(1, 2_000_000_000),
            [0x0D, 0x00, 0x94, 0x35, 0x77]
        );
        assert_eq!(enc_fixed32(3, 7), enc_field(3, Value::Fixed32(7)));
        assert_eq!(
            fields(&enc_fixed32(1, u32::MAX)),
            Ok(vec![field(1, Value::Fixed32(u32::MAX))])
        );
    }

    #[test]
    fn writer_does_not_check_the_field_number() {
        // The reader refuses both of these.
        assert_eq!(enc_field(0, Value::Varint(1)), [0x00, 0x01]);
        assert_eq!(
            fields(&enc_field(0, Value::Varint(1))),
            Err(Malformed::FieldNumber)
        );
        let large = enc_field(u32::MAX, Value::Varint(1));
        assert_eq!(large, join(&[&key(u64::from(u32::MAX), VARINT), &[0x01]]));
        assert_eq!(fields(&large), Err(Malformed::FieldNumber));
    }

    #[test]
    fn encode_is_fields_one_after_other() {
        assert!(encode(&[]).is_empty());
        let pairs = [
            (3, Value::Varint(1)),
            (1, Value::Bytes(b"Alpha")),
            (2, Value::Fixed32(3)),
        ];
        let expected = join(&[
            &enc_field(3, Value::Varint(1)),
            &enc_field(1, Value::Bytes(b"Alpha")),
            &enc_fixed32(2, 3),
        ]);
        assert_eq!(encode(&pairs), expected);
        // The order given is the order on the wire.
        let numbers: Vec<u32> = fields(&expected)
            .expect("a good message")
            .iter()
            .map(|one_field| one_field.number)
            .collect();
        assert_eq!(numbers, [3, 1, 2]);
    }

    #[test]
    fn encode_then_decode_gives_values_back() {
        let inner = encode(&[(1, Value::Varint(5)), (2, Value::Bytes(b"x"))]);
        let first = encode(&[(1, Value::Varint(7))]);
        let second = encode(&[(1, Value::Varint(8))]);
        let message = encode(&[
            (1, Value::Varint(1_234_567)),
            (2, Value::Bytes(b"Alpha")),
            (3, Value::Bytes(&[0x00, 0x01])),
            (4, Value::Bytes(&inner)),
            (5, Value::Varint(1)),
            (5, Value::Varint(2)),
            (5, Value::Varint(3)),
            (6, Value::Bytes(&first)),
            (6, Value::Bytes(&second)),
            (7, Value::Fixed32(0xFFFF_FFFF)),
            (8, Value::Fixed64(u64::MAX)),
        ]);
        let decoded = decode(&message).expect("a good message");
        assert_eq!(decoded.len(), 8);
        assert_eq!(many(&decoded, 1), [Value::Varint(1_234_567)]);
        assert_eq!(many(&decoded, 2), [Value::Bytes(b"Alpha")]);
        assert_eq!(many(&decoded, 3), [Value::Bytes(&[0x00, 0x01])]);
        assert_eq!(
            many(&decoded, 5),
            [Value::Varint(1), Value::Varint(2), Value::Varint(3)]
        );
        assert_eq!(many(&decoded, 7), [Value::Fixed32(0xFFFF_FFFF)]);
        assert_eq!(many(&decoded, 8), [Value::Fixed64(u64::MAX)]);

        // A nested message is bytes until it is decoded in its turn.
        let nested = one(&decoded, 4).and_then(Value::bytes);
        let nested = decode(nested.expect("a bytes value")).expect("a good message");
        assert_eq!(one(&nested, 1), Some(Value::Varint(5)));
        assert_eq!(text(one(&nested, 2)), "x");
        let repeated: Vec<Option<Value<'_>>> = many(&decoded, 6)
            .iter()
            .map(|value| {
                let inner = decode(value.bytes().expect("a bytes value"));
                one(&inner.expect("a good message"), 1)
            })
            .collect();
        assert_eq!(repeated, [Some(Value::Varint(7)), Some(Value::Varint(8))]);
    }

    #[test]
    fn large_numbers_survive_the_round_trip() {
        let numbers = [
            1 << 31,
            1 << 32,
            3_000_000_000,
            5_000_000_000,
            1 << 45,
            2_000_000_000_000,
            1 << 63,
            u64::MAX,
        ];
        for number in numbers {
            let message = encode(&[(3, Value::Varint(number))]);
            let decoded = decode(&message).expect("a good message");
            assert_eq!(one(&decoded, 3), Some(Value::Varint(number)), "{number}");
        }
    }

    #[test]
    fn generated_messages_round_trip() {
        let mut dice = Dice(2_027);
        let mut nested = 0_u32;
        for _ in 0..2_000 {
            let owned = message(&mut dice, 2);
            let pairs = borrowed(&owned);
            let written = encode(&pairs);

            // Field by field, in the order given.
            let read = fields(&written).expect("the writer's own bytes");
            let read: Vec<(u32, Value<'_>)> = read
                .iter()
                .map(|one_field| (one_field.number, one_field.value))
                .collect();
            assert_eq!(read, pairs);

            // And as a map: each number with its values in order.
            let mut expected = Message::new();
            for &(number, value) in &pairs {
                expected.entry(number).or_default().push(value);
            }
            assert_eq!(decode(&written), Ok(expected));

            // What was written from fields reads back as the same bytes.
            assert_eq!(encode(&read), written);
            nested += u32::from(
                pairs
                    .iter()
                    .filter_map(|(_, value)| value.bytes())
                    .any(|inner| inner.len() > 1 && fields(inner).is_ok()),
            );
        }
        assert!(nested > 200, "only {nested} messages had a nested message");
    }

    // ---- Any bytes at all ----

    /// Calls everything that takes bytes, and checks that the answers agree
    /// with each other. Says whether the bytes were a message.
    fn exercise(input: &[u8], dice: &mut Dice) -> bool {
        // Varints from every start, the end and past it included.
        for start in 0..=input.len() + 1 {
            match read_varint(input, start) {
                Ok((number, next)) => {
                    assert!(start < next && next <= input.len());
                    assert!(next - start <= 10);
                    let written = enc_varint(number);
                    assert!(written.len() <= next - start);
                    assert_eq!(read_varint(&written, 0), Ok((number, written.len())));
                }
                Err(reason) => assert!(matches!(
                    reason,
                    Malformed::VarintCutOff | Malformed::VarintTooLong
                )),
            }
        }

        // Text of any bytes is some text, with no zero character in it.
        let as_text = text(bytes(input));
        assert!(!as_text.contains('\0'));
        assert!(as_text.chars().count() <= input.len());
        assert_eq!(text_or(bytes(input), "?"), as_text);
        if looks_like_text(input) {
            assert!(!input.is_empty() && !input.contains(&0));
            assert!(!as_text.is_empty());
        }
        if input.is_ascii() && !input.contains(&0) {
            assert_eq!(as_text.as_bytes(), input);
        }

        // A signed reading of any number with any width.
        let number = dice.number();
        let width = u32::try_from(dice.below(70)).expect("a small number");
        let signed = sint(number, width);
        if width == 64 {
            assert_eq!(signed, number as i64);
        }
        if (1..=64).contains(&width) {
            // A number that fits the width keeps its bits, and the signed
            // reading is one that the width can hold.
            let mask = u64::MAX >> (64 - width);
            let fitting = number & mask;
            let signed = sint(fitting, width);
            assert_eq!(signed as u64 & mask, fitting);
            let half = 1_i128 << (width - 1);
            assert!((-half..half).contains(&i128::from(signed)));
        }

        let read = fields(input);
        let decoded = decode(input);
        assert_eq!(try_decode(input), decoded.clone().ok());
        match (read, decoded) {
            (Ok(read), Ok(decoded)) => {
                let total: usize = decoded.values().map(Vec::len).sum();
                assert_eq!(total, read.len());
                let whole = input.as_ptr_range();
                for one_field in &read {
                    assert!((1..=MAX_FIELD).contains(&one_field.number));
                    assert!(matches!(one_field.wire_type(), 0 | 1 | 2 | 5));
                    assert!(many(&decoded, one_field.number).contains(&one_field.value));
                    if let Value::Bytes(part) = one_field.value {
                        let part_range = part.as_ptr_range();
                        assert!(whole.start <= part_range.start && part_range.end <= whole.end);
                        // A nested message, text, or neither: all are fine.
                        let _ = try_decode(part);
                        let _ = text(Some(one_field.value));
                        let _ = looks_like_text(part);
                    }
                }
                for (&number, values) in &decoded {
                    assert_eq!(one(&decoded, number), values.last().copied());
                    assert_eq!(many(&decoded, number), values.as_slice());
                }
                // Writing the fields again gives a message with the same
                // fields. It can be shorter: the writer never pads a varint.
                let pairs: Vec<(u32, Value<'_>)> = read
                    .iter()
                    .map(|one_field| (one_field.number, one_field.value))
                    .collect();
                let written = encode(&pairs);
                assert!(written.len() <= input.len());
                assert_eq!(fields(&written), Ok(read));
                true
            }
            (Err(first), Err(second)) => {
                assert_eq!(first, second);
                false
            }
            (read, decoded) => panic!("fields gave {read:?} but decode gave {decoded:?}"),
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic() {
        let mut dice = Dice(1_000_003);
        let mut inputs = 0_u32;
        let mut accepted_random = 0_u32;
        let mut accepted_changed = 0_u32;
        let mut refused_changed = 0_u32;

        // Bytes with no plan at all, short and long.
        for _ in 0..12_000 {
            let length = match dice.below(4) {
                0 => dice.below(4),
                1 | 2 => dice.below(24),
                _ => dice.below(300),
            };
            let input = dice.bytes(length);
            let accepted = exercise(&input, &mut dice);
            accepted_random += u32::from(accepted && !input.is_empty());
            inputs += 1;
        }

        // Bytes from the corners of the format: keys, lengths and long
        // varints in any order.
        let corners: [u8; 16] = [
            0x00, 0x01, 0x02, 0x05, 0x08, 0x09, 0x0A, 0x0D, 0x0F, 0x7F, 0x80, 0x81, 0xFE, 0xFF,
            0x12, 0x1A,
        ];
        for _ in 0..6_000 {
            let length = dice.below(40);
            let input: Vec<u8> = (0..length)
                .map(|_| corners[dice.below(corners.len())])
                .collect();
            let accepted = exercise(&input, &mut dice);
            accepted_random += u32::from(accepted && !input.is_empty());
            inputs += 1;
        }

        // Good messages with a few bytes changed, added, taken out or cut
        // off.
        for _ in 0..14_000 {
            let owned = message(&mut dice, 2);
            let mut input = encode(&borrowed(&owned));
            for _ in 0..1 + dice.below(3) {
                let at = dice.below(input.len() + 1);
                match dice.below(6) {
                    0 if at < input.len() => input[at] = dice.byte(),
                    1 if at < input.len() => input[at] ^= 1 << dice.below(8),
                    2 => input.insert(at, dice.byte()),
                    3 if at < input.len() => {
                        input.remove(at);
                    }
                    4 => input.truncate(at),
                    _ => {
                        let more = dice.below(4);
                        input.extend(dice.bytes(more));
                    }
                }
            }
            if exercise(&input, &mut dice) {
                accepted_changed += 1;
            } else {
                refused_changed += 1;
            }
            inputs += 1;
        }

        assert!(inputs >= 20_000, "only {inputs} inputs");
        // The inputs are a real mix. Some of the random ones are messages
        // (empty ones are not counted), and many of the changed ones end
        // either way.
        assert!(
            accepted_random > 100,
            "{accepted_random} random inputs were messages"
        );
        assert!(
            accepted_changed > 1_000,
            "{accepted_changed} changed messages were accepted"
        );
        assert!(
            refused_changed > 1_000,
            "{refused_changed} changed messages were refused"
        );
    }

    #[test]
    fn stretches_are_judged_like_messages() {
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut roll = |bound: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) % bound
        };
        let mut messages = 0;
        for round in 0..60 {
            let length = roll(90) as usize;
            let bytes: Vec<u8> = (0..length)
                .map(|_| match round % 3 {
                    // Mostly small fields, some that skip a few bytes, and a
                    // few bytes that no field starts with.
                    0 => 8 * (1 + roll(15)) as u8,
                    1 => [0x08, 0x10, 0x0A, 0x0D, 0x09, 0x04, 0x80, 0][roll(8) as usize],
                    _ => roll(256) as u8,
                })
                .collect();
            // One goes field by field as long as it may, the other never does.
            let mut first = Stretches::new(&bytes);
            let mut second = Stretches::new(&bytes);
            second.left = 0;
            for start in 0..=length + 2 {
                for end in 0..=length + 2 {
                    let stretch = bytes.get(start..end);
                    let expected = stretch.and_then(|one| Some(fields(one).ok()?.len()));
                    assert_eq!(first.count(start, end), expected, "{start}..{end}");
                    assert_eq!(second.count(start, end), expected, "{start}..{end}");
                    messages += usize::from(expected.is_some_and(|count| count > 1));
                }
            }
        }
        assert!(messages > 5_000, "{messages}");
    }
}
