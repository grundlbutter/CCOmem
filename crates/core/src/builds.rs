//! The numbers per game build: where, in the memory of a running game client,
//! the own character's record lies, and where each thing CCOmem reads lies in
//! that record.
//!
//! The game is updated from time to time. Each update is a new build, and a
//! build may keep the same things at other places. This file holds those
//! places for every build CCOmem knows, in one table. Next to it is what tells
//! the build of a client: the header of its program image ([`image_header`]).
//!
//! On a build that is not in the table, CCOmem reads no record and does not
//! guess. There is no "nearest build".
//!
//! The table holds three kinds of number:
//!
//! - **Image offsets.** The game's program file, as Windows loads it, is the
//!   program image. It starts at [`IMAGE_BASE`]. An image offset counts bytes
//!   from there.
//! - **Record offsets.** A record is a block of the game's memory that
//!   describes one thing: the own character, or one item. A record offset
//!   counts bytes from the record's first byte.
//! - **Sizes**, in bytes. A number is stored low byte first.

use crate::hero::Located;
use crate::source::{number_at, Cost, Source};

/// Rises whenever the table changes. A site is told this number with every
/// batch, so it knows which table the batch was read with.
pub const SERIAL: u64 = 2;

/// The most bytes of a record that are ever looked at, counted from its first
/// byte. A field that ends past this is not read, whatever the table says.
pub const RECORD_SPAN: u32 = 0x2000;

/// The same for the record of an item.
pub const ITEM_SPAN: u32 = 0x100;

/// Where the game's program image starts in the game's memory. The same on
/// every build so far.
pub const IMAGE_BASE: u64 = 0x1_4000_0000;

/// The eight places a character wears a piece at, in the order every list of
/// worn pieces uses.
pub const WORN_PLACES: [&str; 8] = [
    "head",
    "necklace",
    "armor",
    "right hand",
    "left hand",
    "ring",
    "bottle",
    "boots",
];

/// How far a place in the table is trusted on its build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    /// Seen to agree with the game at least twice on this build while the
    /// value changed: with what the game showed on screen, or with a message
    /// the game had received.
    Checked,
    /// Less sure than that. It agreed with the game once on this build, or
    /// its place follows from fields around it that did.
    Likely,
    /// Not measured on this build. The place was worked out, for example
    /// from where the field lies on other builds. CCOmem never reads a field
    /// with this grade.
    Guess,
}

/// One thing to read from a record: where it starts, how long it is, and how
/// far that place is trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    /// Bytes from the record's first byte.
    pub offset: u32,
    /// Length in bytes.
    pub size: u32,
    /// How far the place is trusted on this build.
    pub grade: Grade,
}

impl Field {
    /// Where to read this field: its offset in the record and its length.
    /// `None` for a guess, so that a guessed place is never read, and for a
    /// field that ends past [`RECORD_SPAN`].
    pub fn span(&self) -> Option<(u64, usize)> {
        if !self.ends_within(RECORD_SPAN) {
            return None;
        }
        match self.grade {
            Grade::Checked | Grade::Likely => Some((u64::from(self.offset), self.size as usize)),
            Grade::Guess => None,
        }
    }

    /// Whether the field ends within the first `most` bytes of its record.
    pub fn ends_within(&self, most: u32) -> bool {
        self.offset
            .checked_add(self.size)
            .is_some_and(|end| end <= most)
    }
}

/// The fields CCOmem reads from the own character's record. Each has the
/// name the protocol gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharacterFields {
    /// The character's id, a number.
    pub uid: Field,
    /// The character's name: text, one byte per letter. A name shorter than
    /// the field ends with a zero byte.
    pub name: Field,
    /// The character's level, a number.
    pub level: Field,
    /// The silver the character carries, a number.
    pub silver: Field,
}

/// The bag, as the own character's record describes it. The record does not
/// hold the items themselves. It holds four numbers that lead to them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BagFields {
    /// The address of a list. Each entry of the list is an address of eight
    /// bytes, and at that address lies the address of one item's record.
    pub list: Field,
    /// How many entries the list has.
    pub list_len: Field,
    /// Which entry leads to the first item. The other items follow in order;
    /// after the list's last entry comes its first entry again.
    pub first: Field,
    /// How many items are in the bag.
    pub count: Field,
}

