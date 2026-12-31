//! The book as a file of this program's own, so that a warehouse seen
//! yesterday is known today.
//!
//! [`to_bytes`] gives the bytes of the file, and [`from_bytes`] reads them.
//! Neither opens a file: that is the caller's part.
//!
//! **What is in it:** each character's id, name, level, time and sections.
//! **What is not:** [`Book::rev`], which starts at 0 again; the list of the
//! characters to skip, which the caller saves; and what holds only while the
//! game client runs, such as a first look that waits for its second, the
//! open warehouse, a dialog that goes on, and the items that the game took
//! out of the bag.
//!
//! **The form.** The file begins with [`MAGIC`] and the byte [`VERSION`].
//! Then comes the number of characters, and then the characters, from the
//! smallest id up. The last four bytes are the CRC-32 of all bytes before
//! them, with the lowest byte first.
//!
//! A number is written in groups of 7 bits, the lowest group first. Every
//! byte but the last one has its highest bit set. A number is at most 2^53 - 1,
//! so it takes up to 8 bytes. Before each list, and before a name, comes its
//! length.
//!
//! | part | what is written |
//! |---|---|
//! | a character | id, name, level, seen, a byte of flags for the sections worn, bag, silver, warehouse gold, Treasure Bank and Compose Bank (from the lowest bit up), those of them that are there, the list of the warehouses |
//! | worn | time, a byte with a bit for each place, the pieces that are there: an item and its effect |
//! | bag | time, the list of the items |
//! | silver, warehouse gold | time, amount |
//! | Treasure Bank | time, a byte of flags for the two counts, those that are there: time and amount |
//! | Compose Bank | time, the 21 amounts in the order of the categories |
//! | a warehouse | map id, time, time of the last list, capacity and 1 more (0: not known), the list of the items |
//! | an item | its nine numbers, in the order of [`Item`]'s fields |
//!
//! **Reading is strict.** One wrong byte, and there is no book at all rather
//! than a part of one. Every file that is read gives the same bytes when it
//! is written again.

use crate::book::{
    possible_name, Amount, Bag, Book, Character, ComposeBank, Item, Piece, TreasureBank, Warehouse,
    Worn, MAX_BAG, MAX_CHARACTERS, MAX_NAME, MAX_NUMBER, MAX_STORED_ITEMS, MAX_WAREHOUSES,
    MAX_WAREHOUSE_ITEMS, WORN_PLACES,
};
use crate::kinds::COMPOSE_CATEGORIES;

/// The first bytes of the file.
pub const MAGIC: [u8; 8] = *b"CCOMbook";

/// The version of the form. A change of the form, or of the Compose Bank's
/// categories, needs another one.
pub const VERSION: u8 = 1;

/// No file of [`to_bytes`] is larger, and [`from_bytes`] looks at no larger
/// one. It is less than 2 MiB. This is the size of 64 characters with
/// everything that a book can hold of them, and the largest number in every
/// place.
pub const MAX_FILE: usize =
    MAGIC.len() + 1 + 1 + MAX_CHARACTERS * CHARACTER + MAX_STORED_ITEMS * ITEM + 4;

/// The most bytes of a number, and of one that fits into 32 bits.
const NUMBER: usize = 8;
const SMALL: usize = 5;
const ITEM: usize = 9 * NUMBER;
/// A map id, two times, a capacity and a length. The items are counted for
/// all warehouses together.
const WAREHOUSE: usize = 2 * SMALL + 2 * NUMBER + 2;
/// The parts of a character in the order in which they are written.
const CHARACTER: usize = NUMBER
    + (2 + 4 * MAX_NAME)
    + SMALL
    + NUMBER
    + 1
    + (NUMBER + 1 + WORN_PLACES * (ITEM + NUMBER))
    + (NUMBER + 1 + MAX_BAG * ITEM)
    + 2 * NUMBER
    + 2 * NUMBER
    + (NUMBER + 1 + 4 * NUMBER)
    + (NUMBER + COMPOSE_CATEGORIES.len() * NUMBER)
    + (1 + MAX_WAREHOUSES * WAREHOUSE);

