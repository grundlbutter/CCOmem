//! Frames: how the messages that the game client has received lie in its
//! memory, and how to find them among other bytes.
//!
//! A frame is one message with a short header in front:
//!
//! ```text
//! u16   length of the whole frame, these 4 header bytes included
//! u16   message number: which kind of message this is
//! ...   the payload: length - 4 bytes of protobuf
//! ```
//!
//! Both numbers are stored low byte first. The client keeps the frames it
//! has received back to back. Nothing marks where they lie in a block of
//! memory. What gives them away is a run: frames that follow each other by
//! their length fields, and whose payloads all parse as protobuf to the
//! last byte (see [`crate::pb`]).
//!
//! - [`find_runs`] gives every run in a block of bytes.
//! - [`KnownNumbers`] says which message numbers may start a run.
//! - [`frame_bytes`] builds one frame. Tests and stand-in data use it.
//!
//! ```
//! use ccomem_core::frames::{self, KnownNumbers};
//! use ccomem_core::pb::{self, Value};
//!
//! // Two frames with other bytes before and after them.
//! let two_fields = [(1, Value::Varint(150)), (2, Value::Varint(7))];
//! let first = frames::frame_bytes(1001, &pb::encode(&two_fields));
//! let second = frames::frame_bytes(1002, &pb::encode(&[(2, Value::Bytes(b"Alpha"))]));
//! let mut block = vec![0xFF; 10];
//! block.extend(first.expect("a short payload"));
//! block.extend(second.expect("a short payload"));
//! block.extend([0xFF; 10]);
//!
//! let known: KnownNumbers = [1001, 1002].into_iter().collect();
//! let runs = frames::find_runs(&block, &known, frames::MIN_RUN, frames::SINGLE_MIN_FIELDS);
//! assert_eq!(runs.len(), 1);
//! assert_eq!(runs[0].start, 10);
//! assert_eq!(runs[0].frames[1].number, 1002);
//! assert_eq!(runs[0].frames[1].payload, [0x12, 0x05, b'A', b'l', b'p', b'h', b'a']);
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

use std::fmt;
use std::ops::Range;

use crate::pb::Stretches;

/// The length of a frame's header in bytes: the length field and the
/// message number.
pub const HEADER: usize = 4;

/// The shortest frame that the search believes, in bytes. A shorter one has
/// a payload of under four bytes, which is too little to tell a message
/// from other bytes.
pub const MIN_FRAME: usize = 8;

/// The longest frame that the search believes, in bytes.
pub const MAX_FRAME: usize = 4096;

/// The message numbers that a message of the game can plausibly have: from
/// 1000 up to, and not including, 12000.
pub const PLAUSIBLE_NUMBERS: Range<u16> = 1000..12000;

/// How many frames a run needs, unless the caller asks for another number.
pub const MIN_RUN: usize = 2;

/// How many fields the payload of a frame needs for that frame to count as
/// a run alone, unless the caller asks for another number.
pub const SINGLE_MIN_FIELDS: usize = 3;

/// A set of message numbers: those that the caller knows the game to use.
/// Only a frame with one of these numbers can start a run.
#[derive(Clone, PartialEq, Eq)]
pub struct KnownNumbers {
    /// One bit for each of the 65536 numbers, 64 to a word.
    words: Vec<u64>,
}

impl KnownNumbers {
    /// A set with no number in it.
    pub fn new() -> KnownNumbers {
        KnownNumbers {
            words: vec![0; 1024],
        }
    }

    /// The set of every number in [`PLAUSIBLE_NUMBERS`]. This is the set to
    /// search with when no list of the game's numbers is at hand.
    pub fn plausible() -> KnownNumbers {
        PLAUSIBLE_NUMBERS.collect()
    }

    /// Puts a number into the set.
    pub fn insert(&mut self, number: u16) {
        if let Some(word) = self.words.get_mut(usize::from(number >> 6)) {
            *word |= 1 << (number & 63);
        }
    }

    /// Whether a number is in the set.
    pub fn contains(&self, number: u16) -> bool {
        self.words
            .get(usize::from(number >> 6))
            .is_some_and(|word| word >> (number & 63) & 1 == 1)
    }

    /// How many numbers are in the set.
    pub fn len(&self) -> usize {
        self.words
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    /// Whether the set has no number in it.
    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|&word| word == 0)
    }
}

impl Default for KnownNumbers {
    /// A set with no number in it.
    fn default() -> KnownNumbers {
        KnownNumbers::new()
    }
}

impl FromIterator<u16> for KnownNumbers {
    fn from_iter<I: IntoIterator<Item = u16>>(numbers: I) -> KnownNumbers {
        let mut known = KnownNumbers::new();
        for number in numbers {
            known.insert(number);
        }
        known
    }
}

impl fmt::Debug for KnownNumbers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "KnownNumbers({} numbers)", self.len())
    }
}