/// The fields CCOmem reads from the record of one item, in the bag or worn.
/// A field the protocol names has the protocol's name here. The one exception
/// is `type_id`, because `type` is a word of the Rust language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemFields {
    /// What tells an item's record: its first eight bytes hold the address
    /// `IMAGE_BASE + tell`. Memory that starts with anything else is not an
    /// item.
    pub tell: u32,
    /// The item's own id, a number. No two items have the same.
    pub uid: Field,
    /// Which kind of thing the item is, a number: the protocol's `type`.
    pub type_id: Field,
    /// The item's plus, a number: what the game shows as +1, +2 and so on.
    pub plus: Field,
    /// The item's durability, a number.
    pub dura: Field,
    /// The highest durability the item can have.
    pub max_dura: Field,
    /// The first socket: 0 for no socket, 255 for an empty one, else a number
    /// for the gem set in it.
    pub socket1: Field,
    /// The second socket, read like the first.
    pub socket2: Field,
    /// The item's enchantment, a number.
    pub enchant: Field,
    /// One byte that is 1 on a legendary piece.
    pub legendary_mark: Field,
    /// Which legendary piece it is, a number. It means something only where
    /// `legendary_mark` holds 1.
    pub legendary: Field,
    /// The effect a piece has, a number. CCOmem reports it for worn pieces.
    pub effect: Field,
}

/// The map the own character stands on. The game keeps it in one object of
/// its program image. That object is always there, also while no map is
/// loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapFields {
    /// Image offset of the object's first byte.
    pub object: u32,
    /// What tells the object: its first eight bytes hold the address
    /// `IMAGE_BASE + tell`.
    pub tell: u32,
    /// The id of the map, a number, counted from the object's first byte.
    /// 0 while no map is loaded.
    pub id: Field,
}

/// Everything the table knows about one build of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Build {
    /// The game's own number for this build, as text.
    pub name: &'static str,
    /// The time stamp and the size of image in the header of the build's
    /// program file. `None` where nobody has measured them: such a build is
    /// never taken for known in the ordinary way ([`known`]).
    pub image: Option<(u32, u32)>,
    /// What tells this build: the first eight bytes of the own character's
    /// record hold an address in the program image, `IMAGE_BASE + tell`.
    pub tell: u32,
    /// Image offset of eight bytes that lead to the own character's record:
    /// they hold the address of a place that holds the record's address.
    pub root: u32,
    /// Record offsets at which the own character's record holds its own
    /// address. Memory that does not hold its own address at the first of
    /// them is not that record. Never empty: without one, a build could not
    /// be used.
    pub self_ptrs: &'static [u32],
    /// The character's id, name, level and silver.
    pub character: CharacterFields,
    /// The map the character stands on.
    pub map: MapFields,
    /// The bag. `None` where it is not known on this build: it is not read.
    pub bag: Option<BagFields>,
    /// An item's record. `None` where it is not known on this build: then
    /// neither the bag nor the worn pieces are read.
    pub item: Option<ItemFields>,
    /// The worn pieces: one field for each of [`WORN_PLACES`], in that order.
    /// Each holds the address of the record of the item worn there, or 0 for
    /// nothing. `None` where they are not known on this build.
    pub worn: Option<[Field; 8]>,
}

const fn checked(offset: u32, size: u32) -> Field {
    Field {
        offset,
        size,
        grade: Grade::Checked,
    }
}

const fn likely(offset: u32, size: u32) -> Field {
    Field {
        offset,
        size,
        grade: Grade::Likely,
    }
}

/// The map object at `object`, with the map's id `id` bytes into it.
const fn map(object: u32, tell: u32, id: u32) -> MapFields {
    MapFields {
        object,
        tell,
        id: likely(id, 4),
    }
}

/// The bag's four numbers lie side by side from `at`, eight bytes each.
const fn bag(at: u32) -> Option<BagFields> {
    Some(BagFields {
        list: likely(at, 8),
        list_len: likely(at + 8, 8),
        first: likely(at + 16, 8),
        count: likely(at + 24, 8),
    })
}