/// The CRC-32 that zip and PNG files use.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let low = crc & 1;
            crc = (crc >> 1) ^ (low * 0xEDB8_8320);
        }
    }
    !crc
}

/// One byte with a bit for each of the parts: set when the part is there.
/// The first part has the lowest bit.
fn flags<const N: usize>(there: [bool; N]) -> u8 {
    let bits = there.iter().rev();
    bits.fold(0, |flags, &bit| (flags << 1) | u8::from(bit))
}

/// The book as the bytes of a file, at most [`MAX_FILE`] of them.
pub fn to_bytes(book: &Book) -> Vec<u8> {
    let mut out = Writer(Vec::new());
    out.0.extend_from_slice(&MAGIC);
    out.0.push(VERSION);
    out.length(book.characters.len());
    for character in book.characters.values() {
        out.character(character);
    }
    let check = crc32(&out.0);
    out.0.extend_from_slice(&check.to_le_bytes());
    out.0
}

/// The book of a file. `None` when the bytes are not exactly what
/// [`to_bytes`] gives for a book: another program's file, another version, a
/// damaged or a cut one, or one with something that no book holds.
pub fn from_bytes(bytes: &[u8]) -> Option<Book> {
    if bytes.len() > MAX_FILE {
        return None;
    }
    let (rest, check) = bytes.split_last_chunk::<4>()?;
    let mut input = Reader(rest.strip_prefix(&MAGIC)?);
    if input.byte()? != VERSION || crc32(rest) != u32::from_le_bytes(*check) {
        return None;
    }
    let mut book = Book::new();
    let mut last = 0;
    for _ in 0..input.length(MAX_CHARACTERS)? {
        let character = input.character()?;
        // From the smallest id up: 0 is none, and none comes twice.
        if character.uid <= last {
            return None;
        }
        last = character.uid;
        book.characters.insert(last, character);
    }
    (input.0.is_empty() && book.stored_items() <= MAX_STORED_ITEMS).then_some(book)
}

struct Writer(Vec<u8>);

impl Writer {
    fn number(&mut self, number: u64) {
        let mut rest = number;
        while rest > 0x7F {
            self.0.push((rest & 0x7F) as u8 | 0x80);
            rest >>= 7;
        }
        self.0.push(rest as u8);
    }

    fn length(&mut self, length: usize) {
        self.number(length as u64);
    }

    fn character(&mut self, character: &Character) {
        self.number(character.uid);
        self.length(character.name.len());
        self.0.extend_from_slice(character.name.as_bytes());
        self.number(u64::from(character.level));
        self.number(character.seen);
        self.0.push(flags([
            character.worn.is_some(),
            character.bag.is_some(),
            character.silver.is_some(),
            character.warehouse_gold.is_some(),
            character.treasure_bank.is_some(),
            character.compose_bank.is_some(),
        ]));
        if let Some(worn) = &character.worn {
            self.number(worn.ts);
            self.0.push(flags(worn.pieces.map(|piece| piece.is_some())));
            for piece in worn.pieces.iter().flatten() {
                self.item(&piece.item);
                self.number(piece.effect);
            }
        }
        if let Some(bag) = &character.bag {
            self.number(bag.ts);
            self.items(&bag.items);
        }
        if let Some(silver) = character.silver {
            self.amount(silver);
        }
        if let Some(gold) = character.warehouse_gold {
            self.amount(gold);
        }
        if let Some(bank) = character.treasure_bank {
            self.number(bank.ts);
            let counts = [bank.meteors, bank.dragonballs];
            self.0.push(flags(counts.map(|count| count.is_some())));
            for count in counts.into_iter().flatten() {
                self.amount(count);
            }
        }
        if let Some(bank) = &character.compose_bank {
            self.number(bank.ts);
            for (_, amount) in bank.amounts {
                self.number(amount);
            }
        }
        self.length(character.warehouses.len());
        for (&map, warehouse) in &character.warehouses {
            self.number(u64::from(map));
            self.number(warehouse.ts);
            self.number(warehouse.listed);
            self.number(warehouse.capacity.map_or(0, |most| u64::from(most) + 1));
            self.items(&warehouse.items);
        }
    }