/// One frame of a [`Run`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunFrame<'a> {
    /// Where the frame starts in the searched bytes.
    pub start: usize,
    /// Its message number.
    pub number: u16,
    /// Its payload, borrowed from the searched bytes: protobuf with at
    /// least one field.
    pub payload: &'a [u8],
}

/// Frames that lie back to back, each one a well-formed message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run<'a> {
    /// Where the first frame starts in the searched bytes.
    pub start: usize,
    /// The frames in the order they lie. [`find_runs`] never gives a run
    /// without a frame.
    pub frames: Vec<RunFrame<'a>>,
}

impl Run<'_> {
    /// Where the run ends: the index of the byte after its last frame.
    pub fn end(&self) -> usize {
        self.frames
            .last()
            .map_or(self.start, |last| last.start + HEADER + last.payload.len())
    }
}

/// The two numbers of the header at `at`: the frame's length and its message
/// number. `None` when fewer than four bytes are left there.
pub(crate) fn header_at(bytes: &[u8], at: usize) -> Option<(usize, u16)> {
    let &[length_low, length_high, number_low, number_high] =
        bytes.get(at..)?.first_chunk::<HEADER>()?;
    let length = u16::from_le_bytes([length_low, length_high]);
    let number = u16::from_le_bytes([number_low, number_high]);
    Some((usize::from(length), number))
}

/// Every place where a run could start, from the lowest up: the four bytes
/// there read as a header with a length from [`MIN_FRAME`] to [`MAX_FRAME`]
/// and a known message number. Whether a whole frame lies there is not
/// looked at yet. Bytes shorter than [`MIN_FRAME`] hold no such place.
fn candidates<'a>(bytes: &'a [u8], known: &'a KnownNumbers) -> impl Iterator<Item = usize> + 'a {
    let places = if bytes.len() < MIN_FRAME {
        0
    } else {
        bytes.len() - (HEADER - 1)
    };
    (0..places).filter(move |&at| {
        header_at(bytes, at).is_some_and(|(length, number)| {
            (MIN_FRAME..=MAX_FRAME).contains(&length) && known.contains(number)
        })
    })
}

/// Follows frames from `start` for as long as each one is a well-formed
/// message, and gives them.
///
/// A frame is well-formed when its length is from [`MIN_FRAME`] to
/// [`MAX_FRAME`], all of it lies in `bytes`, and its payload is protobuf
/// with at least one field. Its message number must be known. With
/// `loose_after_first`, a number that is not known but is one of the
/// [`PLAUSIBLE_NUMBERS`] is accepted too, in every frame but the first.
///
/// Gives also how many fields the first frame has. `messages` is made of the
/// same bytes.
fn walk<'a>(
    bytes: &'a [u8],
    start: usize,
    known: &KnownNumbers,
    loose_after_first: bool,
    messages: &mut Stretches<'_>,
) -> (Vec<RunFrame<'a>>, usize) {
    let mut out = Vec::new();
    let mut in_first = 0;
    let mut at = start;
    while let Some((length, number)) = header_at(bytes, at) {
        if !(MIN_FRAME..=MAX_FRAME).contains(&length) {
            break;
        }
        // The whole frame must lie in the bytes.
        let Some(payload) = bytes.get(at + HEADER..at + length) else {
            break;
        };
        let loose = loose_after_first && !out.is_empty() && PLAUSIBLE_NUMBERS.contains(&number);
        if !known.contains(number) && !loose {
            break;
        }
        match messages.count(at + HEADER, at + length) {
            None | Some(0) => break,
            Some(fields) if out.is_empty() => in_first = fields,
            Some(_) => {}
        }
        out.push(RunFrame {
            start: at,
            number,
            payload,
        });
        at += length;
    }
    (out, in_first)
}

/// Every run of well-formed frames in `bytes`, from the lowest up. No two
/// runs share a byte.
///
/// A run needs `min_run` frames. A shorter one counts only when it is one
/// frame alone whose payload has at least `single_min_fields` fields: one
/// short frame alone comes about by chance too easily among other bytes.
/// [`MIN_RUN`] and [`SINGLE_MIN_FIELDS`] are the usual two numbers.
///
/// A run starts with a known message number. After its first frame, a
/// number that is not known but is one of the [`PLAUSIBLE_NUMBERS`] is
/// accepted too. That is how a kind of message nobody listed yet shows up.
///
/// No bytes make this panic. Bytes without a run give an empty list. No bytes
/// make it slow either: the time goes by how many bytes there are.
pub fn find_runs<'a>(
    bytes: &'a [u8],
    known: &KnownNumbers,
    min_run: usize,
    single_min_fields: usize,
) -> Vec<Run<'a>> {
    let mut runs = Vec::new();
    let mut messages = Stretches::new(bytes);
    // Where the last run ended. A place before it is part of that run.
    let mut consumed = 0;
    for start in candidates(bytes, known) {
        if start < consumed {
            continue;
        }
        let (frames, in_first) = walk(bytes, start, known, true, &mut messages);
        if frames.is_empty() {
            continue;
        }
        if frames.len() < min_run && (frames.len() != 1 || in_first < single_min_fields) {
            continue;
        }
        let run = Run { start, frames };
        consumed = run.end();
        runs.push(run);
    }
    runs
}