/// An item's record, its fields in the order they lie in it. They have kept
/// their places from build to build so far; only what tells the record
/// differs.
const fn item(tell: u32) -> Option<ItemFields> {
    Some(ItemFields {
        tell,
        uid: likely(0x08, 4),
        type_id: likely(0x10, 4),
        dura: likely(0x62, 2),
        max_dura: likely(0x64, 2),
        socket1: likely(0x67, 1),
        socket2: likely(0x68, 1),
        effect: likely(0x69, 1),
        plus: likely(0x6B, 1),
        enchant: likely(0xBC, 4),
        legendary_mark: likely(0xE0, 1),
        legendary: likely(0xE4, 4),
    })
}

/// The eight worn places lie from `at`, one every 16 bytes. Each is an
/// address of eight bytes.
const fn worn(at: u32, grade: Grade) -> Option<[Field; 8]> {
    const fn address(offset: u32, grade: Grade) -> Field {
        Field {
            offset,
            size: 8,
            grade,
        }
    }
    Some([
        address(at, grade),
        address(at + 16, grade),
        address(at + 32, grade),
        address(at + 48, grade),
        address(at + 64, grade),
        address(at + 80, grade),
        address(at + 96, grade),
        address(at + 112, grade),
    ])
}

/// The table, newest build first.
///
/// A field graded [`Grade::Guess`] is never read. That leaves unread:
///
/// - on build 1086, the eight worn places. Where they lie was worked out
///   from the builds after it and never measured on 1086 itself.
///
/// No other field of any build is a guess.
///
/// Build 1083 has no numbers at all for the bag, for an item's record and
/// for the worn places. On that build only the character's id, name, level
/// and silver are read.
static BUILDS: [Build; 8] = [
    Build {
        name: "1108",
        image: Some((0x6B28_BC6D, 0x28C_C000)),
        tell: 0x9BCB08,
        root: 0xCA3C28,
        self_ptrs: &[0x08, 0xB30],
        character: CharacterFields {
            uid: checked(0xB0, 4),
            name: checked(0xDC, 32),
            level: likely(0x7E8, 4),
            silver: likely(0xBC0, 4),
        },
        map: map(0xC9F3D0, 0x9BE668, 0x250),
        bag: bag(0xCB8),
        item: item(0x9BD520),
        worn: worn(0xD18, Grade::Likely),
    },
    Build {
        name: "1106",
        image: None,
        tell: 0x9BBAF8,
        root: 0xCA2F68,
        self_ptrs: &[0x08, 0xB30],
        character: CharacterFields {
            uid: checked(0xB0, 4),
            name: checked(0xDC, 32),
            level: likely(0x7E8, 4),
            silver: likely(0xBC0, 4),
        },
        map: map(0xC9E7D0, 0x9BD6B8, 0x250),
        bag: bag(0xCB8),
        item: item(0x9BC530),
        worn: worn(0xD18, Grade::Likely),
    },
    Build {
        name: "1105",
        image: None,
        tell: 0x9A9338,
        root: 0xC82528,
        self_ptrs: &[0x08, 0xB30],
        character: CharacterFields {
            uid: checked(0xB0, 4),
            name: checked(0xDC, 32),
            level: likely(0x7E8, 4),
            silver: likely(0xBE8, 4),
        },
        map: map(0xC7DD90, 0x9AAE98, 0x250),
        bag: bag(0xCE0),
        item: item(0x9A9D50),
        worn: worn(0xD40, Grade::Likely),
    },
    Build {
        name: "1103",
        image: None,
        tell: 0x98F728,
        root: 0xC65DE8,
        self_ptrs: &[0x08, 0xB30],
        character: CharacterFields {
            uid: checked(0xB0, 4),
            name: checked(0xDC, 32),
            level: likely(0x7E8, 4),
            silver: likely(0xBE0, 4),
        },
        map: map(0xC616D0, 0x9912E8, 0x250),
        bag: bag(0xCD8),
        item: item(0x990160),
        worn: worn(0xD38, Grade::Likely),
    },
    Build {
        name: "1101",
        image: None,
        tell: 0x98F568,
        root: 0xC65718,
        self_ptrs: &[0x08, 0xB30],
        character: CharacterFields {
            uid: checked(0xB0, 4),
            name: checked(0xDC, 32),
            level: likely(0x7E8, 4),
            silver: likely(0xC08, 4),
        },
        map: map(0xC61010, 0x991068, 0x250),
        bag: bag(0xD00),
        item: item(0x98FF30),
        worn: worn(0xD60, Grade::Likely),
    },
    Build {
        name: "1098",
        image: None,
        tell: 0x9672B8,
        root: 0xC0F9D8,
        self_ptrs: &[0x08, 0xB30],
        character: CharacterFields {
            uid: checked(0xB0, 4),
            name: checked(0xDC, 32),
            level: likely(0x7E8, 4),
            silver: checked(0xBE8, 4),
        },
        map: map(0xC0B310, 0x968D48, 0x230),
        bag: bag(0xCE0),
        item: item(0x967C08),
        worn: worn(0xD40, Grade::Likely),
    },
    Build {
        name: "1086",
        image: None,
        tell: 0x6776D8,
        root: 0x74FFB0,
        self_ptrs: &[0x08, 0x270, 0x9F8],
        character: CharacterFields {
            uid: checked(0x68, 4),
            name: checked(0x94, 32),
            level: checked(0x6F8, 4),
            silver: likely(0xA90, 4),
        },
        map: map(0x74CC10, 0x675360, 0x200),
        bag: bag(0xB88),
        item: item(0x677978),
        worn: worn(0xBE8, Grade::Guess),
    },
    Build {
        name: "1083",
        image: None,
        tell: 0x61BD18,
        root: 0x6F2770,
        self_ptrs: &[0x08, 0x270, 0x9F8],
        character: CharacterFields {
            uid: checked(0x68, 4),
            name: checked(0x94, 32),
            level: checked(0x6F8, 4),
            silver: likely(0xAD0, 4),
        },
        map: map(0x6EF3D0, 0x619998, 0x200),
        bag: None,
        item: None,
        worn: None,
    },
];