    fn amount(&mut self, amount: Amount) {
        self.number(amount.ts);
        self.number(amount.amount);
    }

    fn items(&mut self, items: &[Item]) {
        self.length(items.len());
        for item in items {
            self.item(item);
        }
    }

    fn item(&mut self, item: &Item) {
        let numbers = [
            item.uid,
            item.kind,
            item.plus,
            item.dura,
            item.max_dura,
            item.socket1,
            item.socket2,
            item.enchant,
            item.legendary,
        ];
        for number in numbers {
            self.number(number);
        }
    }
}

/// The bytes that are still to be read. Each function takes its part from
/// the front, and gives `None` when that part cannot be in a book's file.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (&first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(first)
    }

    fn number(&mut self) -> Option<u64> {
        let mut number = 0;
        for place in 0..NUMBER {
            let byte = self.byte()?;
            number |= u64::from(byte & 0x7F) << (7 * place);
            if byte & 0x80 == 0 {
                // A 0 at the end would be a longer way to write the same.
                let shortest = byte != 0 || place == 0;
                return (shortest && number <= MAX_NUMBER).then_some(number);
            }
        }
        None
    }

    fn small(&mut self) -> Option<u32> {
        self.number()?.try_into().ok()
    }

    fn length(&mut self, most: usize) -> Option<usize> {
        let length = usize::try_from(self.number()?).ok()?;
        (length <= most).then_some(length)
    }

    /// The bits of a byte of flags, from the lowest up. The bits above them
    /// must not be set.
    fn flags<const N: usize>(&mut self) -> Option<[bool; N]> {
        let byte = self.byte()?;
        let there: [bool; N] = std::array::from_fn(|place| (byte >> place) & 1 == 1);
        (flags(there) == byte).then_some(there)
    }

    fn character(&mut self) -> Option<Character> {
        let uid = self.number()?;
        let length = self.length(4 * MAX_NAME)?;
        let (name, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        let name = std::str::from_utf8(name).ok()?;
        let level = self.small()?;
        if !possible_name(name) || level == 0 {
            return None;
        }
        let mut character = Character::new(uid, name, level, self.number()?);
        let [worn, bag, silver, gold, treasure, compose] = self.flags()?;
        if worn {
            character.worn = Some(self.worn()?);
        }
        if bag {
            let ts = self.number()?;
            let items = self.items(MAX_BAG)?;
            character.bag = Some(Bag { ts, items });
        }
        if silver {
            character.silver = Some(self.amount()?);
        }
        if gold {
            character.warehouse_gold = Some(self.amount()?);
        }
        if treasure {
            character.treasure_bank = Some(self.treasure_bank()?);
        }
        if compose {
            let ts = self.number()?;
            let mut amounts = COMPOSE_CATEGORIES.map(|category| (category, 0));
            for pair in &mut amounts {
                pair.1 = self.number()?;
            }
            character.compose_bank = Some(ComposeBank { ts, amounts });
        }
        let mut last = 0;
        for _ in 0..self.length(MAX_WAREHOUSES)? {
            let map = self.small()?;
            // From the smallest map id up, as the characters.
            if map <= last {
                return None;
            }
            last = map;
            character.warehouses.insert(map, self.warehouse()?);
        }
        Some(character)
    }

    fn worn(&mut self) -> Option<Worn> {
        let ts = self.number()?;
        let there: [bool; WORN_PLACES] = self.flags()?;
        let mut pieces = [None; WORN_PLACES];
        for (piece, there) in pieces.iter_mut().zip(there) {
            if there {
                let item = self.item()?;
                let effect = self.number()?;
                *piece = Some(Piece { item, effect });
            }
        }
        Some(Worn { ts, pieces })
    }

    fn treasure_bank(&mut self) -> Option<TreasureBank> {
        let ts = self.number()?;
        let [meteors, dragonballs] = self.flags()?;
        if !meteors && !dragonballs {
            // A bank is there because a count was said.
            return None;
        }
        let mut count = |there: bool| match there {
            true => self.amount().map(Some),
            false => Some(None),
        };
        Some(TreasureBank {
            ts,
            meteors: count(meteors)?,
            dragonballs: count(dragonballs)?,
        })
    }

    fn warehouse(&mut self) -> Option<Warehouse> {
        let ts = self.number()?;
        let listed = self.number()?;
        let capacity = match self.number()?.checked_sub(1) {
            Some(most) => Some(most.try_into().ok()?),
            None => None,
        };
        Some(Warehouse {
            ts,
            capacity,
            listed,
            items: self.items(MAX_WAREHOUSE_ITEMS)?,
        })
    }

    fn amount(&mut self) -> Option<Amount> {
        let ts = self.number()?;
        let amount = self.number()?;
        Some(Amount { amount, ts })
    }

    fn items(&mut self, most: usize) -> Option<Vec<Item>> {
        let length = self.length(most)?;
        (0..length).map(|_| self.item()).collect()
    }

    fn item(&mut self) -> Option<Item> {
        Some(Item {
            uid: self.number()?,
            kind: self.number()?,
            plus: self.number()?,
            dura: self.number()?,
            max_dura: self.number()?,
            socket1: self.number()?,
            socket2: self.number()?,
            enchant: self.number()?,
            legendary: self.number()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::{Event, ItemRec};
    use crate::textout::tests::{check_shape, enter, record, two_characters, who, ALPHA, T};

    /// A file with these bytes between the version and the checksum.
    fn file(body: &[u8]) -> Vec<u8> {
        sealed([&MAGIC[..], &[VERSION], body].concat())
    }

    fn sealed(mut bytes: Vec<u8>) -> Vec<u8> {
        let check = crc32(&bytes);
        bytes.extend_from_slice(&check.to_le_bytes());
        bytes
    }

    /// Reads a file that must be good, and holds that it is written the same
    /// way again.
    fn good(bytes: &[u8]) -> Book {
        let book = from_bytes(bytes).expect("a good file");
        assert_eq!(to_bytes(&book), bytes);
        book
    }

    /// A character with the id 5, the name "A", level 1, seen at 9, then
    /// `rest`: the flags, the sections and the warehouses.
    fn one(rest: &[u8]) -> Vec<u8> {
        file(&[&[1, 5, 1, b'A', 1, 9], rest].concat())
    }

    #[test]
    fn the_checksum_is_the_common_one() {
        // The published check value of CRC-32.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn a_book_comes_back_whole() {
        let empty = good(&to_bytes(&Book::new()));
        assert_eq!(empty, Book::new());
        assert_eq!(to_bytes(&Book::new()).len(), 14);

        let book = two_characters();
        let again = good(&to_bytes(&book));
        assert_eq!(again.characters_json(), book.characters_json());
        // The text gives an unknown capacity as 0. The file knows better.
        let alpha = again.character(ALPHA).expect("Alpha was in the book");
        let capacity = |map| alpha.warehouse(map).map(|kept| kept.capacity);
        assert_eq!(
            (capacity(1002), capacity(1020)),
            (Some(None), Some(Some(60)))
        );
    }

    #[test]
    fn what_a_restart_ends_is_not_written() {
        let mut book = two_characters();
        let plain = to_bytes(&book);
        // The skip list, a waiting first look, the open warehouse, the
        // bank's menu, an item that left the bag and a word on the silver.
        book.skip(77);
        book.look(&who(88, "Charlie"), T + 20);
        let events = [
            Event::BankMenu,
            Event::BagItemGone { uid: 31 },
            Event::BagItemGone { uid: 32 },
            Event::Silver { amount: 0 },
        ];
        assert!(!book.feed(ALPHA, &events, T + 20, None, false));
        assert_eq!(to_bytes(&book), plain);

        let mut again = good(&plain);
        assert_eq!((again.rev(), again.skipped().count()), (0, 0));
        assert!(!again.look(&who(88, "Charlie"), T + 21));
        let mut emptied = who(ALPHA, "Alpha");
        emptied.bag = Some(Vec::new());
        emptied.silver = Some(0);
        assert!(!again.look(&emptied, T + 21));
        let which = crate::kinds::Treasure::Meteors;
        let count = Event::BankCount { which, total: 5 };
        assert!(!again.feed(ALPHA, &[count], T + 21, None, false));
    }

    #[test]
    fn a_small_file_byte_by_byte() {
        // The form itself: silver, and an empty warehouse on map 3 with no
        // known capacity.
        let bytes = one(&[0b100, 200, 1, 7, 1, 3, 4, 4, 0, 0]);
        let book = good(&bytes);
        let character = book.character(5).expect("it is there");
        assert_eq!((character.name(), character.level()), ("A", 1));
        assert_eq!(character.silver(), Some(Amount { amount: 7, ts: 200 }));
        let kept = character.warehouse(3).expect("a warehouse");
        assert_eq!((kept.ts, kept.capacity, kept.items.len()), (4, None, 0));
    }

    #[test]
    fn what_no_book_holds_is_refused() {
        good(&one(&[0, 0]));
        let long = |length: usize| {
            let name = "a".repeat(length);
            let head = [1, 5, length as u8];
            file(&[&head, name.as_bytes(), &[1, 9, 0, 0]].concat())
        };
        good(&long(32));
        let too_many = |most: usize, one: &[u8]| {
            // A list with one more than it can have.
            let mut out = Writer(Vec::new());
            out.length(most + 1);
            for _ in 0..=most {
                out.0.extend_from_slice(one);
            }
            out.0
        };
        let bag = [&[0b10, 1], &too_many(MAX_BAG, &[1; 9])[..], &[0]].concat();
        let stored = [
            &[0, 1, 3, 4, 4, 0],
            &too_many(MAX_WAREHOUSE_ITEMS, &[1; 9])[..],
        ]
        .concat();
        let maps: Vec<u8> = (1..=17).flat_map(|map| [map, 4, 4, 0, 0]).collect();
        let crowd: Vec<u8> = (1..=65)
            .flat_map(|uid| [uid, 1, b'A', 1, 9, 0, 0])
            .collect();
        let bad: Vec<(&str, Vec<u8>)> = vec![
            ("nothing", Vec::new()),
            ("no checksum", MAGIC.to_vec()),
            ("no characters at all", file(&[])),
            ("bytes left over", one(&[0, 0, 0])),
            ("bytes left over in an empty book", file(&[0, 0])),
            ("a character missing", file(&[1])),
            ("65 characters", file(&[&[65], &crowd[..]].concat())),
            ("the same id twice", {
                let same = [5, 1, b'A', 1, 9, 0, 0];
                file(&[&[2], &same[..], &same[..]].concat())
            }),
            ("the id 0", file(&[1, 0, 1, b'A', 1, 9, 0, 0])),
            ("level 0", file(&[1, 5, 1, b'A', 0, 9, 0, 0])),
            (
                "a level above 32 bits",
                file(&[1, 5, 1, b'A', 0x80, 0x80, 0x80, 0x80, 0x10, 9, 0, 0]),
            ),
            ("no name", file(&[1, 5, 0, 1, 9, 0, 0])),
            ("a name of 33", long(33)),
            (
                "a name with a control character",
                file(&[1, 5, 1, 7, 1, 9, 0, 0]),
            ),
            ("a name that is no text", file(&[1, 5, 1, 0xFF, 1, 9, 0, 0])),
            (
                "a name beyond the end",
                file(&[1, 5, 100, b'A', 1, 9, 0, 0]),
            ),
            ("an unknown section", one(&[0b100_0000, 0])),
            ("a section beyond the end", one(&[0b100, 1])),
            ("65 items in the bag", one(&bag)),
            ("201 items in a warehouse", one(&stored)),
            ("17 warehouses", one(&[&[0, 17], &maps[..]].concat())),
            ("a warehouse on map 0", one(&[0, 1, 0, 4, 4, 0, 0])),
            (
                "maps out of order",
                one(&[0, 2, 3, 4, 4, 0, 0, 2, 4, 4, 0, 0]),
            ),
            (
                "a capacity above 32 bits",
                one(&[0, 1, 3, 4, 4, 0x81, 0x80, 0x80, 0x80, 0x10, 0]),
            ),
            ("a bank without a count", one(&[0b1_0000, 1, 0, 0])),
            ("a third count", one(&[0b1_0000, 1, 0b101, 1, 1, 0])),
            ("a number written too long", one(&[0b100, 0x81, 0, 7, 0])),
            (
                "a number of 2^53",
                one(&[0b100, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x10, 7, 0]),
            ),
            (
                "a number of nine bytes",
                one(&[
                    0b100, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 1, 7, 0,
                ]),
            ),
        ];
        for (what, bytes) in bad {
            assert_eq!(from_bytes(&bytes), None, "{what}");
        }
        // The largest number itself.
        let mut largest = Writer(vec![0b100]);
        largest.number(MAX_NUMBER);
        largest.0.extend_from_slice(&[7, 0]);
        assert_eq!(largest.0.len(), 1 + NUMBER + 2);
        good(&one(&largest.0));
    }

    #[test]
    fn another_file_or_version_is_refused() {
        let bytes = to_bytes(&two_characters());
        let body = &bytes[..bytes.len() - 4];
        good(&sealed(body.to_vec()));
        for (place, byte) in [(0, b'X'), (7, b'K'), (8, 0), (8, 2)] {
            let mut other = body.to_vec();
            other[place] = byte;
            assert_eq!(from_bytes(&sealed(other)), None, "{place} {byte}");
        }
        // Every shorter file, and one with a byte more.
        for length in 0..bytes.len() {
            assert_eq!(from_bytes(&bytes[..length]), None, "{length}");
        }
        assert_eq!(from_bytes(&[&bytes[..], &[0]].concat()), None);
    }

    #[test]
    fn every_flipped_byte_is_noticed() {
        let bytes = to_bytes(&two_characters());
        assert!(bytes.len() < 600);
        for place in 0..bytes.len() {
            for flip in [0x01, 0x80, 0xFF] {
                let mut damaged = bytes.clone();
                damaged[place] ^= flip;
                assert_eq!(from_bytes(&damaged), None, "{place}");
                // With a checksum that fits, the reader itself must cope.
                damaged.truncate(bytes.len() - 4);
                let damaged = sealed(damaged);
                if from_bytes(&damaged).is_some() {
                    good(&damaged);
                }
            }
        }
    }

    /// A small generator of test input (xorshift).
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, bound: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 11) % bound as u64) as usize
        }

        fn byte(&mut self) -> u8 {
            // Small numbers are lengths and flags more often.
            let bound = [6, 256][self.below(2)];
            self.below(bound) as u8
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic() {
        let mut dice = Dice(53_532_071);
        for _ in 0..5_000 {
            let length = dice.below(200);
            let bytes: Vec<u8> = (0..length).map(|_| dice.byte()).collect();
            assert_eq!(from_bytes(&bytes), None);
            // The same bytes as the inside of a file.
            let inside = file(&bytes);
            if from_bytes(&inside).is_some() {
                good(&inside);
            }
        }
    }

    #[test]
    fn damaged_files_never_panic() {
        let bytes = to_bytes(&two_characters());
        let mut dice = Dice(91_400_233);
        let mut read = 0;
        for _ in 0..5_000 {
            let mut damaged = bytes[..bytes.len() - 4].to_vec();
            for _ in 0..=dice.below(3) {
                let place = dice.below(damaged.len());
                match dice.below(4) {
                    0 => damaged.truncate(place.max(1)),
                    1 => damaged.insert(place, dice.byte()),
                    2 => {
                        damaged.remove(place);
                        damaged.push(0);
                    }
                    _ => damaged[place] = dice.byte(),
                }
            }
            let untouched = damaged == bytes[..bytes.len() - 4];
            let mut unsealed = damaged.clone();
            unsealed.extend_from_slice(&bytes[bytes.len() - 4..]);
            assert_eq!(from_bytes(&unsealed).is_some(), untouched);
            let damaged = sealed(damaged);
            if from_bytes(&damaged).is_some() {
                check_shape(&good(&damaged).characters_json());
                read += 1;
            }
        }
        // Many damaged numbers are still numbers.
        assert!((100..4_900).contains(&read), "{read}");
    }

    /// A book with every place taken: 64 characters, and for each of them
    /// this many warehouses with this many items.
    fn full_book(warehouses: u32, items: usize, item: ItemRec, name: &str) -> Book {
        let mut book = Book::new();
        for number in 0..64 {
            let uid = MAX_NUMBER - number;
            let mut seen = who(uid, name);
            seen.level = u32::MAX;
            seen.silver = Some(MAX_NUMBER);
            seen.bag = Some(vec![item; MAX_BAG]);
            seen.worn = Some([Some(item); WORN_PLACES]);
            enter(&mut book, &seen, MAX_NUMBER);
            let mut events = vec![
                Event::WarehouseGold { amount: MAX_NUMBER },
                Event::ComposeBank {
                    amounts: COMPOSE_CATEGORIES.map(|one| (one, MAX_NUMBER)).to_vec(),
                },
            ];
            use crate::kinds::Treasure::{DragonBalls, Meteors};
            for which in [Meteors, DragonBalls] {
                let total = MAX_NUMBER;
                events.push(Event::BankSaid { which, total });
            }
            assert!(book.feed(uid, &events, MAX_NUMBER, None, false));
            for number in 0..warehouses {
                let list = Event::WarehouseListed {
                    capacity: Some(u32::MAX),
                    items: vec![item; items],
                };
                assert!(book.feed(uid, &[list], MAX_NUMBER, Some(u32::MAX - number), false));
            }
        }
        book
    }

    #[test]
    fn the_largest_files() {
        // A game's numbers: an id of ten digits, a type of seven.
        let usual = ItemRec {
            uid: 4_000_000_000,
            kind: 1_200_000,
            socket1: 255,
            socket2: 255,
            enchant: 255,
            ..record(1)
        };
        let bytes = to_bytes(&full_book(5, 60, usual, "Charlie"));
        assert!(bytes.len() < 1024 * 1024, "{}", bytes.len());
        good(&bytes);

        // The largest number in every place, and the longest name.
        let largest = ItemRec {
            uid: MAX_NUMBER,
            kind: MAX_NUMBER,
            plus: MAX_NUMBER,
            dura: MAX_NUMBER,
            max_dura: MAX_NUMBER,
            socket1: MAX_NUMBER,
            socket2: MAX_NUMBER,
            enchant: MAX_NUMBER,
            legendary: MAX_NUMBER,
            effect: MAX_NUMBER,
        };
        let name = "\u{1F600}".repeat(MAX_NAME);
        let bytes = to_bytes(&full_book(16, 200, largest, &name));
        assert!(bytes.len() <= MAX_FILE, "{}", bytes.len());
        assert!(bytes.len() > MAX_FILE / 10 * 9, "{}", bytes.len());
        const { assert!(MAX_FILE < 2 * 1024 * 1024) };
        good(&bytes);
        assert_eq!(from_bytes(&vec![0; MAX_FILE + 1]), None);
    }
}