/// One frame: the header for `number` and `payload`, then the payload.
/// `None` when the payload is longer than 65531 bytes, because the length
/// field cannot say more than 65535.
pub fn frame_bytes(number: u16, payload: &[u8]) -> Option<Vec<u8>> {
    let length = u16::try_from(payload.len().checked_add(HEADER)?).ok()?;
    let mut frame = Vec::with_capacity(usize::from(length));
    frame.extend_from_slice(&length.to_le_bytes());
    frame.extend_from_slice(&number.to_le_bytes());
    frame.extend_from_slice(payload);
    Some(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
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

    /// Bytes that can never look like the header of a frame: every length
    /// read from them is far above the longest frame.
    fn noise(length: usize) -> Vec<u8> {
        [0xFF, 0xFE].into_iter().cycle().take(length).collect()
    }

    /// A payload of one field: a list of `count` small records.
    fn records(dice: &mut Dice, count: usize) -> Vec<u8> {
        let mut payload = Vec::new();
        for _ in 0..count {
            let record = pb::encode(&[
                (1, Value::Varint(100_000 + dice.below(50_000) as u64)),
                (2, Value::Varint(10)),
                (3, Value::Varint(20)),
            ]);
            payload.extend(pb::enc_field(1, Value::Bytes(&record)));
        }
        payload
    }

    /// A frame with a payload of one to four records.
    fn any_frame(dice: &mut Dice, number: u16) -> Vec<u8> {
        let count = 1 + dice.below(4);
        frame(number, &records(dice, count))
    }

    /// A payload of two fields, and one of six.
    fn thin() -> Vec<u8> {
        pb::encode(&[(1, Value::Varint(123_456)), (2, Value::Varint(5))])
    }

    fn rich() -> Vec<u8> {
        pb::encode(&[
            (1, Value::Varint(7)),
            (2, Value::Varint(234_567)),
            (3, Value::Varint(2_000_000_000)),
            (4, Value::Varint(300)),
            (5, Value::Varint(150)),
            (6, Value::Varint(1000)),
        ])
    }

    fn default_runs<'a>(bytes: &'a [u8], known: &KnownNumbers) -> Vec<Run<'a>> {
        find_runs(bytes, known, MIN_RUN, SINGLE_MIN_FIELDS)
    }

    fn numbers(run: &Run<'_>) -> Vec<u16> {
        run.frames.iter().map(|one| one.number).collect()
    }

    fn lengths(runs: &[Run<'_>]) -> Vec<usize> {
        runs.iter().map(|run| run.frames.len()).collect()
    }

    // ---- Building a frame ----

    /// Only the frames.
    fn walk<'a>(
        bytes: &'a [u8],
        start: usize,
        known: &KnownNumbers,
        loose_after_first: bool,
    ) -> Vec<RunFrame<'a>> {
        super::walk(
            bytes,
            start,
            known,
            loose_after_first,
            &mut Stretches::new(bytes),
        )
        .0
    }

    #[test]
    fn a_frame_is_a_header_and_the_payload() {
        // The length counts its own four header bytes. 1006 is 0x03EE.
        assert_eq!(
            frame_bytes(1006, &[0x08, 0x01]),
            Some(vec![0x06, 0x00, 0xEE, 0x03, 0x08, 0x01])
        );
        assert_eq!(frame_bytes(0, &[]), Some(vec![0x04, 0x00, 0x00, 0x00]));
        assert_eq!(frame_bytes(0xFFFF, &[]), Some(vec![0x04, 0x00, 0xFF, 0xFF]));
        assert_eq!(HEADER, 4);
        // 300 bytes of payload: the length is 304, which is 0x0130.
        let long = frame_bytes(1001, &[7; 300]).expect("a payload that fits");
        assert_eq!(long.len(), 304);
        assert_eq!(long[..4], [0x30, 0x01, 0xE9, 0x03]);
        assert_eq!(long[4..], [7; 300]);
    }

    #[test]
    fn too_long_payload_gives_no_frame() {
        let longest = vec![1; 65_531];
        let built = frame_bytes(1001, &longest).expect("the longest payload there is");
        assert_eq!(built.len(), 65_535);
        assert_eq!(built[..2], [0xFF, 0xFF]);
        assert_eq!(frame_bytes(1001, &vec![1; 65_532]), None);
        assert_eq!(frame_bytes(1001, &vec![1; 70_000]), None);
    }

    // ---- The set of known numbers ----

    #[test]
    fn a_set_holds_the_numbers_put_into_it() {
        let mut set = KnownNumbers::new();
        assert!(set.is_empty());
        assert_eq!(set.len(), 0);
        assert!(!set.contains(1001));
        set.insert(1001);
        set.insert(1001);
        set.insert(0);
        set.insert(u16::MAX);
        assert_eq!(set.len(), 3);
        assert!(!set.is_empty());
        assert!(set.contains(1001) && set.contains(0) && set.contains(u16::MAX));
        assert!(!set.contains(1000) && !set.contains(1002) && !set.contains(1));
        assert_eq!(KnownNumbers::default(), KnownNumbers::new());

        let collected = known();
        assert_eq!(collected.len(), KNOWN.len());
        for number in 0..=u16::MAX {
            assert_eq!(
                collected.contains(number),
                KNOWN.contains(&number),
                "{number}"
            );
        }
        assert_eq!(format!("{collected:?}"), "KnownNumbers(8 numbers)");
    }

    #[test]
    fn plausible_set_is_plausible_range() {
        let plausible = KnownNumbers::plausible();
        assert_eq!(plausible.len(), 11_000);
        for number in 0..=u16::MAX {
            assert_eq!(
                plausible.contains(number),
                (1000..12_000).contains(&number),
                "{number}"
            );
        }
        assert_eq!(PLAUSIBLE_NUMBERS, 1000..12_000);
    }

    // ---- Finding runs ----

    #[test]
    fn finds_a_run_between_other_bytes() {
        let mut dice = Dice(7);
        let order = [1004, 1005, 1006, 1005, 1008, 1003, 1007];
        let parts: Vec<Vec<u8>> = order
            .iter()
            .map(|&number| any_frame(&mut dice, number))
            .collect();
        let lead = noise(301);
        let block = [lead.clone(), parts.concat(), noise(77)].concat();

        let known = known();
        let runs = default_runs(&block, &known);
        assert_eq!(runs.len(), 1);
        let run = &runs[0];
        assert_eq!(run.start, lead.len());
        assert_eq!(numbers(run), order);
        assert_eq!(run.end(), lead.len() + parts.concat().len());
        // Each frame is where it was put, and gives its own payload back.
        let mut expected_start = lead.len();
        for (found, part) in run.frames.iter().zip(&parts) {
            assert_eq!(found.start, expected_start);
            assert_eq!(frame(found.number, found.payload), *part);
            expected_start += part.len();
        }
    }

    #[test]
    fn two_runs_with_other_bytes_between_them() {
        let mut dice = Dice(8);
        let first: Vec<u8> = (0..5).flat_map(|_| any_frame(&mut dice, 1005)).collect();
        let second: Vec<u8> = (0..3).flat_map(|_| any_frame(&mut dice, 1006)).collect();
        let block = [noise(40), first.clone(), noise(100), second].concat();
        let known = known();
        let runs = default_runs(&block, &known);
        assert_eq!(lengths(&runs), [5, 3]);
        assert_eq!(runs[0].start, 40);
        assert_eq!(runs[0].end(), 40 + first.len());
        assert_eq!(runs[1].start, 40 + first.len() + 100);
        assert_eq!(runs[1].end(), block.len());
    }

    #[test]
    fn a_frame_alone_needs_three_fields() {
        let known = known();
        let thin = frame(1002, &thin());
        let rich = frame(1003, &rich());
        let alone = |middle: &[u8]| [noise(64), middle.to_vec(), noise(64)].concat();

        // Two fields alone: too little.
        assert!(default_runs(&alone(&thin), &known).is_empty());
        // Six fields alone: a run of one frame.
        let block = alone(&rich);
        let runs = default_runs(&block, &known);
        assert_eq!(lengths(&runs), [1]);
        assert_eq!(runs[0].start, 64);
        // Two thin frames are a run, unless three frames are asked for.
        let pair = alone(&[thin.clone(), thin.clone()].concat());
        assert_eq!(lengths(&default_runs(&pair, &known)), [2]);
        assert!(find_runs(&pair, &known, 3, SINGLE_MIN_FIELDS).is_empty());
        assert_eq!((MIN_RUN, SINGLE_MIN_FIELDS), (2, 3));
    }

    #[test]
    fn fields_of_a_lone_frame_can_be_chosen() {
        let known = known();
        let three = frame(
            1002,
            &pb::encode(&[
                (1, Value::Varint(1)),
                (2, Value::Varint(2)),
                (3, Value::Varint(3)),
            ]),
        );
        let two = frame(1002, &thin());
        let around = |middle: &[u8]| [noise(10), middle.to_vec(), noise(10)].concat();
        // Exactly three fields is enough for the usual rule.
        assert_eq!(lengths(&default_runs(&around(&three), &known)), [1]);
        assert!(find_runs(&around(&three), &known, MIN_RUN, 4).is_empty());
        assert!(default_runs(&around(&two), &known).is_empty());
        assert_eq!(lengths(&find_runs(&around(&two), &known, MIN_RUN, 2)), [1]);
        assert_eq!(lengths(&find_runs(&around(&two), &known, MIN_RUN, 0)), [1]);
        // A repeated field counts once for each time it is written.
        let repeated = frame(
            1002,
            &pb::encode(&[
                (5, Value::Varint(1)),
                (5, Value::Varint(2)),
                (5, Value::Varint(3)),
            ]),
        );
        assert_eq!(lengths(&default_runs(&around(&repeated), &known)), [1]);
    }

    #[test]
    fn too_short_run_counts_as_one_rich_frame() {
        let mut dice = Dice(9);
        let known = known();
        // Five frames of one field each, then one frame of six fields that
        // stands alone.
        let five: Vec<u8> = (0..5)
            .flat_map(|_| frame(1001, &records(&mut dice, 1)))
            .collect();
        let rich = frame(1003, &rich());
        let block = [noise(20), five.clone(), noise(20), rich, noise(20)].concat();
        // Eight frames are asked for. Five in a row are not enough, and
        // they are not "one frame alone" either. The rich frame alone still
        // counts, as it always does.
        let runs = find_runs(&block, &known, 8, SINGLE_MIN_FIELDS);
        assert_eq!(lengths(&runs), [1]);
        assert_eq!(numbers(&runs[0]), [1003]);
        // Asked for one frame, or for none: everything well-formed counts.
        assert_eq!(lengths(&find_runs(&block, &known, 1, 1)), [5, 1]);
        assert_eq!(lengths(&find_runs(&block, &known, 0, 99)), [5, 1]);
        // Asked for five, the five are a run.
        assert_eq!(lengths(&find_runs(&block, &known, 5, 99)), [5]);
    }

    #[test]
    fn last_frame_of_a_short_run_stands_alone() {
        let mut dice = Dice(19);
        let known = known();
        // Four frames of one field each, then a fifth with six fields.
        let four: Vec<u8> = (0..4)
            .flat_map(|_| frame(1001, &records(&mut dice, 1)))
            .collect();
        let block = [noise(20), four.clone(), frame(1002, &rich()), noise(20)].concat();
        // With eight frames asked for, the search goes from frame to frame.
        // From each of the first four it finds a run that is too short and
        // is not one frame alone. From the fifth it finds one frame, with
        // fields enough to count alone.
        let runs = find_runs(&block, &known, 8, SINGLE_MIN_FIELDS);
        assert_eq!(lengths(&runs), [1]);
        assert_eq!(runs[0].start, 20 + four.len());
        assert_eq!(numbers(&runs[0]), [1002]);
        // The usual two frames are there from the start.
        assert_eq!(lengths(&default_runs(&block, &known)), [5]);
    }

    #[test]
    fn unknown_number_counts_only_in_a_run() {
        let mut dice = Dice(10);
        let known = known();
        // 5000 is plausible and not known.
        let new = frame(5000, &pb::encode(&[(1, Value::Varint(5_000_000_000_000))]));

        let inside = [
            noise(32),
            any_frame(&mut dice, 1005),
            new.clone(),
            any_frame(&mut dice, 1005),
            any_frame(&mut dice, 1005),
        ]
        .concat();
        let runs = default_runs(&inside, &known);
        assert_eq!(runs.len(), 1);
        assert_eq!(numbers(&runs[0]), [1005, 5000, 1005, 1005]);

        // In front, it cannot start the run: the run starts after it.
        let leading = [
            noise(32),
            new.clone(),
            any_frame(&mut dice, 1005),
            any_frame(&mut dice, 1005),
        ]
        .concat();
        let runs = default_runs(&leading, &known);
        assert_eq!(runs.len(), 1);
        assert_eq!(numbers(&runs[0]), [1005, 1005]);
        assert_eq!(runs[0].start, 32 + new.len());

        // A number outside the plausible range ends the run where it is.
        // The one frame after it has one field and is no run alone.
        let far = frame(40_000, &pb::encode(&[(1, Value::Varint(1_000_000_000))]));
        let block = [
            noise(32),
            any_frame(&mut dice, 1005),
            any_frame(&mut dice, 1005),
            far,
            frame(1005, &records(&mut dice, 1)),
        ]
        .concat();
        let runs = default_runs(&block, &known);
        assert_eq!(lengths(&runs), [2]);
    }

    #[test]
    fn the_plausible_range_has_exact_ends() {
        let mut dice = Dice(11);
        let known = known();
        // One field, in a frame of ten bytes.
        let payload = pb::encode(&[(1, Value::Varint(1_000_000_000))]);
        for (number, accepted) in [(999, false), (1000, true), (11_999, true), (12_000, false)] {
            let block = [
                frame(1001, &records(&mut dice, 1)),
                frame(number, &payload),
                frame(1001, &records(&mut dice, 1)),
            ]
            .concat();
            let runs = default_runs(&block, &known);
            if accepted {
                assert_eq!(lengths(&runs), [3], "{number}");
                assert_eq!(numbers(&runs[0]), [1001, number, 1001]);
            } else {
                // One frame of one field before it and one after it: neither
                // is a run.
                assert!(runs.is_empty(), "{number}");
            }
        }
    }

    #[test]
    fn any_plausible_number_starts_a_run() {
        let mut dice = Dice(12);
        let block = [
            noise(8),
            any_frame(&mut dice, 5000),
            any_frame(&mut dice, 11_999),
            any_frame(&mut dice, 1000),
            any_frame(&mut dice, 12_000),
        ]
        .concat();
        let runs = default_runs(&block, &KnownNumbers::plausible());
        assert_eq!(runs.len(), 1);
        assert_eq!(numbers(&runs[0]), [5000, 11_999, 1000]);
        // With no number known, nothing starts a run.
        assert!(default_runs(&block, &KnownNumbers::new()).is_empty());
    }

    #[test]
    fn a_payload_that_is_not_protobuf_ends_run() {
        let mut dice = Dice(13);
        let known = known();
        // A length-delimited field that says it is longer than what is left.
        let broken = frame(1005, &[0x12, 0x40, 0x01, 0x02]);
        let block = [
            noise(16),
            any_frame(&mut dice, 1005),
            any_frame(&mut dice, 1005),
            broken,
            any_frame(&mut dice, 1005),
            any_frame(&mut dice, 1005),
            any_frame(&mut dice, 1005),
        ]
        .concat();
        assert_eq!(lengths(&default_runs(&block, &known)), [2, 3]);
    }

    #[test]
    fn equal_blocks_tile_like_frames_not_run() {
        // A table of 48-byte entries that each start with "30 00 EA 03".
        // Read as frames they have length 48 and number 1002 and follow
        // each other exactly. Only the payload shows that they are no
        // messages: 44 zero bytes are not protobuf.
        let entry = [vec![0x30, 0x00, 0xEA, 0x03], vec![0; 44]].concat();
        let table = entry.repeat(80);
        let known = known();
        assert!(default_runs(&table, &known).is_empty());
        assert!(find_runs(&table, &known, 0, 0).is_empty());
    }

    #[test]
    fn frames_of_a_wrong_length_not_believed() {
        let mut dice = Dice(14);
        let known = known();
        // Seven bytes: one under the shortest.
        let tiny = frame(1005, &[0x08, 0x01, 0x10]);
        assert_eq!(tiny.len(), MIN_FRAME - 1);
        let block = [noise(16), tiny.repeat(4)].concat();
        assert!(default_runs(&block, &known).is_empty());
        // Eight bytes: the shortest. Two of them are a run.
        let shortest = frame(1005, &[0x08, 0x01, 0x10, 0x02]);
        assert_eq!(shortest.len(), MIN_FRAME);
        let block = [noise(16), shortest.repeat(2)].concat();
        assert_eq!(lengths(&default_runs(&block, &known)), [2]);

        // One byte over the longest, and exactly the longest: a payload of
        // one bytes field of the right size.
        let payload_of = |total: usize| {
            // 4 header bytes, 1 for the field's number, 2 for its length.
            pb::enc_field(1, Value::Bytes(&vec![b'x'; total - 7]))
        };
        let longest = frame(1005, &payload_of(MAX_FRAME));
        assert_eq!(longest.len(), MAX_FRAME);
        let over = frame(1005, &payload_of(MAX_FRAME + 1));
        assert_eq!(over.len(), MAX_FRAME + 1);
        let block = [noise(16), over.repeat(2)].concat();
        assert!(default_runs(&block, &known).is_empty());
        let block = [noise(16), longest.repeat(2)].concat();
        assert_eq!(lengths(&default_runs(&block, &known)), [2]);
        assert_eq!((MIN_FRAME, MAX_FRAME), (8, 4096));

        // The last frame runs off the end of the bytes: it is not part of
        // the run.
        let mut cut = [
            noise(16),
            any_frame(&mut dice, 1005),
            any_frame(&mut dice, 1005),
            any_frame(&mut dice, 1005),
        ]
        .concat();
        cut.truncate(cut.len() - 3);
        assert_eq!(lengths(&default_runs(&cut, &known)), [2]);
    }

    #[test]
    fn empty_and_short_bytes_hold_no_run() {
        let mut dice = Dice(15);
        let known = known();
        assert!(default_runs(&[], &known).is_empty());
        // A whole header and nothing else.
        assert!(default_runs(&[0x08, 0x00, 0xE9, 0x03], &known).is_empty());
        for length in 0..MIN_FRAME {
            assert!(default_runs(&frame(1001, &rich())[..length], &known).is_empty());
        }
        // A run can start at the first byte and end at the last.
        let block = [any_frame(&mut dice, 1001), any_frame(&mut dice, 1001)].concat();
        let runs = default_runs(&block, &known);
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].start, runs[0].end()), (0, block.len()));
    }

    #[test]
    fn search_goes_on_inside_frame_not_run() {
        let mut dice = Dice(16);
        let known = known();
        // Two frames, wrapped up as the one bytes field of an outer frame.
        let inner = [any_frame(&mut dice, 1002), any_frame(&mut dice, 1003)].concat();
        let outer = frame(1001, &pb::enc_field(1, Value::Bytes(&inner)));
        let inner_at = outer.len() - inner.len();

        // The outer frame alone has one field, so it is no run. The search
        // then finds the two frames inside it.
        let block = [noise(12), outer.clone(), noise(12)].concat();
        let runs = default_runs(&block, &known);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].start, 12 + inner_at);
        assert_eq!(numbers(&runs[0]), [1002, 1003]);

        // With a second frame after it, the outer frame is part of a run,
        // and nothing inside a run is looked at again.
        let block = [noise(12), outer, any_frame(&mut dice, 1004), noise(12)].concat();
        let runs = default_runs(&block, &known);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].start, 12);
        assert_eq!(numbers(&runs[0]), [1001, 1004]);
    }

    #[test]
    fn an_empty_run_ends_where_it_starts() {
        // The search never gives one, but anybody can make one.
        let run = Run {
            start: 17,
            frames: Vec::new(),
        };
        assert_eq!(run.end(), 17);
    }

    // ---- The two steps of the search ----

    #[test]
    fn candidates_places_with_plausible_header() {
        let known = known();
        let positions = |bytes: &[u8]| candidates(bytes, &known).collect::<Vec<usize>>();
        // Length 8, number 1001, and nothing after it: a place to look at,
        // though no whole frame lies there.
        let header = [0x08, 0x00, 0xE9, 0x03];
        let block = [noise(5), header.to_vec(), noise(7)].concat();
        assert_eq!(positions(&block), [5]);
        // The last four bytes can be a header too.
        let block = [noise(9), header.to_vec()].concat();
        assert_eq!(positions(&block), [9]);
        // Bytes shorter than the shortest frame hold none.
        assert!(positions(&[0x08, 0x00, 0xE9, 0x03, 0x00, 0x00, 0x00]).is_empty());
        assert_eq!(
            positions(&[0x08, 0x00, 0xE9, 0x03, 0x00, 0x00, 0x00, 0x00]),
            [0]
        );
        assert!(positions(&[]).is_empty());

        // The length must be from 8 to 4096, and the number known.
        let with = |length: u16, number: u16| {
            let mut block = length.to_le_bytes().to_vec();
            block.extend(number.to_le_bytes());
            block.extend(noise(12));
            positions(&block)
        };
        assert!(with(7, 1001).is_empty());
        assert_eq!(with(8, 1001), [0]);
        assert_eq!(with(4096, 1001), [0]);
        assert!(with(4097, 1001).is_empty());
        assert!(with(8, 1009).is_empty());
        assert!(with(8, 5000).is_empty());
    }

    #[test]
    fn walk_follows_well_formed_frames() {
        let mut dice = Dice(17);
        let known = known();
        let new = frame(5000, &pb::encode(&[(1, Value::Varint(1_000_000_000))]));
        let parts = [
            any_frame(&mut dice, 1001),
            new.clone(),
            any_frame(&mut dice, 1002),
        ];
        let block = [noise(6), parts.concat(), noise(6)].concat();

        let loose = walk(&block, 6, &known, true);
        let found: Vec<u16> = loose.iter().map(|one| one.number).collect();
        assert_eq!(found, [1001, 5000, 1002]);
        assert_eq!(loose[1].start, 6 + parts[0].len());
        assert_eq!(loose[1].payload, &new[HEADER..]);

        // Without the loose rule, the number that is not known ends it.
        let strict = walk(&block, 6, &known, false);
        assert_eq!(strict.len(), 1);
        assert_eq!(strict[0], loose[0]);

        // From a place that holds no frame, from the end and from past it.
        assert!(walk(&block, 0, &known, true).is_empty());
        assert!(walk(&block, block.len(), &known, true).is_empty());
        assert!(walk(&block, block.len() + 5, &known, true).is_empty());
        assert!(walk(&block, usize::MAX, &known, true).is_empty());
        // From the frame that is not known: it cannot be the first.
        assert!(walk(&block, 6 + parts[0].len(), &known, true).is_empty());
    }

    // ---- Any bytes at all ----

    /// Checks everything that must hold for the runs found in any bytes.
    /// Gives the number of frames found.
    fn check_runs(
        bytes: &[u8],
        known: &KnownNumbers,
        min_run: usize,
        single_min_fields: usize,
    ) -> usize {
        let runs = find_runs(bytes, known, min_run, single_min_fields);
        let mut previous_end = 0;
        let mut total = 0;
        for run in &runs {
            assert!(!run.frames.is_empty());
            assert!(run.start >= previous_end, "runs share no byte");
            assert_eq!(run.frames[0].start, run.start);
            assert!(known.contains(run.frames[0].number));
            let mut next = run.start;
            for found in &run.frames {
                assert_eq!(found.start, next, "frames lie back to back");
                let length = HEADER + found.payload.len();
                assert!((MIN_FRAME..=MAX_FRAME).contains(&length));
                assert!(known.contains(found.number) || PLAUSIBLE_NUMBERS.contains(&found.number));
                let fields = pb::fields(found.payload).expect("a payload that parses");
                assert!(!fields.is_empty());
                // The frame is exactly the bytes that lie there.
                assert_eq!(
                    frame_bytes(found.number, found.payload).as_deref(),
                    bytes.get(found.start..found.start + length)
                );
                next += length;
            }
            assert_eq!(run.end(), next);
            assert!(run.end() <= bytes.len());
            if run.frames.len() < min_run {
                assert_eq!(run.frames.len(), 1);
                let fields = pb::fields(run.frames[0].payload).expect("a payload that parses");
                assert!(fields.len() >= single_min_fields);
            }
            previous_end = run.end();
            total += run.frames.len();
        }
        // The walk from any place agrees with itself in both of its modes.
        if !bytes.is_empty() {
            let at = bytes.len() / 2;
            let loose = walk(bytes, at, known, true);
            let strict = walk(bytes, at, known, false);
            assert!(strict.len() <= loose.len());
            assert_eq!(strict[..], loose[..strict.len()]);
        }
        total
    }

    #[test]
    fn arbitrary_bytes_never_panic() {
        let mut dice = Dice(65_537);
        let sparse = known();
        let plausible = KnownNumbers::plausible();
        let mut inputs = 0_u32;
        let mut with_frames = 0_u32;
        let mut without = 0_u32;

        // Bytes with no plan at all.
        for _ in 0..3_000 {
            let length = match dice.below(4) {
                0 => dice.below(12),
                1 | 2 => dice.below(200),
                _ => dice.below(3_000),
            };
            let bytes = dice.bytes(length);
            check_runs(&bytes, &sparse, MIN_RUN, SINGLE_MIN_FIELDS);
            check_runs(&bytes, &plausible, dice.below(4), dice.below(5));
            inputs += 1;
        }

        // Headers everywhere: short lengths and plausible numbers, with
        // bytes after them that are sometimes protobuf.
        for _ in 0..3_000 {
            let mut bytes = Vec::new();
            for _ in 0..dice.below(30) {
                let length = (dice.below(40) as u16).to_le_bytes();
                let number = (990 + dice.below(40) as u16).to_le_bytes();
                bytes.extend(length);
                bytes.extend(number);
                for _ in 0..dice.below(12) {
                    bytes.push([0x08, 0x01, 0x10, 0x12, 0x02, 0x00, 0xFF][dice.below(7)]);
                }
            }
            let found = check_runs(&bytes, &plausible, dice.below(4), dice.below(5));
            check_runs(&bytes, &sparse, MIN_RUN, SINGLE_MIN_FIELDS);
            with_frames += u32::from(found > 0);
            without += u32::from(found == 0);
            inputs += 1;
        }

        // Real runs with a few bytes changed, added, removed or cut off.
        for _ in 0..3_000 {
            let mut bytes = noise(dice.below(20));
            for _ in 0..1 + dice.below(8) {
                let number = match dice.below(6) {
                    0 => 5000,
                    1 => 40_000,
                    _ => KNOWN[dice.below(KNOWN.len())],
                };
                let payload = match dice.below(4) {
                    0 => thin(),
                    1 => rich(),
                    _ => {
                        let count = 1 + dice.below(5);
                        records(&mut dice, count)
                    }
                };
                bytes.extend(frame(number, &payload));
            }
            bytes.extend(noise(dice.below(20)));
            for _ in 0..dice.below(4) {
                let at = dice.below(bytes.len() + 1);
                match dice.below(5) {
                    0 if at < bytes.len() => bytes[at] = dice.roll() as u8,
                    1 if at < bytes.len() => bytes[at] ^= 1 << dice.below(8),
                    2 => bytes.insert(at, dice.roll() as u8),
                    3 if at < bytes.len() => {
                        bytes.remove(at);
                    }
                    _ => bytes.truncate(at),
                }
            }
            let found = check_runs(&bytes, &sparse, MIN_RUN, SINGLE_MIN_FIELDS);
            check_runs(&bytes, &plausible, dice.below(10), dice.below(5));
            with_frames += u32::from(found > 0);
            without += u32::from(found == 0);
            inputs += 1;
        }

        assert!(inputs >= 9_000, "only {inputs} inputs");
        assert!(with_frames > 1_000, "{with_frames} inputs held a run");
        assert!(without > 1_000, "{without} inputs held no run");
    }
}