/// Every build in the table, newest first.
pub fn all() -> &'static [Build] {
    &BUILDS
}

/// The build that `tell` tells: the one whose own character's record starts
/// with the address `IMAGE_BASE + tell`. `None` for every other number: an
/// unknown build gets no numbers, not those of a build near it.
pub fn by_tell(tell: u64) -> Option<&'static Build> {
    BUILDS.iter().find(|build| u64::from(build.tell) == tell)
}

/// The build whose program file has this time stamp and this size of image.
/// `None` when the table has no such line. A build whose numbers nobody has
/// measured is never found.
pub fn by_image(header: (u32, u32)) -> Option<&'static Build> {
    BUILDS.iter().find(|build| build.image == Some(header))
}

/// Which game clients are taken for known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// The real game: the program file's header and the record must both
    /// match one line of the table.
    Ordinary,
    /// A stand-in game that a test started. Its program file is not the
    /// game's, so its header is not asked for. The record must match.
    StandIn,
}

/// Whether the build of a client is known. `located` is its record: that it
/// starts as a record of its build does was checked when it was found.
/// `header` is what [`image_header`] read.
pub fn known(located: &Located, header: Option<(u32, u32)>, way: Way) -> bool {
    match way {
        Way::Ordinary => header.is_some() && located.build.image == header,
        Way::StandIn => true,
    }
}

/// The most [`image_header`] asks of a source: four numbers of four bytes.
pub const IMAGE_HEADER_MOST: Cost = Cost {
    reads: 4,
    bytes: 16,
};

/// Where a program image holds the place of its header proper.
const HEADER_PLACE: u64 = 0x3C;

/// The header proper starts below this. Every program's does.
const HEADER_BELOW: u32 = 0x1000;

/// What [`image_header`] gives for an image that has no header proper. No
/// build of the table has these numbers.
pub const NO_HEADER: (u32, u32) = (0, 0);

/// The four bytes that the header proper starts with.
const SIGNATURE: u32 = u32::from_le_bytes(*b"PE\0\0");

/// The time stamp and the size of image that a client's program image has in
/// its header. The two together tell one build of the game from another.
///
/// Each number is read alone: where the header proper starts, its signature,
/// then the two. `None` when one could not be read. [`NO_HEADER`] when the
/// header would start at 0x1000 or later, or when it has another signature:
/// then it was read, and it is no game's.
pub fn image_header(source: &dyn Source) -> Option<(u32, u32)> {
    let number = |at: u64| {
        let bytes = source.read(source.image_base().checked_add(at)?, 4)?;
        u32::try_from(number_at(&bytes, 0, 4)?).ok()
    };
    let start = number(HEADER_PLACE)?;
    if start >= HEADER_BELOW {
        return Some(NO_HEADER);
    }
    let start = u64::from(start);
    if number(start)? != SIGNATURE {
        return Some(NO_HEADER);
    }
    Some((number(start + 0x08)?, number(start + 0x50)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::testkit::{FakeSource, World};
    use std::collections::BTreeSet;

    /// No field of a record may start or end past this many bytes into it.
    const RECORD_LIMIT: u32 = RECORD_SPAN;
    /// The only sizes a field may have: a number of 1, 2, 4 or 8 bytes, or
    /// the 32 bytes of a name.
    const SIZES: [u32; 5] = [1, 2, 4, 8, 32];
    /// Every image offset lies below this.
    const IMAGE_LIMIT: u32 = 0x400_0000;

    /// The table, which must hold something for any test to mean anything.
    fn table() -> &'static [Build] {
        let table = all();
        assert!(!table.is_empty(), "the table holds no build");
        table
    }

    /// Every field of the own character's record on this build, each with a
    /// label. The patterns name every member, so a member added to the table
    /// and forgotten here does not compile.
    fn character_record(build: &Build) -> Vec<(String, Field)> {
        let CharacterFields {
            uid,
            name,
            level,
            silver,
        } = build.character;
        let mut out = vec![
            ("uid".to_string(), uid),
            ("name".to_string(), name),
            ("level".to_string(), level),
            ("silver".to_string(), silver),
        ];
        if let Some(BagFields {
            list,
            list_len,
            first,
            count,
        }) = build.bag
        {
            out.push(("bag.list".to_string(), list));
            out.push(("bag.list_len".to_string(), list_len));
            out.push(("bag.first".to_string(), first));
            out.push(("bag.count".to_string(), count));
        }
        if let Some(worn) = build.worn {
            for (place, field) in WORN_PLACES.iter().zip(worn) {
                out.push((format!("worn.{place}"), field));
            }
        }
        out
    }

    /// Every field of an item's record on this build, each with a label.
    fn item_record(build: &Build) -> Vec<(String, Field)> {
        let Some(ItemFields {
            tell: _,
            uid,
            type_id,
            plus,
            dura,
            max_dura,
            socket1,
            socket2,
            enchant,
            legendary_mark,
            legendary,
            effect,
        }) = build.item
        else {
            return Vec::new();
        };
        [
            ("item.uid", uid),
            ("item.type_id", type_id),
            ("item.plus", plus),
            ("item.dura", dura),
            ("item.max_dura", max_dura),
            ("item.socket1", socket1),
            ("item.socket2", socket2),
            ("item.enchant", enchant),
            ("item.legendary_mark", legendary_mark),
            ("item.legendary", legendary),
            ("item.effect", effect),
        ]
        .into_iter()
        .map(|(label, field)| (label.to_string(), field))
        .collect()
    }

    /// Every field of both records on this build.
    fn fields(build: &Build) -> Vec<(String, Field)> {
        let mut out = character_record(build);
        out.push(("map.id".to_string(), build.map.id));
        out.extend(item_record(build));
        out
    }

    /// A small generator of arbitrary numbers, so the tests need no other
    /// crate. The same seed gives the same numbers on every run.
    struct Arbitrary(u64);

    impl Arbitrary {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    /// Takes in numbers and text one after the other and mixes them into one
    /// number (64-bit FNV-1a).
    struct Print(u64);

    impl Print {
        fn bytes(&mut self, bytes: &[u8]) {
            for byte in bytes {
                self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01B3);
            }
        }

        fn number(&mut self, number: u64) {
            self.bytes(&number.to_le_bytes());
        }

        fn text(&mut self, text: &str) {
            self.number(text.len() as u64);
            self.bytes(text.as_bytes());
        }
    }

    /// A fingerprint of the whole table: every number, name and grade in a
    /// fixed order. A table that differs anywhere has, for every practical
    /// purpose, another fingerprint.
    fn fingerprint() -> u64 {
        let mut print = Print(0xCBF2_9CE4_8422_2325);
        print.number(IMAGE_BASE);
        for place in WORN_PLACES {
            print.text(place);
        }
        print.number(all().len() as u64);
        for build in all() {
            let Build {
                name,
                image,
                tell,
                root,
                self_ptrs,
                character: _,
                map,
                bag,
                item,
                worn,
            } = build;
            print.text(name);
            print.number(u64::from(*tell));
            print.number(u64::from(*root));
            print.number(self_ptrs.len() as u64);
            for offset in *self_ptrs {
                print.number(u64::from(*offset));
            }
            // Which parts are known, what tells an item, then every field.
            for known in [bag.is_some(), item.is_some(), worn.is_some()] {
                print.number(u64::from(known));
            }
            print.number(item.map_or(0, |item| u64::from(item.tell)));
            let (stamp, size) = image.unwrap_or_default();
            for number in [stamp, size, map.object, map.tell] {
                print.number(u64::from(number));
            }
            for (_, field) in fields(build) {
                print.number(u64::from(field.offset));
                print.number(u64::from(field.size));
                print.number(match field.grade {
                    Grade::Checked => 1,
                    Grade::Likely => 2,
                    Grade::Guess => 3,
                });
            }
        }
        print.0
    }

    /// One line for each serial the table ever had: the serial, and the
    /// table's fingerprint at that serial. A change to the table changes the
    /// fingerprint. The test below then fails until `SERIAL` is raised and a
    /// line for it is added here. Lines are only ever added.
    const SERIALS: [(u64, u64); 2] = [(1, 0xE71E_94DF_1ECA_E0A6), (2, 0x8F02_5228_A79E_739B)];

    #[test]
    fn a_header_is_read_in_four_numbers() {
        let world = World::new(&all()[0]);
        let source = world.source();
        assert_eq!(image_header(&source), Some((0x6B28_BC6D, 0x28C_C000)));
        assert_eq!(source.cost(), IMAGE_HEADER_MOST);
        let at = |offset: u64| IMAGE_BASE + offset;
        let changed = |at: u64, bytes: &[u8]| {
            let mut source = world.source();
            source.put(at, bytes);
            (image_header(&source), source.cost().reads)
        };
        // The header proper starts below 0x1000.
        let none = Some(NO_HEADER);
        assert_eq!(changed(at(0x3C), &0x1000_u32.to_le_bytes()), (none, 1));
        assert_eq!(changed(at(0x3C), &[0xFF; 4]), (none, 1));
        let mut source = world.source();
        source.put(at(0x3C), &0xFFF_u32.to_le_bytes());
        source.put(at(0xFFF), b"PE\0\0");
        source.put(at(0xFFF + 0x08), &7_u32.to_le_bytes());
        source.put(at(0xFFF + 0x50), &9_u32.to_le_bytes());
        assert_eq!(image_header(&source), Some((7, 9)));
        // Another signature.
        assert_eq!(changed(at(0x81), b"X"), (none, 2));
        // A part that cannot be read, and an image at the last address.
        for part in [0x3C, 0x80, 0x88, 0xD0] {
            let mut source = world.source();
            source.cut(at(part), 1);
            assert_eq!(image_header(&source), None);
        }
        assert_eq!(image_header(&FakeSource::new(u64::MAX)), None);
    }

    #[test]
    fn only_a_measured_build_is_found_by_image() {
        let measured: Vec<_> = table().iter().filter_map(|build| build.image).collect();
        assert_eq!(measured, [(0x6B28_BC6D, 0x28C_C000)]);
        assert_eq!(by_image(measured[0]).map(|build| build.name), Some("1108"));
        for other in [NO_HEADER, (measured[0].0, 0), (0, measured[0].1)] {
            assert_eq!(by_image(other), None);
        }
    }

    #[test]
    fn a_changed_table_needs_a_new_serial() {
        let (serial, pinned) = SERIALS[SERIALS.len() - 1];
        assert_eq!(
            fingerprint(),
            pinned,
            "the table is not the one of serial {serial}: raise SERIAL and add a line to SERIALS"
        );
        assert_eq!(SERIAL, serial, "the last line of SERIALS is not SERIAL's");
        for pair in SERIALS.windows(2) {
            assert!(pair[0].0 < pair[1].0, "serials only rise");
        }
        let prints: BTreeSet<u64> = SERIALS.iter().map(|line| line.1).collect();
        assert_eq!(prints.len(), SERIALS.len(), "two serials, one table");
    }

    #[test]
    fn builds_are_listed_newest_first() {
        let numbers: Vec<u32> = table()
            .iter()
            .map(|build| build.name.parse().expect("a build's name is its number"))
            .collect();
        for pair in numbers.windows(2) {
            assert!(
                pair[0] > pair[1],
                "{} is listed before {}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn names_are_unique_and_are_numbers() {
        let mut seen = BTreeSet::new();
        for build in table() {
            assert!(!build.name.is_empty());
            assert!(build.name.bytes().all(|byte| byte.is_ascii_digit()));
            assert!(seen.insert(build.name), "two builds named {}", build.name);
        }
    }

    #[test]
    fn no_two_records_are_told_the_same_way() {
        // The own character's record and an item's record are told by the
        // same kind of number, so all of those numbers must differ.
        let mut tells = BTreeSet::new();
        let mut roots = BTreeSet::new();
        for build in table() {
            assert!(tells.insert(build.tell), "build {}", build.name);
            assert!(roots.insert(build.root), "build {}", build.name);
            assert!(tells.insert(build.map.tell), "build {}'s map", build.name);
            if let Some(item) = build.item {
                assert!(tells.insert(item.tell), "build {}'s item", build.name);
            }
        }
    }

    #[test]
    fn image_offsets_lie_in_the_image() {
        for build in table() {
            let mut offsets = vec![build.tell, build.root, build.map.tell, build.map.object];
            offsets.extend(build.item.map(|item| item.tell));
            for offset in offsets {
                // The image keeps an address at a multiple of eight bytes.
                assert!(
                    offset != 0 && offset < IMAGE_LIMIT && offset % 8 == 0,
                    "build {}: {offset:#x}",
                    build.name
                );
            }
        }
    }

    #[test]
    fn each_build_has_a_self_pointer() {
        for build in table() {
            assert!(!build.self_ptrs.is_empty(), "build {}", build.name);
            let mut seen = BTreeSet::new();
            for offset in build.self_ptrs {
                // An address is eight bytes long and lies at a multiple of
                // eight. The record's first eight bytes are what tells it.
                assert!(
                    *offset >= 8 && offset % 8 == 0 && offset + 8 <= RECORD_LIMIT,
                    "build {}: {offset:#x}",
                    build.name
                );
                assert!(seen.insert(*offset), "build {}: {offset:#x}", build.name);
            }
        }
    }

    #[test]
    fn fields_lie_below_the_record_limit() {
        for build in table() {
            for (label, field) in fields(build) {
                assert!(
                    field.offset < RECORD_LIMIT && field.offset + field.size <= RECORD_LIMIT,
                    "build {}: {label} at {:#x}",
                    build.name,
                    field.offset
                );
            }
        }
    }

    #[test]
    fn sizes_come_from_a_small_set() {
        for build in table() {
            for (label, field) in fields(build) {
                assert!(
                    SIZES.contains(&field.size),
                    "build {}: {label} is {} bytes long",
                    build.name,
                    field.size
                );
                // Only a name is 32 bytes long, and every address is 8.
                let is_name = label == "name";
                let is_address = label == "bag.list" || label.starts_with("worn.");
                assert_eq!(field.size == 32, is_name, "build {}: {label}", build.name);
                assert!(
                    field.size == 8 || !is_address,
                    "build {}: {label}",
                    build.name
                );
            }
        }
    }

    #[test]
    fn the_eight_worn_places_are_distinct() {
        let mut known = 0;
        for build in table() {
            let Some(worn) = build.worn else { continue };
            known += 1;
            let starts: BTreeSet<u32> = worn.iter().map(|field| field.offset).collect();
            assert_eq!(starts.len(), 8, "build {}", build.name);
        }
        assert!(known > 0, "no build knows the worn places");
    }

    #[test]
    fn fields_of_one_record_do_not_overlap() {
        /// The first two spans that share a byte, if any do.
        fn overlap(mut spans: Vec<(u32, u32, String)>) -> Option<(String, String)> {
            spans.sort();
            spans
                .windows(2)
                .find(|pair| pair[0].0 + pair[0].1 > pair[1].0)
                .map(|pair| (pair[0].2.clone(), pair[1].2.clone()))
        }
        for build in table() {
            // The own character's record: what tells it, its own address,
            // its fields.
            let mut spans = vec![(0, 8, "tell".to_string())];
            for offset in build.self_ptrs {
                spans.push((*offset, 8, format!("self pointer {offset:#x}")));
            }
            for (label, field) in character_record(build) {
                spans.push((field.offset, field.size, label));
            }
            assert_eq!(overlap(spans), None, "build {}", build.name);
            // An item's record: what tells it, its fields.
            let mut spans = vec![(0, 8, "item.tell".to_string())];
            for (label, field) in item_record(build) {
                spans.push((field.offset, field.size, label));
            }
            assert_eq!(overlap(spans), None, "build {}", build.name);
        }
    }

    #[test]
    fn a_guess_is_never_read() {
        let field = |grade| Field {
            offset: 0x1234,
            size: 4,
            grade,
        };
        assert_eq!(field(Grade::Checked).span(), Some((0x1234, 4)));
        assert_eq!(field(Grade::Likely).span(), Some((0x1234, 4)));
        assert_eq!(field(Grade::Guess).span(), None);
    }

    #[test]
    fn only_the_named_fields_are_guesses() {
        // What the comment on the table says is left unread, and no more.
        let said: Vec<String> = WORN_PLACES
            .iter()
            .map(|place| format!("1086 worn.{place}"))
            .collect();
        let mut found = Vec::new();
        for build in table() {
            for (label, field) in fields(build) {
                assert_eq!(field.span().is_none(), field.grade == Grade::Guess);
                if field.grade == Grade::Guess {
                    found.push(format!("{} {label}", build.name));
                }
            }
        }
        assert_eq!(found, said);
    }

    #[test]
    fn one_build_lacks_bag_item_and_worn() {
        // What the comment on the table says has no numbers, and no more.
        for build in table() {
            let known = (
                build.bag.is_some(),
                build.item.is_some(),
                build.worn.is_some(),
            );
            let said = build.name != "1083";
            assert_eq!(known, (said, said, said), "build {}", build.name);
        }
        assert!(table().iter().any(|build| build.name == "1083"));
    }

    #[test]
    fn no_way_to_an_item_without_its_record() {
        // The bag and the worn places only lead to items. Without the numbers
        // of an item's record there is nothing to read at the end of the way.
        for build in table() {
            if build.bag.is_some() || build.worn.is_some() {
                assert!(build.item.is_some(), "build {}", build.name);
            }
        }
    }

    #[test]
    fn each_build_is_found_by_its_tell() {
        for build in table() {
            assert_eq!(by_tell(u64::from(build.tell)), Some(build));
        }
    }

    #[test]
    fn an_unknown_tell_finds_no_build() {
        let tells: BTreeSet<u64> = table().iter().map(|build| u64::from(build.tell)).collect();
        let check = |tell: u64| {
            assert_eq!(by_tell(tell).is_some(), tells.contains(&tell), "{tell:#x}");
        };
        for tell in [0, 1, 8, u64::from(u32::MAX), u64::MAX, IMAGE_BASE] {
            check(tell);
        }
        for build in table() {
            let tell = u64::from(build.tell);
            // Not a number near it, not the address it stands for, not the
            // same low half under another high half, not the root, not what
            // tells an item.
            for near in 1..=64 {
                check(tell + near);
                check(tell - near);
            }
            check(IMAGE_BASE + tell);
            check(tell | (1 << 32));
            check(tell | (1 << 63));
            check(u64::from(build.root));
            if let Some(item) = build.item {
                check(u64::from(item.tell));
            }
        }
        // Thousands of arbitrary numbers of every width, so that small ones,
        // where the tells lie, come as often as large ones.
        let mut arbitrary = Arbitrary(0x9E37_79B9_7F4A_7C15);
        for round in 0..20_000 {
            check(arbitrary.next() >> (round % 64));
        }
    }

    #[test]
    fn worn_places_follow_the_protocol() {
        // The protocol sits three folders above this file.
        let protocol = include_str!("../../../docs/PROTOCOL.md");
        let order = WORN_PLACES.join(", ");
        assert!(
            protocol.contains(&format!("in the order {order}")),
            "the protocol does not list the worn places as: {order}"
        );
    }
}
