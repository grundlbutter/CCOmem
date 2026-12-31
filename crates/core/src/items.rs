//! Reading the bag and the worn pieces.
//!
//! The own character's record ([`crate::hero`]) leads to the items the
//! character has with them: the ones in the bag, and the pieces worn at
//! eight places. This file reads both, one item at a time.
//!
//! **The bag.** The record holds four numbers
//! ([`crate::builds::BagFields`]): the address of a list, how many entries
//! the list has, which entry leads to the first item, and how many items the
//! bag holds. An entry holds the address of a place, and at that place lies
//! the address of one item's record. After the list's last entry comes its
//! first again.
//!
//! **The worn pieces.** The record holds eight addresses, one for each place
//! a piece is worn at. Each is the address of an item's record, or 0 where
//! nothing is worn.
//!
//! **An item.** An item's record starts with the address that tells an item
//! on this build ([`crate::builds::ItemFields`]). Memory that starts with
//! anything else is not an item. An item also has an id and a type, and
//! neither is 0.
//!
//! **What is believed.** The game goes on writing while this reads, and it
//! may give a record up at any time. So nothing is followed blindly:
//!
//! - A bag holds at most 64 items. Its list has at most 4096 entries, and
//!   never fewer entries than the bag has items. Four numbers that say
//!   otherwise are not a bag's, and nothing more is read.
//! - An address is followed only if a program can have memory there: at
//!   least 64 KiB up, below the end of a program's own memory, and a
//!   multiple of eight. Nothing is read at any other address.
//! - Each item is read twice: what tells an item, and then all its numbers.
//!   If any of it is no longer what it was, the item was changed, or its
//!   record was given to something else, while it was read. What was read may
//!   then be a mix of old and new numbers, and the item is not kept.
//! - After the last item, everything that led to the items is read a second
//!   time: for the bag the way to each item and the four numbers, for the
//!   worn pieces the eight addresses. If any of it is no longer what it was,
//!   items came, went or changed places while they were read, and none of
//!   them is kept.
//!
//! What these checks cannot see is a change that was undone again before
//! the second read: the same addresses at the same places, or the same
//! numbers in the same record.
//!
//! The bag and the worn pieces are read one after the other. A piece that is
//! put on or taken off between the two would be seen twice or not at all. So
//! a look that keeps both ends with one more read of everything that led to
//! the items of both ([`same_bag`], [`same_worn`]).
//!
//! **What comes out.** An item that could not be read does not spoil the
//! others. It is left out, and its place is named in a second list, so that
//! whoever keeps the items can keep what they knew of that place. Nothing at
//! all comes out only when what leads to the items could not be read, could
//! not be believed, or was no longer the same after the last item.
//!
//! **What is read.** Each read asks for one exact range: the bytes of one
//! number or one address, and no byte around them. A place the table grades
//! as a guess is never read. Where a build has no numbers for the bag, the
//! worn places or an item's record, or one of the numbers that a reading
//! needs is a guess, that reading reads nothing at all.
//!
//! **What it costs.** The most each function here can ask of a source is
//! written down next to it ([`READ_BAG_MOST`], [`READ_WORN_MOST`]). It does
//! not depend on what the memory holds. With the bounds of [`crate::hero`],
//! one whole look at a client (find the record, read the character, the bag
//! and the worn pieces, end the look) asks for at most 2074 reads and 8508
//! bytes.
//!
//! Nothing here can panic, whatever the memory holds.

use crate::builds::{BagFields, Field, ItemFields, ITEM_SPAN};
use crate::hero::{address_at, number, Located, END, LOWEST};
use crate::source::{Cost, Source};

/// One item, in the bag or worn. Its members are the ones section 5 of the
/// protocol gives an item, under the same names. The one exception is
/// `type_id`, the protocol's `type`, because `type` is a word of the Rust
/// language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    /// The item's own id. No two items have the same.
    pub uid: u64,
    /// Which kind of thing the item is.
    pub type_id: u64,
    /// The item's plus: what the game shows as +1, +2 and so on.
    pub plus: u64,
    /// The item's durability.
    pub dura: u64,
    /// The highest durability the item can have.
    pub max_dura: u64,
    /// The first socket: 0 for no socket, 255 for an empty one, else a number
    /// for the gem set in it.
    pub socket1: u64,
    /// The second socket, read like the first.
    pub socket2: u64,
    /// The item's enchantment.
    pub enchant: u64,
    /// Which legendary piece the item is, 0 for none.
    pub legendary: u64,
    /// The effect the piece has. It is read for worn pieces only: `None` for
    /// an item in the bag.
    pub effect: Option<u64>,
    /// The item's place in the bag, counted from 0. `None` for a worn piece.
    pub slot: Option<u64>,
}

/// The bag, as one read found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bag {
    /// The items that could be read, in the bag's order. Each has its
    /// `slot`.
    pub items: Vec<Item>,
    /// The slots whose item could not be read, lowest first. Nothing new is
    /// known of them: whoever keeps the bag keeps what they knew of each.
    pub unreadable: Vec<u64>,
}

/// The worn pieces, as one read found them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Worn {
    /// The piece worn at each of the eight places, in the order of
    /// [`crate::builds::WORN_PLACES`]. `None` where nothing is worn, and
    /// where the piece could not be read.
    pub pieces: [Option<Item>; 8],
    /// For each place: whether a piece is worn there that could not be read.
    /// Nothing new is known of such a place: whoever keeps the pieces keeps
    /// what they knew of it.
    pub unreadable: [bool; 8],
}

/// The most items a bag is believed to hold. The protocol takes no more of
/// a bag either.
pub const BAG_MOST: usize = 64;

/// The most entries the list of a bag is believed to have.
const LIST_MOST: u64 = 4096;

/// The most [`read_bag`] asks of a source on a build of the table, whatever
/// the memory holds: the bag's four numbers twice, and for each of 64 items
/// 26 reads of 96 bytes in all. It asks this much for a bag of 64 legendary
/// pieces.
pub const READ_BAG_MOST: Cost = Cost {
    reads: 1672,
    bytes: 6208,
};

/// The most [`read_worn`] asks of a source on a build of the table, whatever
/// the memory holds: the eight addresses twice, and for each of eight pieces
/// 24 reads of 66 bytes in all. It asks this much when a legendary piece is
/// worn at every place.
pub const READ_WORN_MOST: Cost = Cost {
    reads: 208,
    bytes: 656,
};

/// The most [`same_bag`] and [`same_worn`] together ask of a source: the
/// bag's four numbers, the way to each of 64 items, and the eight addresses,
/// eight bytes each.
pub(crate) const SAME_PLACES_MOST: Cost = Cost {
    reads: 140,
    bytes: 1120,
};

/// Everything that led to the items of a bag, as it was read.
pub(crate) struct BagWay {
    /// The bag's four numbers: the list's address, how many entries it has,
    /// the first entry, how many items.
    four: [u64; 4],
    /// Where the record of the item in each slot lies. `None` where the way
    /// to it could not be read or believed.
    led: Vec<Option<u64>>,
}

/// Reads the bag of the own character whose record lies at `located`.
///
/// `None` when the bag as a whole could not be read:
///
/// - the build has no numbers for the bag or for an item's record, or one of
///   those numbers is only a guess. Nothing is read then;
/// - one of the bag's four numbers could not be read;
/// - the four numbers are not a bag's: more than 64 items, a list of more
///   than 4096 entries, more items than entries, or items and no address a
///   list can have. Nothing more is read then;
/// - after the last item was read, the way to an item or one of the four
///   numbers was no longer what it was.
///
/// Otherwise the items come in the bag's order, each with its `slot`. A slot
/// whose item could not be read is left out of `items` and named in
/// `unreadable`: an address on the way to the item cannot be one or cannot
/// be read, the record is not an item's or cannot be read, the item has no
/// id or no type, or the item was changed or its record given to something
/// else while it was read.
///
/// An empty bag is `Some`, with no items.
pub fn read_bag(source: &dyn Source, located: &Located) -> Option<Bag> {
    read_bag_and_way(source, located).map(|(bag, _)| bag)
}

/// Does what [`read_bag`] says, and also gives what led to the items, for
/// [`same_bag`].
pub(crate) fn read_bag_and_way(source: &dyn Source, located: &Located) -> Option<(Bag, BagWay)> {
    let (bag, fields) = (located.build.bag.as_ref()?, located.build.item.as_ref()?);
    let four = four_of(bag);
    if !are_numbers(&four) || !are_item_numbers(&of_every_item(fields)) {
        return None;
    }
    let tell = source.image_base().checked_add(u64::from(fields.tell))?;
    let four = numbers(source, located.base, &four)?;
    let [list, list_len, _, count] = four;
    if count > BAG_MOST as u64 || list_len > LIST_MOST || count > list_len {
        return None;
    }
    if count > 0 && !possible(list) {
        return None;
    }
    let mut found = Bag {
        items: Vec::new(),
        unreadable: Vec::new(),
    };
    let mut led = Vec::new();
    for slot in 0..count {
        let at = lead(source, &four, slot);
        led.push(at);
        match at.and_then(|at| read_item(source, fields, tell, at, false)) {
            Some(item) => found.items.push(Item {
                slot: Some(slot),
                ..item
            }),
            None => found.unreadable.push(slot),
        }
    }
    let way = BagWay { four, led };
    same_bag(source, located, &way).then_some((found, way))
}

/// Whether everything that led to the items of the bag is still what it was
/// when `way` was read: the way to each item, and then the four numbers.
pub(crate) fn same_bag(source: &dyn Source, located: &Located, way: &BagWay) -> bool {
    let Some(bag) = &located.build.bag else {
        return false;
    };
    (0u64..)
        .zip(&way.led)
        .all(|(slot, at)| lead(source, &way.four, slot) == *at)
        && numbers(source, located.base, &four_of(bag)) == Some(way.four)
}

/// The places of the bag's four numbers, in the order of [`BagWay`].
fn four_of(bag: &BagFields) -> [Field; 4] {
    [bag.list, bag.list_len, bag.first, bag.count]
}

/// The address of the bag's list and how many items the bag holds. When an
/// item comes or goes, one of the two is another number. `None` when they
/// could not be read.
pub fn bag_head(source: &dyn Source, located: &Located) -> Option<[u64; 2]> {
    let bag = located.build.bag.as_ref()?;
    numbers(source, located.base, &[bag.list, bag.count])
}

/// The addresses that the eight worn places hold, in the order of
/// [`crate::builds::WORN_PLACES`]. When a piece is put on or taken off, one of
/// them is another number. `None` when they could not be read.
pub fn worn_heads(source: &dyn Source, located: &Located) -> Option<[u64; 8]> {
    numbers(source, located.base, located.build.worn.as_ref()?)
}

/// The most [`bag_head`] and [`worn_heads`] together ask of a source.
pub const HEADS_MOST: Cost = Cost {
    reads: 10,
    bytes: 80,
};

/// Where the list of the bag with these four numbers says the record of the
/// item in `slot` lies. After the list's last entry comes its first again.
fn lead(source: &dyn Source, four: &[u64; 4], slot: u64) -> Option<u64> {
    let [list, list_len, first, _] = *four;
    let entry = first.checked_rem(list_len)?.checked_add(slot)?;
    item_address(source, list, entry.checked_rem(list_len)?)
}

/// Reads the pieces worn by the own character whose record lies at
/// `located`.
///
/// `None` when the eight places as a whole could not be read:
///
/// - the build has no numbers for the worn places or for an item's record,
///   or one of those numbers is only a guess. Nothing is read then;
/// - the address at one of the eight places could not be read;
/// - after the last piece was read, one of the eight addresses was no longer
///   what it was.
///
/// Otherwise the eight places come in the order of
/// [`crate::builds::WORN_PLACES`], wherever the game keeps each. A place that
/// holds 0 has nothing worn. A place whose piece could not be read is `None`
/// in `pieces` and marked in `unreadable`: what the place holds cannot be an
/// address, the record there is not an item's or cannot be read, the item
/// has no id or no type, or the item was changed or its record given to
/// something else while it was read.
pub fn read_worn(source: &dyn Source, located: &Located) -> Option<Worn> {
    read_worn_and_way(source, located).map(|(worn, _)| worn)
}

/// Does what [`read_worn`] says, and also gives the eight addresses that led
/// to the pieces, for [`same_worn`].
pub(crate) fn read_worn_and_way(
    source: &dyn Source,
    located: &Located,
) -> Option<(Worn, [u64; 8])> {
    let (places, fields) = (located.build.worn.as_ref()?, located.build.item.as_ref()?);
    let item = [&of_every_item(fields)[..], &[fields.effect]].concat();
    if !are_numbers(places) || !are_item_numbers(&item) {
        return None;
    }
    let tell = source.image_base().checked_add(u64::from(fields.tell))?;
    let held = numbers(source, located.base, places)?;
    let mut worn = Worn {
        pieces: [None; 8],
        unreadable: [false; 8],
    };
    let found = worn.pieces.iter_mut().zip(worn.unreadable.iter_mut());
    for ((piece, unreadable), at) in found.zip(held) {
        // 0 is nothing worn at this place.
        if at != 0 {
            let record = Some(at).filter(|at| possible(*at));
            *piece = record.and_then(|at| read_item(source, fields, tell, at, true));
            *unreadable = piece.is_none();
        }
    }
    // The second read of what led to the pieces.
    same_worn(source, located, &held).then_some((worn, held))
}

/// Whether the eight worn places still hold the addresses `held`.
pub(crate) fn same_worn(source: &dyn Source, located: &Located, held: &[u64; 8]) -> bool {
    let places = located.build.worn.as_ref();
    places.and_then(|places| numbers(source, located.base, places)) == Some(*held)
}

/// The numbers that may be read of any item's record, in the bag or worn.
/// The effect is not among them: it is read of worn pieces only.
fn of_every_item(fields: &ItemFields) -> [Field; 10] {
    let ItemFields {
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
        effect: _,
    } = *fields;
    [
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
    ]
}

/// Whether each of `fields` can be read as a number: none is a guess, and
/// each is 1, 2, 4 or 8 bytes long.
fn are_numbers(fields: &[Field]) -> bool {
    let number = |field: &Field| matches!(field.span(), Some((_, 1 | 2 | 4 | 8)));
    fields.iter().all(number)
}

/// The same for the fields of an item's record. None of them may end past
/// [`ITEM_SPAN`].
fn are_item_numbers(fields: &[Field]) -> bool {
    are_numbers(fields) && fields.iter().all(|field| field.ends_within(ITEM_SPAN))
}

/// The numbers that `fields` of the record at `base` hold, in the same
/// order. `None` when one of them cannot be read.
fn numbers<const N: usize>(
    source: &dyn Source,
    base: u64,
    fields: &[Field; N],
) -> Option<[u64; N]> {
    let mut found = [0; N];
    for (number_found, field) in found.iter_mut().zip(fields) {
        *number_found = number(source, base, field)?;
    }
    Some(found)
}

/// Whether a program can have memory at `addr`, and something the game
/// keeps an address of can lie there: it is a multiple of eight.
fn possible(addr: u64) -> bool {
    (LOWEST..END).contains(&addr) && addr % 8 == 0
}

/// Where one entry of the bag's list says an item's record lies: the entry
/// holds the address of a place, and the place holds the record's address.
/// `None` when one of the two cannot be read or cannot be an address.
fn item_address(source: &dyn Source, list: u64, entry: u64) -> Option<u64> {
    let entry_at = list.checked_add(entry.checked_mul(8)?)?;
    let place = address_at(source, entry_at).filter(|place| possible(*place))?;
    address_at(source, place).filter(|record| possible(*record))
}

/// Reads the item whose record lies at `at`. `tell` is the address that an
/// item's record starts with in this client. Of a worn piece (`worn`) the
/// effect is read too.
///
/// `None` when the record is not an item's, when a part of it cannot be
/// read, when the item has no id or no type, and when a second read of it all
/// did not find the same.
fn read_item(
    source: &dyn Source,
    fields: &ItemFields,
    tell: u64,
    at: u64,
    worn: bool,
) -> Option<Item> {
    let read = || {
        let is_item = address_at(source, at)? == tell;
        is_item.then(|| item_numbers(source, fields, at, worn))?
    };
    // The numbers are read one by one, so the game can change the item
    // between two of them. A number that was read before such a change is
    // no longer the same in the second read.
    let item = read()?;
    (read()? == item).then_some(item)
}

/// Reads the numbers of the item whose record lies at `at`, each once.
/// `None` when one cannot be read, and when the item has no id or no type.
fn item_numbers(source: &dyn Source, fields: &ItemFields, at: u64, worn: bool) -> Option<Item> {
    let number = |field: &Field| number(source, at, field);
    let mut item = Item {
        uid: number(&fields.uid).filter(|uid| *uid != 0)?,
        type_id: number(&fields.type_id).filter(|type_id| *type_id != 0)?,
        plus: number(&fields.plus)?,
        dura: number(&fields.dura)?,
        max_dura: number(&fields.max_dura)?,
        socket1: number(&fields.socket1)?,
        socket2: number(&fields.socket2)?,
        enchant: number(&fields.enchant)?,
        legendary: 0,
        effect: None,
        slot: None,
    };
    // Only gear can be a legendary piece, and only the mark 1 makes it one.
    if is_gear(item.type_id) && number(&fields.legendary_mark)? == 1 {
        item.legendary = number(&fields.legendary)?;
    }
    if worn {
        item.effect = Some(number(&fields.effect)?);
    }
    Some(item)
}

/// Whether a type of item is gear: a thing a character wears or fights with.
/// Only gear can be a legendary piece.
///
/// The game numbers its types of item in families of a thousand. Gear is
/// every type below one million in one of these families: 111 to 118
/// (headgear), 120 and 121 (necklaces), 130 to 139 (armor), 150 to 152
/// (rings), 160 (boots), 181 to 199 (garments), 400 to 599 (weapons) and 900
/// (shields).
fn is_gear(type_id: u64) -> bool {
    let family = type_id / 1000;
    let worn_or_held = matches!(
        family,
        111..=118 | 120..=121 | 130..=139 | 150..=152 | 160 | 181..=199 | 400..=599 | 900
    );
    type_id < 1_000_000 && worn_or_held
}

#[cfg(test)]
mod tests {
    use super::{bag_head, is_gear, read_bag, read_worn, worn_heads, Bag, Item, Worn, HEADS_MOST};
    use super::{BAG_MOST, READ_BAG_MOST, READ_WORN_MOST, SAME_PLACES_MOST};
    use crate::builds::{
        self, BagFields, Build, Field, Grade, ItemFields, IMAGE_BASE, WORN_PLACES,
    };
    use crate::hero::{locate, read_hero, same_hero, Located};
    use crate::hero::{LOCATE_MOST, READ_HERO_MOST, SAME_HERO_MOST};
    use crate::source::testkit::{FakeSource, World, WorldItem};
    use crate::source::{Cost, Source};
    use std::cell::Cell;

    /// Where a second made-up thing lies, far from the first client.
    const ELSEWHERE: u64 = 0x0000_0300_0000_0000;

    /// The table, which must hold something for any test to mean anything.
    fn table() -> &'static [Build] {
        let table = builds::all();
        assert!(!table.is_empty(), "the table holds no build");
        table
    }

    /// The build of the table with this name.
    fn build(name: &str) -> &'static Build {
        table()
            .iter()
            .find(|build| build.name == name)
            .expect("the table has this build")
    }

    /// The newest build of the table. It has numbers for everything.
    fn newest() -> &'static Build {
        let newest = &table()[0];
        assert!(newest.bag.is_some() && newest.item.is_some() && newest.worn.is_some());
        newest
    }

    /// The builds of the table that have numbers for the bag.
    fn bag_builds() -> Vec<&'static Build> {
        let found: Vec<&Build> = table()
            .iter()
            .filter(|build| build.bag.is_some() && build.item.is_some())
            .collect();
        assert!(!found.is_empty(), "no build has a bag");
        found
    }

    /// The builds of the table whose worn places are known, none a guess.
    fn worn_builds() -> Vec<&'static Build> {
        let known = |build: &&Build| {
            let places = build.worn.iter().flatten();
            build.item.is_some()
                && build.worn.is_some()
                && places.into_iter().all(|place| place.grade != Grade::Guess)
        };
        let found: Vec<&Build> = table().iter().filter(known).collect();
        assert!(!found.is_empty(), "no build has worn places");
        found
    }

    /// A made-up build, kept for the rest of the test run so that a
    /// [`Located`] can name it.
    fn keep(build: Build) -> &'static Build {
        Box::leak(Box::new(build))
    }

    /// Where the own character's record of a made-up client lies.
    fn here(world: &World, build: &'static Build) -> Located {
        Located {
            build,
            base: world.record,
        }
    }

    /// A made-up item that is no gear. Its numbers all differ, so that two
    /// fields read at each other's place show. Its record carries the mark
    /// of a legendary piece and an id, which mean nothing on such an item.
    fn thing(seed: u64) -> WorldItem {
        assert!(seed < 100, "larger numbers do not fit the one-byte fields");
        WorldItem {
            uid: 70_000 + seed,
            type_id: 1_077_000 + seed,
            plus: seed % 13,
            dura: 3_000 + seed,
            max_dura: 4_000 + seed,
            socket1: 100 + seed,
            socket2: 250 - seed,
            enchant: 90_000 + seed,
            legendary_mark: 1,
            legendary: 900 + seed,
            effect: 30 + seed,
        }
    }

    /// A made-up legendary piece of gear.
    fn gear(seed: u64) -> WorldItem {
        WorldItem {
            type_id: 130_000 + seed,
            legendary: 500 + seed,
            ..thing(seed)
        }
    }

    /// A made-up piece of gear that is not legendary. Its record holds a
    /// legendary id all the same, which means nothing without the mark.
    fn dull(seed: u64) -> WorldItem {
        WorldItem {
            type_id: 421_000 + seed,
            legendary_mark: 0,
            legendary: 700 + seed,
            ..thing(seed)
        }
    }

    /// What reading gives for an item made by `thing`, `gear` or `dull`.
    fn read_as(item: &WorldItem, effect: Option<u64>, slot: Option<u64>) -> Item {
        // Of the three makers' items, only `gear`'s is gear with the mark.
        let legendary = item.type_id / 1000 == 130 && item.legendary_mark == 1;
        Item {
            uid: item.uid,
            type_id: item.type_id,
            plus: item.plus,
            dura: item.dura,
            max_dura: item.max_dura,
            socket1: item.socket1,
            socket2: item.socket2,
            enchant: item.enchant,
            legendary: if legendary { item.legendary } else { 0 },
            effect,
            slot,
        }
    }

    /// What reading gives for such an item at `slot` of the bag.
    fn in_bag(item: &WorldItem, slot: u64) -> Item {
        read_as(item, None, Some(slot))
    }

    /// What reading gives for such an item when it is worn.
    fn as_worn(item: &WorldItem) -> Item {
        read_as(item, Some(item.effect), None)
    }

    /// The whole bag of a made-up client whose items the makers made.
    fn whole_bag(world: &World) -> Bag {
        Bag {
            items: world
                .bag
                .iter()
                .zip(0..)
                .map(|(item, slot)| in_bag(item, slot))
                .collect(),
            unreadable: Vec::new(),
        }
    }

    /// All the worn pieces of a made-up client whose items the makers made.
    fn whole_worn(world: &World) -> Worn {
        Worn {
            pieces: world.worn.map(|piece| piece.as_ref().map(as_worn)),
            unreadable: [false; 8],
        }
    }

    /// The same bag with the items of `slots` unreadable.
    fn without(bag: &Bag, slots: &[u64]) -> Bag {
        let gone = |item: &Item| item.slot.is_some_and(|slot| slots.contains(&slot));
        Bag {
            items: bag
                .items
                .iter()
                .copied()
                .filter(|item| !gone(item))
                .collect(),
            unreadable: slots.to_vec(),
        }
    }

    /// The same worn pieces with the one at `place` unreadable.
    fn without_piece(worn: &Worn, place: usize) -> Worn {
        let mut worn = *worn;
        worn.pieces[place] = None;
        worn.unreadable[place] = true;
        worn
    }

    /// Where the bag's four numbers lie in a made-up client: the list's
    /// address, how many entries it has, the first entry, how many items.
    fn bag_at(world: &World) -> [u64; 4] {
        let BagFields {
            list,
            list_len,
            first,
            count,
        } = world.build.bag.expect("this build has a bag");
        [list, list_len, first, count].map(|field| world.record + u64::from(field.offset))
    }

    /// Where the address of the piece worn at `place` lies in a made-up
    /// client.
    fn worn_at(world: &World, place: usize) -> u64 {
        let places = world.build.worn.expect("this build has worn places");
        world.record + u64::from(places[place].offset)
    }

    /// Lays the eight-byte number `value` at `at`, and forgets what the
    /// source was asked so far.
    fn set(source: &mut FakeSource, at: u64, value: u64) {
        source.put(at, &value.to_le_bytes());
        source.count_anew();
    }

    /// The same source with the eight bytes at `at` holding `value`.
    fn changed(source: &FakeSource, at: u64, value: u64) -> FakeSource {
        let mut changed = source.clone();
        set(&mut changed, at, value);
        changed
    }

    /// The same source with `bytes` laid at `at`.
    fn with_bytes(source: &FakeSource, at: u64, bytes: &[u8]) -> FakeSource {
        let mut changed = source.clone();
        changed.put(at, bytes);
        changed.count_anew();
        changed
    }

    /// The same source with one bit of the byte at `at` turned over.
    fn with_bit_turned(source: &FakeSource, at: u64) -> FakeSource {
        let old = source.read(at, 1).expect("this byte can be read")[0];
        with_bytes(source, at, &[old ^ 0x10])
    }

    /// The same source with the byte at `at` unreadable.
    fn without_byte(source: &FakeSource, at: u64) -> FakeSource {
        let mut changed = source.clone();
        changed.cut(at, 1);
        changed.count_anew();
        changed
    }

    /// Whether any read of `source` asked for one of the `len` bytes at
    /// `at`.
    fn touched(source: &FakeSource, at: u64, len: u64) -> bool {
        let (from, to) = (u128::from(at), u128::from(at) + u128::from(len));
        source.asked().iter().any(|(addr, asked)| {
            let (start, end) = (u128::from(*addr), u128::from(*addr) + *asked as u128);
            start < to && from < end
        })
    }

    /// The eight-byte number a source holds at `addr`.
    fn word(source: &FakeSource, addr: u64) -> Option<u64> {
        let bytes: [u8; 8] = source.read(addr, 8)?.try_into().ok()?;
        Some(u64::from_le_bytes(bytes))
    }

    #[test]
    fn the_table_says_what_is_read() {
        // Which builds have a bag and worn pieces to read, written out. The
        // table's own comment says the same.
        for build in table() {
            let mut world = World::new(build);
            world.bag = vec![thing(1), gear(2)];
            world.worn[0] = Some(gear(3));
            world.worn[5] = Some(dull(4));
            let source = world.source();
            let located = here(&world, build);
            let bag = read_bag(&source, &located);
            let worn = read_worn(&source, &located);
            let name = build.name;
            assert_eq!(bag.is_some(), name != "1083", "build {name}");
            assert_eq!(
                worn.is_some(),
                !["1083", "1086"].contains(&name),
                "build {name}"
            );
            assert_eq!(bag_builds().contains(&build), bag.is_some(), "build {name}");
            assert_eq!(
                worn_builds().contains(&build),
                worn.is_some(),
                "build {name}"
            );
            if let Some(bag) = bag {
                assert_eq!(bag, whole_bag(&world), "build {name}");
            }
            if let Some(worn) = worn {
                assert_eq!(worn, whole_worn(&world), "build {name}");
            }
        }
    }

    #[test]
    fn a_build_without_numbers_reads_nothing() {
        for build in table() {
            // A whole client, with everything laid out that the build has
            // numbers for, also where a number is only a guess.
            let mut world = World::new(build);
            world.bag = vec![thing(1), gear(2)];
            world.worn[3] = Some(gear(3));
            let source = world.source();
            let located = here(&world, build);
            if !bag_builds().contains(&build) {
                assert_eq!(read_bag(&source, &located), None, "build {}", build.name);
                assert_eq!(source.cost(), Cost::default(), "build {}", build.name);
            }
            if !worn_builds().contains(&build) {
                assert_eq!(read_worn(&source, &located), None, "build {}", build.name);
                assert_eq!(source.cost(), Cost::default(), "build {}", build.name);
            }
        }
        // The table has a build of each kind: one with no numbers at all,
        // and one whose worn places are only a guess.
        let bare = build("1083");
        assert!(bare.bag.is_none() && bare.item.is_none() && bare.worn.is_none());
        let guessed = build("1086").worn.expect("build 1086 has worn places");
        assert!(guessed.iter().all(|place| place.grade == Grade::Guess));
        // On that build the piece is laid out, and its place is left alone.
        let mut world = World::new(build("1086"));
        world.worn[3] = Some(gear(3));
        let source = world.source();
        let slot = world.record + u64::from(guessed[3].offset);
        assert_eq!(word(&source, slot), Some(world.worn_item(3)));
        source.count_anew();
        assert_eq!(read_worn(&source, &here(&world, build("1086"))), None);
        assert_eq!(source.asked(), vec![]);
    }

    #[test]
    fn a_full_bag_is_read_in_order() {
        for build in bag_builds() {
            let mut world = World::new(build);
            // Forty items: two things, then a legendary piece, and so on.
            world.bag = (1..=40)
                .map(|seed| {
                    if seed % 3 == 0 {
                        gear(seed)
                    } else {
                        thing(seed)
                    }
                })
                .collect();
            world.bag_first = 5;
            let source = world.source();
            let located = here(&world, build);
            let bag = read_bag(&source, &located).expect("a whole bag");
            assert_eq!(bag.unreadable, vec![], "build {}", build.name);
            assert_eq!(bag.items.len(), 40, "build {}", build.name);
            // The first item and the first legendary piece, written out.
            let first = Item {
                uid: 70_001,
                type_id: 1_077_001,
                plus: 1,
                dura: 3_001,
                max_dura: 4_001,
                socket1: 101,
                socket2: 249,
                enchant: 90_001,
                legendary: 0,
                effect: None,
                slot: Some(0),
            };
            let third = Item {
                uid: 70_003,
                type_id: 130_003,
                plus: 3,
                dura: 3_003,
                max_dura: 4_003,
                socket1: 103,
                socket2: 247,
                enchant: 90_003,
                legendary: 503,
                effect: None,
                slot: Some(2),
            };
            assert_eq!(bag.items[0], first, "build {}", build.name);
            assert_eq!(bag.items[2], third, "build {}", build.name);
            assert_eq!(bag, whole_bag(&world), "build {}", build.name);
            // The slots count up from 0.
            let slots: Vec<Option<u64>> = bag.items.iter().map(|item| item.slot).collect();
            assert_eq!(slots, (0..40).map(Some).collect::<Vec<_>>());
            // The bag's four numbers are asked for first, and last.
            let numbers = bag_at(&world).map(|at| (at, 8));
            let asked = source.asked();
            assert_eq!(asked[..4], numbers, "build {}", build.name);
            assert_eq!(asked[asked.len() - 4..], numbers, "build {}", build.name);
            assert!(source.cost().within(READ_BAG_MOST), "build {}", build.name);
        }
    }

    #[test]
    fn an_empty_bag_is_no_items() {
        let empty = Bag {
            items: vec![],
            unreadable: vec![],
        };
        // The bag's four numbers, read twice, and nothing else.
        let twice = Cost {
            reads: 8,
            bytes: 64,
        };
        for build in bag_builds() {
            // A bag that never held anything: all four numbers are 0.
            let world = World::new(build);
            let source = world.source();
            let located = here(&world, build);
            for at in bag_at(&world) {
                assert_eq!(word(&source, at), Some(0));
            }
            source.count_anew();
            assert_eq!(read_bag(&source, &located), Some(empty.clone()));
            assert_eq!(source.cost(), twice, "build {}", build.name);
            // A bag that has a list, and no item in it now.
            let mut world = World::new(build);
            world.bag = vec![thing(1), thing(2), thing(3)];
            let [list_at, _, _, count_at] = bag_at(&world);
            let source = changed(&world.source(), count_at, 0);
            assert_eq!(read_bag(&source, &located), Some(empty.clone()));
            assert_eq!(source.cost(), twice, "build {}", build.name);
            // With no item to lead to, the list's address is not looked at.
            let source = changed(&source, list_at, 7);
            assert_eq!(read_bag(&source, &located), Some(empty.clone()));
            assert_eq!(source.cost(), twice, "build {}", build.name);
        }
    }

    #[test]
    fn the_most_a_bag_holds_is_read() {
        // The protocol takes at most 64 items of a bag, and no more are read.
        assert_eq!(BAG_MOST, 64);
        for build in bag_builds() {
            let mut world = World::new(build);
            world.bag = (1..=64).map(thing).collect();
            world.bag_first = 37;
            assert_eq!(world.bag_list_len(), 64);
            let source = world.source();
            let bag = read_bag(&source, &here(&world, build)).expect("a whole bag");
            assert_eq!(bag.items.len(), 64, "build {}", build.name);
            assert_eq!(bag, whole_bag(&world), "build {}", build.name);
            assert_eq!(bag.items[63].slot, Some(63));
            assert_eq!(bag.items[63].uid, 70_064);
            assert!(source.cost().within(READ_BAG_MOST), "build {}", build.name);
        }
    }

    #[test]
    fn one_item_too_many_reads_nothing() {
        for build in bag_builds() {
            let mut world = World::new(build);
            world.bag = (1..=65).map(thing).collect();
            let source = world.source();
            let located = here(&world, build);
            let [_, _, _, count_at] = bag_at(&world);
            assert_eq!(word(&source, count_at), Some(65));
            source.count_anew();
            // Sixty-five whole items lie there. None of them is read: only
            // the bag's four numbers were asked for.
            assert_eq!(read_bag(&source, &located), None, "build {}", build.name);
            assert_eq!(source.asked(), bag_at(&world).map(|at| (at, 8)));
            // The same client saying 64: the first 64 are read.
            let source = changed(&source, count_at, 64);
            let bag = read_bag(&source, &located).expect("64 items can be a bag");
            assert_eq!(bag.items.len(), 64, "build {}", build.name);
            assert_eq!(bag.unreadable, vec![], "build {}", build.name);
            assert_eq!(bag.items[63], in_bag(&thing(64), 63));
        }
    }

    #[test]
    fn a_count_that_lies_is_bounded() {
        // Only the bag's four numbers, read once.
        let once = Cost {
            reads: 4,
            bytes: 32,
        };
        for build in bag_builds() {
            let mut world = World::new(build);
            world.bag = vec![thing(1), gear(2), thing(3)];
            let whole = world.source();
            let located = here(&world, build);
            let [_, len_at, _, count_at] = bag_at(&world);
            let all = whole_bag(&world);
            assert_eq!(read_bag(&whole, &located), Some(all.clone()));
            assert_eq!(world.bag_list_len(), 8);
            // More items than there are. The entries of the list that lead
            // nowhere hold 0, and each is a slot that could not be read.
            let source = changed(&whole, count_at, 5);
            let said = Bag {
                items: all.items.clone(),
                unreadable: vec![3, 4],
            };
            assert_eq!(read_bag(&source, &located), Some(said));
            let source = changed(&whole, count_at, 8);
            let said = Bag {
                items: all.items.clone(),
                unreadable: vec![3, 4, 5, 6, 7],
            };
            assert_eq!(read_bag(&source, &located), Some(said));
            // Fewer items than there are: no more than that are read.
            let source = changed(&whole, count_at, 2);
            let said = Bag {
                items: all.items[..2].to_vec(),
                unreadable: vec![],
            };
            assert_eq!(read_bag(&source, &located), Some(said));
            let third = world.bag_item(2);
            assert!(!touched(&source, third, 0x100), "build {}", build.name);
            // More items than the list has entries: not a bag.
            for count in [9, 64, 65, 4096, 1 << 32, u64::MAX] {
                let source = changed(&whole, count_at, count);
                assert_eq!(read_bag(&source, &located), None, "{count} items");
                assert_eq!(source.cost(), once, "{count} items");
            }
            // A list said to be longer than it is, and as many items: 64
            // are believed at most, and each only if it checks out.
            let mut source = changed(&whole, len_at, 64);
            set(&mut source, count_at, 64);
            let bag = read_bag(&source, &located).expect("the numbers can be a bag's");
            assert_eq!(bag.items, all.items, "build {}", build.name);
            assert_eq!(bag.unreadable, (3..64).collect::<Vec<u64>>());
            assert!(source.cost().within(READ_BAG_MOST), "build {}", build.name);
            // The longest list that is believed, and longer ones.
            let source = changed(&whole, len_at, 4096);
            assert_eq!(read_bag(&source, &located), Some(all.clone()));
            for len in [4097, 1 << 32, u64::MAX] {
                let source = changed(&whole, len_at, len);
                assert_eq!(read_bag(&source, &located), None, "{len} entries");
                assert_eq!(source.cost(), once, "{len} entries");
                // Also when the bag is said to be empty.
                let source = changed(&source, count_at, 0);
                assert_eq!(read_bag(&source, &located), None, "{len} entries");
                assert_eq!(source.cost(), once, "{len} entries");
            }
            // A list with no entry at all cannot hold three items.
            let source = changed(&whole, len_at, 0);
            assert_eq!(read_bag(&source, &located), None, "build {}", build.name);
            assert_eq!(source.cost(), once, "build {}", build.name);
        }
    }

    #[test]
    fn the_list_comes_round_again() {
        for build in bag_builds() {
            let mut world = World::new(build);
            world.bag = (1..=5).map(thing).collect();
            let located = here(&world, build);
            let all = whole_bag(&world);
            let list = world.bag_list();
            assert_eq!(world.bag_list_len(), 8);
            // The first item is led to by entry 6. After the last entry
            // comes the first. A start past the list's end counts on from
            // the list's start, however large it is.
            for (first, entries) in [
                (0, [0, 1, 2, 3, 4]),
                (6, [6, 7, 0, 1, 2]),
                (7, [7, 0, 1, 2, 3]),
                (8 + 6, [6, 7, 0, 1, 2]),
                (800 + 4, [4, 5, 6, 7, 0]),
                (u64::MAX, [7, 0, 1, 2, 3]),
                (u64::MAX - 7, [0, 1, 2, 3, 4]),
            ] {
                world.bag_first = first;
                let source = world.source();
                let what = format!("build {}, first {first}", build.name);
                assert_eq!(read_bag(&source, &located), Some(all.clone()), "{what}");
                // The entries that were asked for, in order: one on the way
                // to each item, and each once more after the last item.
                let asked: Vec<u64> = source
                    .asked()
                    .iter()
                    .filter(|(addr, _)| (list..list + 64).contains(addr))
                    .map(|(addr, _)| (addr - list) / 8)
                    .collect();
                assert_eq!(asked, [entries, entries].concat(), "{what}");
            }
        }
    }

    #[test]
    fn an_impossible_address_is_not_followed() {
        let newest = newest();
        let mut world = World::new(newest);
        world.bag = vec![thing(1), thing(2), thing(3)];
        world.worn[4] = Some(gear(4));
        let whole = world.source();
        let located = here(&world, newest);
        let all = whole_bag(&world);
        let all_worn = whole_worn(&world);
        assert_eq!(read_bag(&whole, &located), Some(all.clone()));
        assert_eq!(read_worn(&whole, &located), Some(all_worn));
        let [list_at, _, _, _] = bag_at(&world);
        // The second item's record, its place and its entry of the list.
        let record = whole
            .read(world.bag_item(1), 0xE8)
            .expect("the second item's record");
        let place = world.bag_item(1).to_le_bytes();
        let entry = world.bag_list() + 8;
        // Addresses no program can have memory at: too low, not a multiple
        // of eight, at or past the end of a program's own memory.
        let impossible = [
            0,
            8,
            0xFFF8,
            ELSEWHERE + 1,
            ELSEWHERE + 2,
            ELSEWHERE + 4,
            ELSEWHERE + 12,
            0x7FFF_FFFF_0000,
            0x7FFF_FFFF_0008,
            0x8000_0000_0000,
            ELSEWHERE | (1 << 47),
            ELSEWHERE | (1 << 63),
            u64::MAX - 0xFFF,
            u64::MAX - 7,
        ];
        for bad in impossible {
            let what = format!("{bad:#x}");
            // As the list's address. A whole list lies there, and it is not
            // read: nothing but the bag's four numbers is.
            let list = whole.read(world.bag_list(), 64).expect("the list");
            let source = changed(&with_bytes(&whole, bad, &list), list_at, bad);
            assert_eq!(source.read(bad, 7), Some(list[..7].to_vec()), "{what}");
            source.count_anew();
            assert_eq!(read_bag(&source, &located), None, "{what}");
            assert_eq!(source.asked(), bag_at(&world).map(|at| (at, 8)), "{what}");
            // As an entry of the list. A place lies there that leads to the
            // item, and it is not read.
            let source = changed(&with_bytes(&whole, bad, &place), entry, bad);
            assert_eq!(
                read_bag(&source, &located),
                Some(without(&all, &[1])),
                "{what}"
            );
            assert!(!touched(&source, bad, 8), "{what}");
            // As what a place holds. A whole item's record lies there, and
            // it is not read.
            let at = world.bag_place(1);
            let source = changed(&with_bytes(&whole, bad, &record), at, bad);
            assert_eq!(
                read_bag(&source, &located),
                Some(without(&all, &[1])),
                "{what}"
            );
            assert!(!touched(&source, bad, 0xE8), "{what}");
            // As what a worn place holds: 0 is nothing worn, and anything
            // else that cannot be an address is a piece that was not read.
            let at = worn_at(&world, 4);
            let source = changed(&with_bytes(&whole, bad, &record), at, bad);
            let worn = read_worn(&source, &located).expect("the eight places");
            assert_eq!(worn.pieces, [None; 8], "{what}");
            let mut marks = [false; 8];
            marks[4] = bad != 0;
            assert_eq!(worn.unreadable, marks, "{what}");
            assert!(!touched(&source, bad, 0xE8), "{what}");
        }
        // The lowest and the highest address a program can have memory at
        // are followed like any other.
        for good in [0x1_0000, 0x7FFF_FFFE_FFF8] {
            let what = format!("{good:#x}");
            let source = changed(&with_bytes(&whole, good, &place), entry, good);
            assert_eq!(read_bag(&source, &located), Some(all.clone()), "{what}");
            assert!(touched(&source, good, 8), "{what}");
            let at = world.bag_place(1);
            let source = changed(&with_bytes(&whole, good, &record), at, good);
            assert_eq!(read_bag(&source, &located), Some(all.clone()), "{what}");
            let at = worn_at(&world, 4);
            let source = changed(&with_bytes(&whole, good, &record), at, good);
            let worn = read_worn(&source, &located).expect("the eight places");
            assert_eq!(worn.pieces[4], Some(as_worn(&thing(2))), "{what}");
            assert_eq!(worn.unreadable, [false; 8], "{what}");
        }
    }

    #[test]
    fn what_is_not_an_item_is_unreadable() {
        for build in worn_builds() {
            let mut world = World::new(build);
            world.bag = vec![thing(1), gear(2), thing(3)];
            world.worn[2] = Some(gear(4));
            world.worn[6] = Some(thing(5));
            let whole = world.source();
            let located = here(&world, build);
            let all = whole_bag(&world);
            let all_worn = whole_worn(&world);
            assert_eq!(read_bag(&whole, &located), Some(all.clone()));
            assert_eq!(read_worn(&whole, &located), Some(all_worn));
            let fields = build.item.expect("this build has an item's record");
            let own = IMAGE_BASE + u64::from(fields.tell);
            // What tells an item on every other build, what tells the own
            // character's record on every build, and numbers that are near
            // the right one in some way.
            let mut wrong: Vec<u64> = table()
                .iter()
                .filter_map(|other| other.item)
                .filter(|other| other.tell != fields.tell)
                .map(|other| IMAGE_BASE + u64::from(other.tell))
                .collect();
            assert!(!wrong.is_empty());
            wrong.extend(
                table()
                    .iter()
                    .map(|other| IMAGE_BASE + u64::from(other.tell)),
            );
            wrong.extend([
                0,
                u64::from(fields.tell),
                IMAGE_BASE,
                own + 8,
                own - 8,
                own ^ (1 << 40),
                world.bag_item(1),
                u64::MAX,
            ]);
            let (in_bag, piece) = (world.bag_item(1), world.worn_item(2));
            let mut sources = Vec::new();
            for value in wrong {
                let what = format!("build {}: {value:#x}", build.name);
                sources.push((
                    changed(&whole, in_bag, value),
                    changed(&whole, piece, value),
                    what,
                ));
            }
            // Every byte of what tells an item counts.
            for byte in 0..8 {
                let what = format!("build {}, byte {byte}", build.name);
                let bag = with_bit_turned(&whole, in_bag + byte);
                let worn = with_bit_turned(&whole, piece + byte);
                sources.push((bag, worn, what));
            }
            for (bag, worn, what) in sources {
                assert_eq!(
                    read_bag(&bag, &located),
                    Some(without(&all, &[1])),
                    "{what}"
                );
                // Of a record that is not an item's, nothing but its first
                // eight bytes is read.
                let of_record = |source: &FakeSource, at: u64| -> Vec<(u64, usize)> {
                    let asked = source.asked().into_iter();
                    asked
                        .filter(|(addr, _)| (at..at + 0x100).contains(addr))
                        .collect()
                };
                assert_eq!(of_record(&bag, in_bag), vec![(in_bag, 8)], "{what}");
                let said = Some(without_piece(&all_worn, 2));
                assert_eq!(read_worn(&worn, &located), said, "{what}");
                assert_eq!(of_record(&worn, piece), vec![(piece, 8)], "{what}");
            }
        }
    }

    #[test]
    fn one_unreadable_item_among_others() {
        // Build 1108's places are written out here and not read from the
        // table: the ranges read of an item's record, each as where it
        // starts and how long it is.
        let newest = build("1108");
        let always = [
            (0x00, 8),
            (0x08, 4),
            (0x10, 4),
            (0x6B, 1),
            (0x62, 2),
            (0x64, 2),
            (0x67, 1),
            (0x68, 1),
            (0xBC, 4),
        ];
        let bytes_of = |ranges: &[(u64, u64)]| -> Vec<u64> {
            let each = ranges.iter().flat_map(|(start, len)| *start..*start + *len);
            each.collect()
        };
        let mut world = World::new(newest);
        world.bag = vec![thing(1), thing(2), gear(3), dull(4), thing(5)];
        world.worn[2] = Some(gear(6));
        world.worn[5] = Some(thing(7));
        let whole = world.source();
        let located = here(&world, newest);
        let all = whole_bag(&world);
        let all_worn = whole_worn(&world);
        assert_eq!(read_bag(&whole, &located), Some(all.clone()));
        assert_eq!(read_worn(&whole, &located), Some(all_worn));
        // The legendary piece in slot 2: the mark and the legendary id are
        // read as well. Every byte that is read, one at a time.
        let at = world.bag_item(2);
        let mut read = bytes_of(&always);
        read.extend(bytes_of(&[(0xE0, 1), (0xE4, 4)]));
        assert_eq!(read.len(), 32);
        for offset in &read {
            let source = without_byte(&whole, at + offset);
            let said = Some(without(&all, &[2]));
            assert_eq!(read_bag(&source, &located), said, "byte {offset:#x}");
        }
        // Every other byte of the record may be gone, and the bag is whole.
        let unread: Vec<u64> = (0..0xE8).filter(|offset| !read.contains(offset)).collect();
        assert_eq!(unread.len(), 0xE8 - 32);
        for offset in &unread {
            let source = without_byte(&whole, at + offset);
            assert_eq!(
                read_bag(&source, &located),
                Some(all.clone()),
                "byte {offset:#x}"
            );
        }
        // Gear without the mark in slot 3: the mark is read, the id is not.
        let at = world.bag_item(3);
        for offset in 0xE0..0xE8 {
            let source = without_byte(&whole, at + offset);
            let said = if offset == 0xE0 {
                without(&all, &[3])
            } else {
                all.clone()
            };
            assert_eq!(read_bag(&source, &located), Some(said), "byte {offset:#x}");
        }
        // A thing that is no gear in slot 0: neither is read.
        let at = world.bag_item(0);
        for offset in 0xE0..0xE8 {
            let source = without_byte(&whole, at + offset);
            assert_eq!(
                read_bag(&source, &located),
                Some(all.clone()),
                "byte {offset:#x}"
            );
        }
        // The way to the item in slot 2: its entry of the list, and the
        // first eight bytes of the place that entry leads to.
        let (entry, place) = (world.bag_list() + 16, world.bag_place(2));
        for byte in 0..8 {
            for at in [entry + byte, place + byte] {
                let source = without_byte(&whole, at);
                let said = Some(without(&all, &[2]));
                assert_eq!(read_bag(&source, &located), said, "{at:#x}");
            }
        }
        // The eight bytes after them are not read.
        for byte in 8..16 {
            let source = without_byte(&whole, place + byte);
            assert_eq!(
                read_bag(&source, &located),
                Some(all.clone()),
                "byte {byte}"
            );
        }
        // The worn legendary piece: the same bytes, and the effect.
        let at = world.worn_item(2);
        read.push(0x69);
        for offset in 0..0xE8 {
            let source = without_byte(&whole, at + offset);
            let said = match read.contains(&offset) {
                true => without_piece(&all_worn, 2),
                false => all_worn,
            };
            assert_eq!(read_worn(&source, &located), Some(said), "byte {offset:#x}");
        }
        // The worn thing that is no gear: no mark, no id, but the effect.
        let at = world.worn_item(5);
        for offset in [0x69, 0xE0, 0xE4] {
            let source = without_byte(&whole, at + offset);
            let said = match offset {
                0x69 => without_piece(&all_worn, 5),
                _ => all_worn,
            };
            assert_eq!(read_worn(&source, &located), Some(said), "byte {offset:#x}");
        }
        // The eight bytes after a worn place's address are not read.
        for byte in 8..16 {
            let source = without_byte(&whole, worn_at(&world, 2) + byte);
            assert_eq!(read_worn(&source, &located), Some(all_worn), "byte {byte}");
        }
    }

    #[test]
    fn a_list_that_cannot_be_read_is_none() {
        for build in bag_builds() {
            let mut world = World::new(build);
            world.bag = vec![thing(1), thing(2)];
            world.worn[0] = Some(gear(3));
            world.worn[7] = Some(gear(4));
            let whole = world.source();
            let located = here(&world, build);
            assert!(read_bag(&whole, &located).is_some());
            // Every byte of the bag's four numbers, one at a time.
            for at in bag_at(&world) {
                for byte in 0..8 {
                    let source = without_byte(&whole, at + byte);
                    assert_eq!(read_bag(&source, &located), None, "{:#x}", at + byte);
                }
            }
            if !worn_builds().contains(&build) {
                continue;
            }
            assert!(read_worn(&whole, &located).is_some());
            // Every byte of the eight addresses, worn there or not.
            for place in 0..8 {
                for byte in 0..8 {
                    let at = worn_at(&world, place) + byte;
                    let source = without_byte(&whole, at);
                    assert_eq!(read_worn(&source, &located), None, "{at:#x}");
                }
            }
            // A record that is not there at all.
            let nowhere = Located {
                build,
                base: ELSEWHERE,
            };
            assert_eq!(read_bag(&whole, &nowhere), None);
            assert_eq!(read_worn(&whole, &nowhere), None);
        }
    }

    #[test]
    fn each_worn_place_filled_and_empty() {
        let nothing = Worn {
            pieces: [None; 8],
            unreadable: [false; 8],
        };
        for build in worn_builds() {
            // Nothing worn at all: the eight addresses, read twice.
            let world = World::new(build);
            let source = world.source();
            let located = here(&world, build);
            assert_eq!(read_worn(&source, &located), Some(nothing));
            let twice = Cost {
                reads: 16,
                bytes: 128,
            };
            assert_eq!(source.cost(), twice, "build {}", build.name);
            // One piece, at each place in turn.
            for place in 0..8 {
                let mut world = World::new(build);
                world.worn[place] = Some(gear(place as u64 + 1));
                let source = world.source();
                let worn = read_worn(&source, &located).expect("the eight places");
                let what = format!("build {}, {}", build.name, WORN_PLACES[place]);
                assert_eq!(worn.unreadable, [false; 8], "{what}");
                for (other, piece) in worn.pieces.iter().enumerate() {
                    let said = (other == place).then(|| as_worn(&gear(place as u64 + 1)));
                    assert_eq!(*piece, said, "{what}");
                }
                assert_eq!(worn, whole_worn(&world), "{what}");
            }
            // All but one, for each place in turn.
            for place in 0..8 {
                let mut world = World::new(build);
                for other in (0..8).filter(|other| *other != place) {
                    world.worn[other] = Some(dull(other as u64 + 1));
                }
                let worn = read_worn(&world.source(), &located).expect("the eight places");
                assert_eq!(worn, whole_worn(&world), "build {}", build.name);
                assert_eq!(worn.pieces[place], None, "build {}", build.name);
                assert_eq!(worn.pieces.iter().flatten().count(), 7);
            }
            // A piece at every place. One of them written out.
            let mut world = World::new(build);
            for (piece, seed) in world.worn.iter_mut().zip(1..) {
                *piece = Some(gear(seed));
            }
            let source = world.source();
            let worn = read_worn(&source, &located).expect("the eight places");
            assert_eq!(worn, whole_worn(&world), "build {}", build.name);
            let ring = Item {
                uid: 70_006,
                type_id: 130_006,
                plus: 6,
                dura: 3_006,
                max_dura: 4_006,
                socket1: 106,
                socket2: 244,
                enchant: 90_006,
                legendary: 506,
                effect: Some(36),
                slot: None,
            };
            assert_eq!(WORN_PLACES[5], "ring");
            assert_eq!(worn.pieces[5], Some(ring), "build {}", build.name);
            assert!(source.cost().within(READ_WORN_MOST), "build {}", build.name);
        }
    }

    #[test]
    fn worn_pieces_come_out_by_place() {
        // The order every list of worn pieces has, written out.
        let places = [
            "head",
            "necklace",
            "armor",
            "right hand",
            "left hand",
            "ring",
            "bottle",
            "boots",
        ];
        assert_eq!(WORN_PLACES, places);
        let newest = newest();
        let real = newest.worn.expect("the newest build has worn places");
        // Made-up builds that keep the eight addresses in another order in
        // memory: turned round, mixed, and as the real build has them.
        let orders = [
            [7, 6, 5, 4, 3, 2, 1, 0],
            [3, 0, 7, 1, 6, 2, 5, 4],
            [0, 1, 2, 3, 4, 5, 6, 7],
        ];
        for order in orders {
            // The address of place `place` lies where the real build keeps
            // the one of place `order[place]`.
            let mut odd = *newest;
            odd.worn = Some(order.map(|at| real[at]));
            let odd = keep(odd);
            let mut world = World::new(odd);
            for (piece, seed) in world.worn.iter_mut().zip(1..) {
                *piece = Some(gear(seed));
            }
            let source = world.source();
            let worn = read_worn(&source, &here(&world, odd)).expect("eight pieces");
            assert_eq!(worn.unreadable, [false; 8], "{order:?}");
            for (place, name) in places.iter().enumerate() {
                // In memory this piece's address lies where the order says.
                let at = world.record + u64::from(real[order[place]].offset);
                assert_eq!(word(&source, at), Some(world.worn_item(place)), "{name}");
                // In the list it lies at its own place.
                let said = as_worn(&gear(place as u64 + 1));
                assert_eq!(worn.pieces[place], Some(said), "{name}, {order:?}");
            }
        }
    }

    /// One item with each of its numbers given: id, type, plus, durability,
    /// highest durability, first and second socket, enchantment, the mark of
    /// a legendary piece, the legendary id, effect.
    fn item_of(numbers: [u64; 11]) -> WorldItem {
        WorldItem {
            uid: numbers[0],
            type_id: numbers[1],
            plus: numbers[2],
            dura: numbers[3],
            max_dura: numbers[4],
            socket1: numbers[5],
            socket2: numbers[6],
            enchant: numbers[7],
            legendary_mark: numbers[8],
            legendary: numbers[9],
            effect: numbers[10],
        }
    }

    /// What is read of one item, as numbers in the same order. In place of
    /// the mark of a legendary piece stands 0: it is not part of an item.
    fn numbers_of(item: &Item) -> [u64; 11] {
        [
            item.uid,
            item.type_id,
            item.plus,
            item.dura,
            item.max_dura,
            item.socket1,
            item.socket2,
            item.enchant,
            0,
            item.legendary,
            item.effect.unwrap_or(0),
        ]
    }

    #[test]
    fn every_field_at_its_extremes() {
        let most_of_four = 0xFFFF_FFFF;
        // Each row: the numbers laid out, and the numbers read. The type
        // 599,999 is the largest that is gear.
        let rows: [([u64; 11], [u64; 11]); 9] = [
            // The least an item can be.
            (
                [1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                [1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            ),
            // The most every field can hold, on a thing that is no gear.
            (
                [
                    most_of_four,
                    most_of_four,
                    255,
                    65_535,
                    65_535,
                    255,
                    255,
                    most_of_four,
                    255,
                    most_of_four,
                    255,
                ],
                [
                    most_of_four,
                    most_of_four,
                    255,
                    65_535,
                    65_535,
                    255,
                    255,
                    most_of_four,
                    0,
                    0,
                    255,
                ],
            ),
            // The same on a legendary piece of gear.
            (
                [
                    most_of_four,
                    599_999,
                    255,
                    65_535,
                    65_535,
                    255,
                    255,
                    most_of_four,
                    1,
                    most_of_four,
                    255,
                ],
                [
                    most_of_four,
                    599_999,
                    255,
                    65_535,
                    65_535,
                    255,
                    255,
                    most_of_four,
                    0,
                    most_of_four,
                    255,
                ],
            ),
            // Numbers whose highest bit is set, and the ones just below.
            (
                [
                    0x8000_0000,
                    0x8000_0001,
                    0x80,
                    0x8000,
                    0x8001,
                    0x81,
                    0x7F,
                    0x8000_0002,
                    0,
                    0,
                    0x80,
                ],
                [
                    0x8000_0000,
                    0x8000_0001,
                    0x80,
                    0x8000,
                    0x8001,
                    0x81,
                    0x7F,
                    0x8000_0002,
                    0,
                    0,
                    0x80,
                ],
            ),
            (
                [
                    0x7FFF_FFFF,
                    130_000,
                    0x7F,
                    0x7FFF,
                    0x7FFE,
                    0x7E,
                    0x80,
                    0x7FFF_FFFE,
                    1,
                    0x8000_0000,
                    0x7F,
                ],
                [
                    0x7FFF_FFFF,
                    130_000,
                    0x7F,
                    0x7FFF,
                    0x7FFE,
                    0x7E,
                    0x80,
                    0x7FFF_FFFE,
                    0,
                    0x8000_0000,
                    0x7F,
                ],
            ),
            // One field at its most, the others at their least.
            (
                [1, 1, 255, 0, 0, 0, 0, 0, 0, 0, 0],
                [1, 1, 255, 0, 0, 0, 0, 0, 0, 0, 0],
            ),
            (
                [1, 1, 0, 65_535, 0, 0, 0, 0, 0, 0, 0],
                [1, 1, 0, 65_535, 0, 0, 0, 0, 0, 0, 0],
            ),
            (
                [1, 1, 0, 0, 65_535, 0, 0, 0, 0, 0, 0],
                [1, 1, 0, 0, 65_535, 0, 0, 0, 0, 0, 0],
            ),
            (
                [1, 1, 0, 0, 0, 0, 0, most_of_four, 0, 0, 0],
                [1, 1, 0, 0, 0, 0, 0, most_of_four, 0, 0, 0],
            ),
        ];
        // And one field at a time: first socket, second socket, effect.
        let mut rows = rows.to_vec();
        for field in [5, 6, 10] {
            let mut numbers = [1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            numbers[field] = 255;
            rows.push((numbers, numbers));
        }
        for build in worn_builds() {
            let located = |world: &World| here(world, build);
            for (laid, said) in &rows {
                let what = format!("build {}: {laid:?}", build.name);
                // In the bag: all but the effect, which is not read there.
                let mut world = World::new(build);
                world.bag = vec![item_of(*laid)];
                let bag = read_bag(&world.source(), &located(&world)).expect("a bag of one");
                assert_eq!(bag.unreadable, vec![], "{what}");
                let item = bag.items[0];
                let mut in_bag = *said;
                in_bag[10] = 0;
                assert_eq!(numbers_of(&item), in_bag, "{what}");
                assert_eq!((item.effect, item.slot), (None, Some(0)), "{what}");
                // Worn, at the last place: with the effect.
                let mut world = World::new(build);
                world.worn[7] = Some(item_of(*laid));
                let worn = read_worn(&world.source(), &located(&world)).expect("eight places");
                assert_eq!(worn.unreadable, [false; 8], "{what}");
                let piece = worn.pieces[7].expect("a piece is worn there");
                assert_eq!(numbers_of(&piece), *said, "{what}");
                assert_eq!((piece.effect, piece.slot), (Some(said[10]), None), "{what}");
            }
        }
    }

    #[test]
    fn a_legendary_piece_is_marked_gear() {
        let newest = newest();
        let fields = newest.item.expect("the newest build has an item's record");
        let mark_at = u64::from(fields.legendary_mark.offset);
        let id_at = u64::from(fields.legendary.offset);
        // Each row: the type, the mark, what is read as the legendary id
        // when the record holds the id 77, and whether the mark and the id
        // are read at all.
        let rows = [
            // Gear with the mark: the id counts.
            (130_500, 1, 77, true, true),
            (487_000, 1, 77, true, true),
            // Gear with any other mark: no legendary piece, and its id is
            // not read.
            (130_500, 0, 0, true, false),
            (130_500, 2, 0, true, false),
            (130_500, 3, 0, true, false),
            (130_500, 255, 0, true, false),
            // No gear: the mark is not looked at.
            (1_077_500, 1, 0, false, false),
            (700_500, 1, 0, false, false),
            (1_130_500, 1, 0, false, false),
            (1_077_500, 0, 0, false, false),
        ];
        for (type_id, mark, said, mark_read, id_read) in rows {
            let item = WorldItem {
                type_id,
                legendary_mark: mark,
                legendary: 77,
                ..thing(9)
            };
            let what = format!("type {type_id}, mark {mark}");
            let mut world = World::new(newest);
            world.bag = vec![item];
            world.worn[3] = Some(item);
            let source = world.source();
            let located = here(&world, newest);
            let bag = read_bag(&source, &located).expect("a bag of one");
            assert_eq!(bag.items[0].legendary, said, "{what}");
            let at = world.bag_item(0);
            assert_eq!(touched(&source, at + mark_at, 1), mark_read, "{what}");
            assert_eq!(touched(&source, at + id_at, 4), id_read, "{what}");
            source.count_anew();
            let worn = read_worn(&source, &located).expect("the eight places");
            let piece = worn.pieces[3].expect("a piece is worn there");
            assert_eq!(piece.legendary, said, "{what}");
            let at = world.worn_item(3);
            assert_eq!(touched(&source, at + mark_at, 1), mark_read, "{what}");
            assert_eq!(touched(&source, at + id_at, 4), id_read, "{what}");
        }
        // A legendary id of 0 on marked gear is read as it is.
        let mut world = World::new(newest);
        world.bag = vec![WorldItem {
            legendary: 0,
            ..gear(1)
        }];
        let bag = read_bag(&world.source(), &here(&world, newest)).expect("a bag of one");
        assert_eq!(bag.items[0].legendary, 0);
    }

    #[test]
    fn gear_is_told_by_its_type() {
        // The first and the last type of each run of gear.
        let runs = [
            (111_000, 118_999),
            (120_000, 121_999),
            (130_000, 139_999),
            (150_000, 152_999),
            (160_000, 160_999),
            (181_000, 199_999),
            (400_000, 599_999),
            (900_000, 900_999),
        ];
        for (first, last) in runs {
            assert!(is_gear(first), "{first}");
            assert!(is_gear(last), "{last}");
            assert!(is_gear((first + last) / 2), "{first} to {last}");
            assert!(!is_gear(first - 1), "{first}");
            assert!(!is_gear(last + 1), "{last}");
        }
        // No other type is gear: of all types up to a little past one
        // million, exactly those of the runs are.
        let said: u64 = runs.iter().map(|(first, last)| last - first + 1).sum();
        let found = (0..1_100_000).filter(|type_id| is_gear(*type_id)).count();
        assert_eq!(found as u64, said);
        for other in [
            0,
            1,
            999,
            119_500,
            700_017,
            1_000_000,
            1_111_000,
            1_130_500,
            1_480_000,
            2_130_000,
            111_000 + (1 << 32),
            u64::from(u32::MAX),
            u64::MAX,
        ] {
            assert!(!is_gear(other), "{other}");
        }
    }

    #[test]
    fn an_item_without_id_or_type_is_none() {
        for build in worn_builds() {
            let located = |world: &World| here(world, build);
            let no_id = WorldItem { uid: 0, ..gear(2) };
            let no_type = WorldItem {
                type_id: 0,
                ..gear(2)
            };
            for (odd, what) in [(no_id, "no id"), (no_type, "no type")] {
                let mut world = World::new(build);
                world.bag = vec![thing(1), odd, thing(3)];
                world.worn[1] = Some(odd);
                world.worn[4] = Some(gear(5));
                let source = world.source();
                // What tells an item is there, and the rest of the record.
                let tell = IMAGE_BASE + u64::from(build.item.expect("an item's record").tell);
                assert_eq!(word(&source, world.bag_item(1)), Some(tell), "{what}");
                let mut said = whole_bag(&world);
                said.items.remove(1);
                said.unreadable = vec![1];
                assert_eq!(read_bag(&source, &located(&world)), Some(said), "{what}");
                let mut said = whole_worn(&world);
                said.pieces[1] = None;
                said.unreadable[1] = true;
                assert_eq!(read_worn(&source, &located(&world)), Some(said), "{what}");
            }
        }
    }

    #[test]
    fn only_exact_ranges_are_read() {
        // Build 1108's places are written out here and not read from the
        // table. A reader that followed other numbers would fail.
        let newest = build("1108");
        let mut world = World::new(newest);
        world.bag = vec![thing(1), gear(2), dull(3)];
        world.bag_first = 7;
        world.worn[1] = Some(gear(4));
        world.worn[6] = Some(thing(5));
        let source = world.source();
        let located = here(&world, newest);
        let base = world.record;
        assert_eq!(read_bag(&source, &located), Some(whole_bag(&world)));
        // The bag's four numbers.
        let numbers = [
            (base + 0xCB8, 8),
            (base + 0xCC0, 8),
            (base + 0xCC8, 8),
            (base + 0xCD0, 8),
        ];
        let mut said: Vec<(u64, usize)> = numbers.to_vec();
        // What every item's record is asked for, twice: what tells an item,
        // the id, the type, the plus, the durability and its highest, the
        // two sockets, the enchantment.
        let start = |at: u64| {
            [
                (at, 8),
                (at + 0x08, 4),
                (at + 0x10, 4),
                (at + 0x6B, 1),
                (at + 0x62, 2),
                (at + 0x64, 2),
                (at + 0x67, 1),
                (at + 0x68, 1),
                (at + 0xBC, 4),
            ]
        };
        // The list has eight entries, and the first item is led to by the
        // last of them.
        let list = world.bag_list();
        let entries = [list + 56, list, list + 8];
        for (slot, entry) in entries.into_iter().enumerate() {
            let at = world.bag_item(slot);
            // The entry of the list, then the place it leads to.
            said.extend([(entry, 8), (world.bag_place(slot), 8)]);
            for _ in 0..2 {
                said.extend(start(at));
                match slot {
                    // A legendary piece: the mark, then the legendary id.
                    1 => said.extend([(at + 0xE0, 1), (at + 0xE4, 4)]),
                    // Gear without the mark: the mark alone.
                    2 => said.push((at + 0xE0, 1)),
                    // No gear: neither.
                    _ => {}
                }
            }
        }
        // After the last item, the way to each item once more: its entry
        // of the list and its place. Then the four numbers once more.
        for (slot, entry) in entries.into_iter().enumerate() {
            said.extend([(entry, 8), (world.bag_place(slot), 8)]);
        }
        said.extend(numbers);
        assert_eq!(source.asked(), said);
        // The worn pieces: the eight addresses, 16 bytes apart.
        source.count_anew();
        assert_eq!(read_worn(&source, &located), Some(whole_worn(&world)));
        let places: Vec<(u64, usize)> =
            (0..8).map(|place| (base + 0xD18 + 16 * place, 8)).collect();
        let mut said = places.clone();
        for place in [1, 6] {
            let at = world.worn_item(place);
            for _ in 0..2 {
                said.extend(start(at));
                if place == 1 {
                    said.extend([(at + 0xE0, 1), (at + 0xE4, 4)]);
                }
                // A worn piece's effect is read too.
                said.push((at + 0x69, 1));
            }
        }
        // The eight addresses once more.
        said.extend(places);
        assert_eq!(source.asked(), said);
    }

    #[test]
    fn one_read_costs_this() {
        let cost = |reads: usize, bytes: usize| Cost { reads, bytes };
        // Each row: an item, what reading it costs in the bag, and what
        // reading it costs when it is worn.
        let rows = [
            // No gear. In the bag: its entry, its place, what tells an item
            // and eight numbers, both twice, and after the last item its
            // entry and its place once more. Worn: no entry and no place,
            // and the effect, twice.
            (thing(1), cost(22, 86), cost(20, 56)),
            // Gear without the mark: one byte more, the mark, twice.
            (dull(1), cost(24, 88), cost(22, 58)),
            // A legendary piece: four bytes more, the legendary id, twice.
            (gear(1), cost(26, 96), cost(24, 66)),
        ];
        // The bag's four numbers twice, and the eight addresses twice.
        let (numbers, places) = (cost(8, 64), cost(16, 128));
        for build in bag_builds() {
            let located = |world: &World| here(world, build);
            for (item, in_bag, _) in rows {
                for count in [1, 2, 7] {
                    let mut world = World::new(build);
                    world.bag = vec![item; count];
                    let source = world.source();
                    assert!(read_bag(&source, &located(&world)).is_some());
                    let mut said = numbers;
                    for _ in 0..count {
                        said = said.plus(in_bag);
                    }
                    assert_eq!(source.cost(), said, "build {}", build.name);
                    assert!(source.cost().within(READ_BAG_MOST));
                }
            }
        }
        for build in worn_builds() {
            let located = |world: &World| here(world, build);
            for (item, _, as_worn) in rows {
                for count in [1, 3, 8] {
                    let mut world = World::new(build);
                    for piece in world.worn.iter_mut().take(count) {
                        *piece = Some(item);
                    }
                    let source = world.source();
                    assert!(read_worn(&source, &located(&world)).is_some());
                    let mut said = places;
                    for _ in 0..count {
                        said = said.plus(as_worn);
                    }
                    assert_eq!(source.cost(), said, "build {}", build.name);
                    assert!(source.cost().within(READ_WORN_MOST));
                }
            }
        }
    }

    /// The most one whole look at a client asks of a source, as the top of
    /// this file gives it: the record is found, the character is read, then
    /// the bag and the worn pieces, and the look is ended.
    const LOOK_MOST: Cost = Cost {
        reads: 2074,
        bytes: 8508,
    };

    /// The larger of two costs, in reads and in bytes.
    fn larger(one: Cost, other: Cost) -> Cost {
        Cost {
            reads: one.reads.max(other.reads),
            bytes: one.bytes.max(other.bytes),
        }
    }

    #[test]
    fn the_bounds_add_up_from_the_table() {
        let size = |field: &Field| field.size as usize;
        let mut bag_most = Cost::default();
        let mut worn_most = Cost::default();
        for build in table() {
            let Some(item) = build.item else { continue };
            let ItemFields {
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
            } = item;
            // The most that is read of an item's record: what tells an item
            // (eight bytes) and ten numbers, all of it twice.
            let ten = [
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
            ];
            let record = Cost {
                reads: 2 * (1 + ten.len()),
                bytes: 2 * (8 + ten.iter().map(size).sum::<usize>()),
            };
            if let Some(bag) = build.bag {
                // The bag's four numbers.
                let four = [bag.list, bag.list_len, bag.first, bag.count];
                let numbers = Cost {
                    reads: four.len(),
                    bytes: four.iter().map(size).sum(),
                };
                // The way to each item: its entry of the list and the place
                // that entry leads to, eight bytes each.
                let way = Cost {
                    reads: 2,
                    bytes: 16,
                };
                // The four numbers and each way are read twice.
                let mut most = numbers.plus(numbers);
                for _ in 0..BAG_MOST {
                    most = most.plus(way).plus(record).plus(way);
                }
                bag_most = larger(bag_most, most);
            }
            if let Some(places) = build.worn {
                // The eight addresses.
                let eight = Cost {
                    reads: places.len(),
                    bytes: places.iter().map(size).sum(),
                };
                // A worn piece: the same record, and its effect twice.
                let piece = record.plus(Cost {
                    reads: 2,
                    bytes: 2 * size(&effect),
                });
                // The eight addresses are read twice.
                let mut most = eight.plus(eight);
                for _ in 0..places.len() {
                    most = most.plus(piece);
                }
                worn_most = larger(worn_most, most);
            }
        }
        assert_eq!(READ_BAG_MOST, bag_most);
        assert_eq!(READ_WORN_MOST, worn_most);
        // The same two bounds, written out.
        let bag = Cost {
            reads: 1672,
            bytes: 6208,
        };
        let worn = Cost {
            reads: 208,
            bytes: 656,
        };
        assert_eq!((READ_BAG_MOST, READ_WORN_MOST), (bag, worn));
        // One whole look at a client: the record is found, the character is
        // read, then the bag and the worn pieces, then what led to them once
        // more, and the look is ended.
        let look = LOCATE_MOST
            .plus(READ_HERO_MOST)
            .plus(READ_BAG_MOST)
            .plus(READ_WORN_MOST)
            .plus(SAME_PLACES_MOST)
            .plus(SAME_HERO_MOST);
        assert_eq!(look, LOOK_MOST);
    }

    #[test]
    fn the_worst_case_reaches_the_bound() {
        // A bag of 64 legendary pieces, and a legendary piece worn at every
        // place: every read there is gets made.
        let (mut most_of_a_bag, mut most_of_worn) = (Cost::default(), Cost::default());
        for build in bag_builds() {
            let mut world = World::new(build);
            world.bag = (1..=64).map(gear).collect();
            for (piece, seed) in world.worn.iter_mut().zip(70..) {
                *piece = Some(gear(seed));
            }
            let source = world.source();
            let located = here(&world, build);
            assert_eq!(read_bag(&source, &located), Some(whole_bag(&world)));
            assert!(source.cost().within(READ_BAG_MOST), "build {}", build.name);
            most_of_a_bag = larger(most_of_a_bag, source.cost());
            if !worn_builds().contains(&build) {
                continue;
            }
            source.count_anew();
            assert_eq!(read_worn(&source, &located), Some(whole_worn(&world)));
            assert!(source.cost().within(READ_WORN_MOST), "build {}", build.name);
            most_of_worn = larger(most_of_worn, source.cost());
            // One whole look at this client stays within its bound.
            source.count_anew();
            let found = locate(&source).expect("a whole record");
            let hero = read_hero(&source, &found).expect("a character");
            assert!(read_bag(&source, &found).is_some());
            assert!(read_worn(&source, &found).is_some());
            assert!(same_hero(&source, &found, &hero));
            assert!(source.cost().within(LOOK_MOST), "build {}", build.name);
        }
        assert_eq!(most_of_a_bag, READ_BAG_MOST);
        assert_eq!(most_of_worn, READ_WORN_MOST);
    }

    #[test]
    fn a_guessed_place_is_never_read() {
        let newest = *newest();
        // A whole client of the real build. Each made-up build below has the
        // same places, and grades one of them a guess.
        let mut world = World::new(&newest);
        world.bag = vec![thing(1), gear(2)];
        world.worn[0] = Some(gear(3));
        world.worn[7] = Some(dull(4));
        let source = world.source();
        let read = |odd: Build| {
            let located = here(&world, keep(odd));
            source.count_anew();
            let bag = read_bag(&source, &located);
            let bag_cost = source.cost();
            source.count_anew();
            let worn = read_worn(&source, &located);
            (bag, bag_cost, worn, source.cost())
        };
        let nothing = Cost::default();
        let (bag, _, worn, _) = read(newest);
        assert_eq!(bag, Some(whole_bag(&world)));
        assert_eq!(worn, Some(whole_worn(&world)));
        // One of the bag's four numbers: no bag, and the worn pieces as
        // before.
        for which in 0..4 {
            let mut odd = newest;
            let bag = odd.bag.as_mut().expect("the newest build has a bag");
            let field = match which {
                0 => &mut bag.list,
                1 => &mut bag.list_len,
                2 => &mut bag.first,
                _ => &mut bag.count,
            };
            field.grade = Grade::Guess;
            let (bag, bag_cost, worn, _) = read(odd);
            assert_eq!((bag, bag_cost), (None, nothing), "number {which}");
            assert_eq!(worn, Some(whole_worn(&world)), "number {which}");
        }
        // One of the eight worn places: no worn pieces, and the bag as
        // before.
        for place in 0..8 {
            let mut odd = newest;
            let places = odd.worn.as_mut().expect("the newest build has worn places");
            places[place].grade = Grade::Guess;
            let (bag, _, worn, worn_cost) = read(odd);
            assert_eq!(bag, Some(whole_bag(&world)), "place {place}");
            assert_eq!((worn, worn_cost), (None, nothing), "place {place}");
        }
        // One of the fields of an item's record: neither. The one exception
        // is the effect, which is not read of an item in the bag.
        for which in 0..11 {
            let mut odd = newest;
            let item = odd
                .item
                .as_mut()
                .expect("the newest build has an item's record");
            let field = match which {
                0 => &mut item.uid,
                1 => &mut item.type_id,
                2 => &mut item.plus,
                3 => &mut item.dura,
                4 => &mut item.max_dura,
                5 => &mut item.socket1,
                6 => &mut item.socket2,
                7 => &mut item.enchant,
                8 => &mut item.legendary_mark,
                9 => &mut item.legendary,
                _ => &mut item.effect,
            };
            field.grade = Grade::Guess;
            let (bag, bag_cost, worn, worn_cost) = read(odd);
            if which == 10 {
                assert_eq!(bag, Some(whole_bag(&world)), "field {which}");
            } else {
                assert_eq!((bag, bag_cost), (None, nothing), "field {which}");
            }
            assert_eq!((worn, worn_cost), (None, nothing), "field {which}");
        }
        // A build that has no numbers for one of the three.
        let mut odd = newest;
        odd.bag = None;
        let (bag, bag_cost, worn, _) = read(odd);
        assert_eq!((bag, bag_cost), (None, nothing));
        assert_eq!(worn, Some(whole_worn(&world)));
        let mut odd = newest;
        odd.worn = None;
        let (bag, _, worn, worn_cost) = read(odd);
        assert_eq!(bag, Some(whole_bag(&world)));
        assert_eq!((worn, worn_cost), (None, nothing));
        let mut odd = newest;
        odd.item = None;
        let (bag, bag_cost, worn, worn_cost) = read(odd);
        assert_eq!((bag, bag_cost), (None, nothing));
        assert_eq!((worn, worn_cost), (None, nothing));
    }

    #[test]
    fn nothing_is_read_past_an_items_span() {
        for (offset, read) in [(0xFF, true), (0x100, false)] {
            let mut odd = *newest();
            odd.item.as_mut().unwrap().plus.offset = offset;
            let odd = keep(odd);
            let mut world = World::new(odd);
            world.bag = vec![WorldItem {
                uid: 7,
                type_id: 8,
                ..WorldItem::default()
            }];
            let (source, located) = (world.source(), here(&world, odd));
            assert_eq!(read_bag(&source, &located).is_some(), read);
            assert_eq!(read_worn(&source, &located).is_some(), read);
            assert_eq!(source.asked().is_empty(), !read);
        }
    }

    #[test]
    fn the_heads_tell_a_change() {
        let mut world = World::new(newest());
        world.bag = vec![WorldItem::default()];
        let heads = |world: &World| {
            let (source, located) = (world.source(), here(world, newest()));
            let heads = (bag_head(&source, &located), worn_heads(&source, &located));
            assert_eq!(source.cost(), HEADS_MOST);
            heads
        };
        let (bag, worn) = heads(&world);
        assert_eq!(bag, Some([world.bag_list(), 1]));
        assert_eq!(worn, Some([0; 8]));
        world.worn[3] = Some(WorldItem::default());
        let (same, other) = heads(&world);
        assert_eq!(same, bag);
        assert_eq!(other.unwrap()[3], world.worn_item(3));
        world.bag.push(WorldItem::default());
        assert_ne!(heads(&world).0, bag);
        // Nothing to read, or nothing that can be read.
        let oldest = crate::builds::all().last().unwrap();
        let world = World::new(oldest);
        let (source, located) = (world.source(), here(&world, oldest));
        assert_eq!(bag_head(&source, &located), None);
        assert_eq!(worn_heads(&source, &located), None);
    }

    #[test]
    fn field_sizes_come_from_the_table() {
        // A made-up build whose numbers have other sizes than any real
        // build's, at other places. Its client lies low enough in memory
        // for an address to fit in four bytes.
        let field = |offset: u32, size: u32| Field {
            offset,
            size,
            grade: Grade::Likely,
        };
        let mut odd = *newest();
        odd.bag = Some(BagFields {
            list: field(0x1000, 4),
            list_len: field(0x1004, 2),
            first: field(0x1006, 1),
            count: field(0x1007, 1),
        });
        let tell = odd
            .item
            .expect("the newest build has an item's record")
            .tell;
        odd.item = Some(ItemFields {
            tell,
            uid: field(0xC0, 8),
            type_id: field(0xC8, 8),
            plus: field(0xD0, 2),
            dura: field(0xD4, 4),
            max_dura: field(0xD8, 4),
            socket1: field(0xDC, 2),
            socket2: field(0xDE, 2),
            enchant: field(0xE0, 8),
            legendary_mark: field(0xE8, 4),
            legendary: field(0xF0, 8),
            effect: field(0xF8, 2),
        });
        let mut places = odd.worn.expect("the newest build has worn places");
        for (index, place) in places.iter_mut().enumerate() {
            *place = field(0x1100 + 16 * index as u32, 4);
        }
        odd.worn = Some(places);
        let odd = keep(odd);
        // Numbers that need every byte of their fields.
        let large = WorldItem {
            uid: u64::MAX - 5,
            type_id: 130_000 + (1 << 40),
            plus: 0xFFFE,
            dura: 0xFFFF_FFFD,
            max_dura: 0xFFFF_FFFC,
            socket1: 0xFFFB,
            socket2: 0xFFFA,
            enchant: u64::MAX - 9,
            legendary_mark: 1,
            legendary: u64::MAX - 8,
            effect: 0xFFF7,
        };
        // The same on a piece of gear: its legendary id counts.
        let piece = WorldItem {
            type_id: 130_007,
            ..large
        };
        let mut world = World::new(odd).based_at(0x2000_0000);
        world.bag = vec![large, piece];
        world.bag_first = 3;
        world.worn[2] = Some(piece);
        let source = world.source();
        let located = here(&world, odd);
        let bag = read_bag(&source, &located).expect("a bag of two");
        assert_eq!(bag.unreadable, vec![]);
        let said = Item {
            uid: u64::MAX - 5,
            type_id: 130_000 + (1 << 40),
            plus: 0xFFFE,
            dura: 0xFFFF_FFFD,
            max_dura: 0xFFFF_FFFC,
            socket1: 0xFFFB,
            socket2: 0xFFFA,
            enchant: u64::MAX - 9,
            legendary: 0,
            effect: None,
            slot: Some(0),
        };
        assert_eq!(bag.items[0], said);
        let said = Item {
            type_id: 130_007,
            legendary: u64::MAX - 8,
            slot: Some(1),
            ..said
        };
        assert_eq!(bag.items[1], said);
        // How many bytes each read asked for: the four numbers, then each
        // item (its entry, its place, and its record twice; the second with
        // its mark and its id), then the entry and the place of each item
        // once more, then the four numbers once more.
        let lengths = |source: &FakeSource| -> Vec<usize> {
            source.asked().iter().map(|(_, len)| *len).collect()
        };
        let four = [4, 2, 1, 1];
        let way = [8; 2];
        let first = [8, 8, 8, 2, 4, 4, 2, 2, 8];
        let second = [8, 8, 8, 2, 4, 4, 2, 2, 8, 4, 8];
        let items = [&way[..], &first, &first, &way, &second, &second].concat();
        assert_eq!(
            lengths(&source),
            [&four[..], &items, &way, &way, &four].concat()
        );
        // The worn piece: the eight addresses of four bytes, the piece with
        // its effect of two bytes, twice, the eight again.
        source.count_anew();
        let worn = read_worn(&source, &located).expect("the eight places");
        let said = Item {
            effect: Some(0xFFF7),
            slot: None,
            ..said
        };
        assert_eq!(worn.pieces[2], Some(said));
        assert_eq!(worn.unreadable, [false; 8]);
        let eight = [4; 8];
        let one = [8, 8, 8, 2, 4, 4, 2, 2, 8, 4, 8, 2];
        assert_eq!(lengths(&source), [&eight[..], &one, &one, &eight].concat());
        // A size that no number has, anywhere: nothing is read at all.
        for size in [0, 3, 5, 6, 7, 9, 16, 32, u32::MAX] {
            let mut resized = *odd;
            resized.bag.as_mut().expect("laid above").first.size = size;
            source.count_anew();
            assert_eq!(
                read_bag(&source, &here(&world, keep(resized))),
                None,
                "{size}"
            );
            let mut resized = *odd;
            resized.item.as_mut().expect("laid above").dura.size = size;
            assert_eq!(
                read_bag(&source, &here(&world, keep(resized))),
                None,
                "{size}"
            );
            assert_eq!(
                read_worn(&source, &here(&world, keep(resized))),
                None,
                "{size}"
            );
            let mut resized = *odd;
            resized.worn.as_mut().expect("laid above")[6].size = size;
            assert_eq!(
                read_worn(&source, &here(&world, keep(resized))),
                None,
                "{size}"
            );
            assert_eq!(source.cost(), Cost::default(), "{size}");
        }
    }

    #[test]
    fn the_image_may_start_anywhere() {
        for build in worn_builds() {
            let mut world = World::new(build);
            world.image_base = 0x7FF6_1234_0000;
            world.bag = vec![thing(1), gear(2)];
            world.worn[3] = Some(gear(3));
            let source = world.source();
            let located = here(&world, build);
            assert_eq!(read_bag(&source, &located), Some(whole_bag(&world)));
            assert_eq!(read_worn(&source, &located), Some(whole_worn(&world)));
            // The same memory behind a source that says the image starts
            // elsewhere: no record tells an item of an image there.
            let mut moved = FakeSource::new(IMAGE_BASE);
            world.lay_into(&mut moved);
            let said = without(&whole_bag(&world), &[0, 1]);
            assert_eq!(
                read_bag(&moved, &located),
                Some(said),
                "build {}",
                build.name
            );
            let said = without_piece(&whole_worn(&world), 3);
            assert_eq!(
                read_worn(&moved, &located),
                Some(said),
                "build {}",
                build.name
            );
            // An image so high that what tells an item would lie past the
            // end of memory: nothing is read.
            let mut top = FakeSource::new(u64::MAX - 0xFFF);
            world.lay_into(&mut top);
            top.count_anew();
            assert_eq!(read_bag(&top, &located), None, "build {}", build.name);
            assert_eq!(read_worn(&top, &located), None, "build {}", build.name);
            assert_eq!(top.cost(), Cost::default(), "build {}", build.name);
        }
    }

    /// A client like `world` whose record has only its first `fits` bytes
    /// below the end of memory. The rest lies from address 0 on, where the
    /// record would go on if addresses wrapped around. With the source comes
    /// the record's address.
    fn at_the_end(world: &World, fits: usize) -> (FakeSource, u64) {
        let mut world = world.clone();
        world.record = 0u64.wrapping_sub(fits as u64);
        let blocks = world.blocks();
        let (_, record) = blocks
            .iter()
            .find(|(addr, _)| *addr == world.record)
            .expect("the record is one of the blocks");
        assert!(record.len() > fits);
        let mut source = world.source();
        source.put(0, &record[fits..]);
        source.count_anew();
        (source, world.record)
    }

    #[test]
    fn addresses_near_the_top_do_not_wrap() {
        // Build 1108 keeps the bag's four numbers from 0xCB8 to 0xCD8 and
        // the eight worn addresses from 0xD18, 16 bytes apart.
        let newest = build("1108");
        let mut world = World::new(newest);
        world.bag = vec![thing(1), gear(2)];
        world.worn[0] = Some(gear(3));
        world.worn[7] = Some(dull(4));
        let read = |fits: usize| {
            let (source, base) = at_the_end(&world, fits);
            let located = Located {
                build: newest,
                base,
            };
            let found = (read_bag(&source, &located), read_worn(&source, &located));
            // No read was made where the record would go on from 0.
            assert!(!touched(&source, 0, 0x1_0000), "{fits:#x} bytes fit");
            found
        };
        // The record ends in the middle of the bag's four numbers.
        assert_eq!(read(0xCC8), (None, None));
        // It ends with the last of the four. The very last byte of memory
        // cannot be read, so that number cannot be read.
        assert_eq!(read(0xCD8), (None, None));
        // The four numbers fit, and no worn address does.
        assert_eq!(read(0xCE0), (Some(whole_bag(&world)), None));
        // All but the last worn address fit. The last would lie at the
        // address after the highest one, and there is none.
        assert_eq!(read(0xD88), (Some(whole_bag(&world)), None));
        // The last worn address ends with the very last byte of memory.
        assert_eq!(read(0xD90), (Some(whole_bag(&world)), None));
        let all = (Some(whole_bag(&world)), Some(whole_worn(&world)));
        assert_eq!(read(0xD98), all);
        // A record said to lie at the very top.
        let source = world.source();
        for base in [u64::MAX, u64::MAX - 7, u64::MAX - 15, u64::MAX - 0xCB7] {
            let located = Located {
                build: newest,
                base,
            };
            source.count_anew();
            assert_eq!(read_bag(&source, &located), None, "{base:#x}");
            assert_eq!(read_worn(&source, &located), None, "{base:#x}");
            assert_eq!(source.cost(), Cost::default(), "{base:#x}");
        }
    }

    /// A source that answers every read of `len` bytes with a wrong number
    /// of bytes: one zero byte more, or the last byte missing.
    struct Miscounting<'a> {
        inner: &'a FakeSource,
        len: usize,
        longer: bool,
    }

    impl Source for Miscounting<'_> {
        fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
            let mut bytes = self.inner.read(addr, len)?;
            if len == self.len && self.longer {
                bytes.push(0);
            } else if len == self.len {
                bytes.pop();
            }
            Some(bytes)
        }

        fn image_base(&self) -> u64 {
            self.inner.image_base()
        }
    }

    #[test]
    fn a_miscounting_source_does_no_harm() {
        for build in worn_builds() {
            let mut world = World::new(build);
            world.bag = vec![thing(1), gear(2)];
            world.worn[0] = Some(gear(3));
            let inner = world.source();
            let located = here(&world, build);
            let (all, all_worn) = (whole_bag(&world), whole_worn(&world));
            // A read is of 8 bytes (an address, or one of the bag's four
            // numbers), of 4, of 2 or of 1 (the fields of an item).
            for len in [8, 4, 2, 1] {
                let what = format!("build {}, reads of {len}", build.name);
                // One byte short. Without the eight-byte reads there is no
                // list. Without any of the others there is no item.
                let short = Miscounting {
                    inner: &inner,
                    len,
                    longer: false,
                };
                let (bag, worn) = match len {
                    8 => (None, None),
                    _ => (
                        Some(without(&all, &[0, 1])),
                        Some(without_piece(&all_worn, 0)),
                    ),
                };
                assert_eq!(read_bag(&short, &located), bag, "{what}");
                assert_eq!(read_worn(&short, &located), worn, "{what}");
                // One byte too many: only the bytes asked for count.
                let long = Miscounting {
                    inner: &inner,
                    len,
                    longer: true,
                };
                assert_eq!(read_bag(&long, &located), Some(all.clone()), "{what}");
                assert_eq!(read_worn(&long, &located), Some(all_worn), "{what}");
            }
        }
    }

    /// A client whose memory changes while it is read: the first `before`
    /// reads are answered from one client, every later read from another.
    /// It counts what it is asked for.
    struct Switching<'a> {
        first: &'a FakeSource,
        then: &'a FakeSource,
        before: usize,
        cost: Cell<Cost>,
    }

    impl<'a> Switching<'a> {
        fn new(first: &'a FakeSource, then: &'a FakeSource, before: usize) -> Switching<'a> {
            Switching {
                first,
                then,
                before,
                cost: Cell::new(Cost::default()),
            }
        }
    }

    impl Source for Switching<'_> {
        fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
            let asked = self.cost.get();
            let this = Cost {
                reads: 1,
                bytes: len,
            };
            self.cost.set(asked.plus(this));
            if asked.reads < self.before {
                self.first.read(addr, len)
            } else {
                self.then.read(addr, len)
            }
        }

        fn image_base(&self) -> u64 {
            self.first.image_base()
        }
    }

    #[test]
    fn a_bag_that_changes_is_not_kept() {
        for build in bag_builds() {
            let mut before = World::new(build);
            before.bag = (1..=6).map(thing).collect();
            let located = here(&before, build);
            let first = before.source();
            let whole = read_bag(&first, &located).expect("the bag before");
            assert_eq!(whole, whole_bag(&before));
            // The reads of the bag before, counted from 0: the four numbers,
            // then 20 for each item (its entry, its place and twice 9 of its
            // record), then from read 124 on each item's entry and place once
            // more, then from read 136 on the four numbers once more.
            let reads = first.cost().reads;
            assert_eq!(reads, 4 + 6 * 20 + 6 * 2 + 4);
            // The same client a moment later, in five ways.
            // One item was taken out of the middle: the last of the four
            // numbers is another.
            let mut fewer = before.clone();
            fewer.bag.remove(2);
            // One item was put in: the same number.
            let mut more = before.clone();
            more.bag.push(gear(7));
            // The list starts at another entry: the third of the four.
            let mut turned = before.clone();
            turned.bag_first = 3;
            // The game made a new list elsewhere, with other items in it:
            // the first of the four.
            let mut moved = before.clone();
            moved.heap += 0x10_0000;
            moved.bag = (11..=16).map(gear).collect();
            // The second item and the fifth traded places. The four numbers
            // are as they were. Only the two places hold other addresses:
            // they are read as reads 25 and 85, and once more as 127 and 133.
            let mut traded = first.clone();
            set(&mut traded, before.bag_place(1), before.bag_item(4));
            set(&mut traded, before.bag_place(4), before.bag_item(1));
            let after = read_bag(&traded, &located).expect("the bag after");
            assert_eq!(after.items[1], in_bag(&thing(5), 1));
            assert_eq!(after.items[4], in_bag(&thing(2), 4));
            // With each: the reads before which the change is noticed. They
            // run from the read after the first one that would have shown
            // the change, to the last one that shows it.
            let cases = [
                (fewer.source(), "one fewer", 4..=reads - 1),
                (more.source(), "one more", 4..=reads - 1),
                (turned.source(), "another first entry", 3..=reads - 2),
                (moved.source(), "a new list", 1..=reads - 4),
                (traded, "two traded places", 26..=133),
            ];
            for (then, what, noticed) in cases {
                let later = read_bag(&then, &located).expect("the bag after");
                // The change before each read in turn, and after the last.
                for at in 0..=reads {
                    let source = Switching::new(&first, &then, at);
                    let bag = read_bag(&source, &located);
                    let what = format!("build {}, {what} before read {at}", build.name);
                    // What comes out is the bag after, nothing, or the bag
                    // before: never items of both.
                    let said = match at {
                        at if at < *noticed.start() => Some(later.clone()),
                        at if at <= *noticed.end() => None,
                        _ => Some(whole.clone()),
                    };
                    assert_eq!(bag, said, "{what}");
                    assert!(source.cost.get().within(READ_BAG_MOST), "{what}");
                }
            }
        }
    }

    #[test]
    fn worn_pieces_that_change_are_not_kept() {
        for build in worn_builds() {
            let mut before = World::new(build);
            before.worn[1] = Some(gear(1));
            before.worn[3] = Some(thing(2));
            before.worn[6] = Some(dull(3));
            let located = here(&before, build);
            let first = before.source();
            let whole = read_worn(&first, &located).expect("the pieces before");
            assert_eq!(whole, whole_worn(&before));
            // The reads of the pieces before, counted from 0: the eight
            // addresses, then 24, 20 and 22 for the three pieces, then from
            // read 74 on the eight addresses once more.
            let reads = first.cost().reads;
            assert_eq!(reads, 8 + 24 + 20 + 22 + 8);
            // The same client a moment later, in three ways.
            // The piece at the fourth place was taken off.
            let mut off = before.clone();
            off.worn[3] = None;
            // A piece was put on at the sixth place.
            let mut on = before.clone();
            on.worn[5] = Some(gear(4));
            // The pieces at the second and the fourth place traded places.
            let mut traded = first.clone();
            set(&mut traded, worn_at(&before, 1), before.worn_item(3));
            set(&mut traded, worn_at(&before, 3), before.worn_item(1));
            // With each: the reads before which the change is noticed. The
            // address of place `p` is read as read `p`, and once more as
            // read `74 + p`.
            let cases = [
                (off.source(), "one taken off", 4..=77),
                (on.source(), "one put on", 6..=79),
                (traded, "two traded places", 2..=77),
            ];
            for (then, what, noticed) in cases {
                let later = read_worn(&then, &located).expect("the pieces after");
                assert_ne!(later, whole, "{what}");
                for at in 0..=reads {
                    let source = Switching::new(&first, &then, at);
                    let worn = read_worn(&source, &located);
                    let what = format!("build {}, {what} before read {at}", build.name);
                    // The pieces after, nothing, or the pieces before.
                    let said = match at {
                        at if at < *noticed.start() => Some(later),
                        at if at <= *noticed.end() => None,
                        _ => Some(whole),
                    };
                    assert_eq!(worn, said, "{what}");
                    assert!(source.cost.get().within(READ_WORN_MOST), "{what}");
                }
            }
        }
    }

    #[test]
    fn an_item_replaced_mid_read_is_not_kept() {
        for build in worn_builds() {
            // Two clients that differ in two records: the third item of the
            // bag, and the piece worn at the fifth place. Each record lies
            // where it lay and holds another item.
            let mut before = World::new(build);
            before.bag = (1..=5).map(thing).collect();
            before.worn[2] = Some(thing(6));
            before.worn[4] = Some(thing(7));
            let mut after = before.clone();
            after.bag[2] = thing(42);
            after.worn[4] = Some(thing(43));
            let located = here(&before, build);
            let (first, then) = (before.source(), after.source());
            let (old, new) = (whole_bag(&before), whole_bag(&after));
            assert_eq!(read_bag(&first, &located), Some(old.clone()));
            assert_eq!(read_bag(&then, &located), Some(new.clone()));
            let reads = first.cost().reads;
            assert_eq!(reads, 4 + 5 * 20 + 5 * 2 + 4);
            // Nothing that leads to the items changes, so every read gives a
            // bag. Of the third item's record, read 46 is what tells an
            // item, read 47 is the id and read 54 the last number. All of it
            // is read once more, as reads 55 to 63. From the first read of
            // the id to the last read the record must not change: the item is
            // the new one, not there, or the old one, and never numbers of
            // both.
            for at in 0..=reads {
                let source = Switching::new(&first, &then, at);
                let said = match at {
                    0..=47 => new.clone(),
                    48..=63 => without(&old, &[2]),
                    _ => old.clone(),
                };
                let what = format!("build {}, a change before read {at}", build.name);
                assert_eq!(read_bag(&source, &located), Some(said), "{what}");
            }
            // A record that stops being an item's while it is read, its id
            // as it was: what tells an item is read once more too.
            let gone = changed(&first, before.bag_item(2), 0);
            for at in 0..=reads {
                let source = Switching::new(&first, &gone, at);
                let said = match at {
                    0..=55 => without(&old, &[2]),
                    _ => old.clone(),
                };
                let what = format!("build {}, no item before read {at}", build.name);
                assert_eq!(read_bag(&source, &located), Some(said), "{what}");
            }
            // The worn pieces the same way. After the eight addresses come
            // 20 reads for the piece at the third place, then 20 for the
            // one at the fifth: read 28 is what tells an item and read 29
            // is the id, and all of it is read once more as reads 38 to 47.
            let (old, new) = (whole_worn(&before), whole_worn(&after));
            first.count_anew();
            assert_eq!(read_worn(&first, &located), Some(old));
            assert_eq!(read_worn(&then, &located), Some(new));
            let reads = first.cost().reads;
            assert_eq!(reads, 8 + 20 + 20 + 8);
            for at in 0..=reads {
                let source = Switching::new(&first, &then, at);
                let said = match at {
                    0..=29 => new,
                    30..=47 => without_piece(&old, 4),
                    _ => old,
                };
                let what = format!("build {}, a change before read {at}", build.name);
                assert_eq!(read_worn(&source, &located), Some(said), "{what}");
            }
            let gone = changed(&first, before.worn_item(4), 0);
            for at in 0..=reads {
                let source = Switching::new(&first, &gone, at);
                let said = match at {
                    0..=38 => without_piece(&old, 4),
                    _ => old,
                };
                let what = format!("build {}, no item before read {at}", build.name);
                assert_eq!(read_worn(&source, &located), Some(said), "{what}");
            }
        }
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

        /// A number below `limit`.
        fn below(&mut self, limit: u64) -> u64 {
            self.next() % limit
        }

        /// One of `choices`.
        fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
            choices[self.below(choices.len() as u64) as usize]
        }

        /// `len` bytes of any kind.
        fn bytes(&mut self, len: u64) -> Vec<u8> {
            (0..len).map(|_| self.next() as u8).collect()
        }
    }

    /// An item of some kind: gear or not, with the mark or not, now and
    /// then without an id or a type, its other numbers anything.
    fn arbitrary_item(arbitrary: &mut Arbitrary) -> WorldItem {
        let type_id = match arbitrary.below(8) {
            0 => 0,
            1 => arbitrary.next() >> arbitrary.below(64),
            2 => 1_000_000 + arbitrary.below(2_000_000),
            _ => {
                let family =
                    arbitrary.pick(&[111, 119, 120, 130, 150, 160, 181, 400, 599, 700, 900]);
                family * 1000 + arbitrary.below(1000)
            }
        };
        WorldItem {
            uid: match arbitrary.below(10) {
                0 => 0,
                _ => arbitrary.next() >> arbitrary.below(64),
            },
            type_id,
            plus: arbitrary.next(),
            dura: arbitrary.next(),
            max_dura: arbitrary.next(),
            socket1: arbitrary.next(),
            socket2: arbitrary.next(),
            enchant: arbitrary.next(),
            legendary_mark: arbitrary.pick(&[0, 0, 1, 1, 1, 2, 255]),
            legendary: arbitrary.next() >> arbitrary.below(64),
            effect: arbitrary.next(),
        }
    }

    /// A number of a kind that a count gone wrong may be.
    fn arbitrary_count(arbitrary: &mut Arbitrary) -> u64 {
        match arbitrary.below(10) {
            0 => 0,
            1 => 1,
            2 => 64,
            3 => 65,
            4 => 4096,
            5 => 4097,
            6 => arbitrary.next() >> arbitrary.below(64),
            7 => u64::MAX,
            _ => arbitrary.below(80),
        }
    }

    /// An address of a kind that a pointer gone wrong may hold: nothing,
    /// the top of memory, anything, or a place in or near what was laid.
    fn arbitrary_address(arbitrary: &mut Arbitrary, world: &World) -> u64 {
        let items = world.bag.len() as u64;
        // An item of the bag or a worn piece: those follow the bag's items.
        let item = world.bag_item(arbitrary.below(items + 8) as usize);
        match arbitrary.below(15) {
            0 => 0,
            1 => u64::MAX - arbitrary.below(64),
            2 => arbitrary.next(),
            3 => arbitrary.below(0x2_0000),
            4 | 5 => item,
            6 => item.wrapping_add(arbitrary.below(16)),
            7 => world.bag_place(arbitrary.below(items + 1) as usize),
            8 => world.bag_list().wrapping_add(8 * arbitrary.below(80)),
            9 => world.record.wrapping_add(8 * arbitrary.below(0x200)),
            10 => 0x7FFF_FFFF_0000 - 8 * arbitrary.below(4),
            11 => 0x7FFF_FFFF_0000 + 8 * arbitrary.below(4),
            12 => item ^ (1 << arbitrary.below(64)),
            13 => world.image_base.wrapping_add(u64::from(world.build.tell)),
            _ => world.holder,
        }
    }

    /// Makes one change of some kind to a made-up client: a byte replaced,
    /// a stretch that cannot be read, a number or an address that is wrong.
    fn arbitrary_change(arbitrary: &mut Arbitrary, source: &mut FakeSource, world: &World) {
        let build = &world.build;
        let items = world.bag.len() as u64;
        // An item of the bag or a worn piece: those follow the bag's items.
        let item = world.bag_item(arbitrary.below(items + 8) as usize);
        match arbitrary.below(10) {
            // One byte, anywhere in what was laid.
            0 | 1 => {
                let spans = source.spans();
                if !spans.is_empty() {
                    let (addr, len) = arbitrary.pick(&spans);
                    let at = addr + arbitrary.below(len as u64);
                    source.put(at, &arbitrary.bytes(1));
                }
            }
            // A stretch that can no longer be read.
            2 => {
                let spans = source.spans();
                if !spans.is_empty() {
                    let (addr, len) = arbitrary.pick(&spans);
                    let at = addr + arbitrary.below(len as u64);
                    source.cut(at, 1 + arbitrary.below(64) as usize);
                }
            }
            // One of the bag's four numbers.
            3 | 4 => {
                if let Some(bag) = build.bag {
                    let field = arbitrary.pick(&[bag.list, bag.list_len, bag.first, bag.count]);
                    let value = match arbitrary.below(3) {
                        0 => arbitrary_address(arbitrary, world),
                        _ => arbitrary_count(arbitrary),
                    };
                    let at = world.record.wrapping_add(u64::from(field.offset));
                    source.put(at, &value.to_le_bytes());
                }
            }
            // An entry of the bag's list, or what a place holds.
            5 => {
                let entry = world.bag_list().wrapping_add(8 * arbitrary.below(70));
                let place = world.bag_place(arbitrary.below(items + 1) as usize);
                let at = arbitrary.pick(&[entry, place]);
                let value = arbitrary_address(arbitrary, world);
                source.put(at, &value.to_le_bytes());
            }
            // What a worn place holds.
            6 => {
                if let Some(places) = build.worn {
                    let place = arbitrary.pick(&places);
                    let at = world.record.wrapping_add(u64::from(place.offset));
                    let value = arbitrary_address(arbitrary, world);
                    source.put(at, &value.to_le_bytes());
                }
            }
            // What tells an item, in one record.
            7 => {
                let image = world.image_base;
                let other = arbitrary.pick(table());
                let value = match arbitrary.below(4) {
                    0 => 0,
                    1 => arbitrary.next(),
                    2 => image.wrapping_add(u64::from(other.tell)),
                    _ => image.wrapping_add(u64::from(other.item.map_or(8, |item| item.tell))),
                };
                source.put(item, &value.to_le_bytes());
            }
            // One field of one item's record, with any bytes.
            _ => {
                if let Some(fields) = build.item {
                    let field = arbitrary.pick(&[
                        fields.uid,
                        fields.type_id,
                        fields.plus,
                        fields.dura,
                        fields.max_dura,
                        fields.socket1,
                        fields.socket2,
                        fields.enchant,
                        fields.legendary_mark,
                        fields.legendary,
                        fields.effect,
                    ]);
                    let at = item.wrapping_add(u64::from(field.offset));
                    source.put(at, &arbitrary.bytes(u64::from(field.size)));
                }
            }
        }
    }

    /// A made-up client of some kind: a whole client of some build with a
    /// bag of any size and some pieces worn, most of them with a few
    /// changes.
    fn arbitrary_image(arbitrary: &mut Arbitrary) -> (FakeSource, World) {
        let table = table();
        let build = &table[arbitrary.below(table.len() as u64) as usize];
        let mut world = World::new(build);
        world.image_base = match arbitrary.below(12) {
            0 => arbitrary.next(),
            1 => u64::MAX - arbitrary.below(0x200_0000),
            _ => IMAGE_BASE,
        };
        let items = match arbitrary.below(12) {
            0 => 0,
            1 => 64,
            2 => 65 + arbitrary.below(6),
            3 => 9 + arbitrary.below(55),
            _ => 1 + arbitrary.below(8),
        };
        world.bag = (0..items).map(|_| arbitrary_item(arbitrary)).collect();
        world.bag_first = arbitrary.next() >> arbitrary.below(64);
        for piece in &mut world.worn {
            if arbitrary.below(2) == 0 {
                *piece = Some(arbitrary_item(arbitrary));
            }
        }
        let mut source = world.source();
        for _ in 0..arbitrary.below(6) {
            arbitrary_change(arbitrary, &mut source, &world);
        }
        source.count_anew();
        (source, world)
    }

    /// Whether an address is one a program can have memory at, in plain
    /// steps of its own.
    fn plain_possible(addr: u64) -> bool {
        let too_low = addr < 65_536;
        let too_high = addr >= 140_737_488_289_792;
        !too_low && !too_high && addr & 7 == 0
    }

    /// The number a source holds at `addr`, `size` bytes long, for the
    /// sizes the table has.
    fn plain_number(source: &FakeSource, addr: u64, size: u32) -> Option<u64> {
        let bytes = source.read(addr, size as usize)?;
        match size {
            1 => Some(u64::from(*bytes.first()?)),
            2 => Some(u64::from(u16::from_le_bytes(bytes.try_into().ok()?))),
            4 => Some(u64::from(u32::from_le_bytes(bytes.try_into().ok()?))),
            8 => Some(u64::from_le_bytes(bytes.try_into().ok()?)),
            _ => None,
        }
    }

    /// The same reading of one item as the reader's, for a build of the
    /// table, in plain steps of its own.
    fn plain_item(source: &FakeSource, fields: &ItemFields, at: u64, worn: bool) -> Option<Item> {
        let tell = source.image_base().checked_add(u64::from(fields.tell))?;
        if word(source, at)? != tell {
            return None;
        }
        let number = |field: Field| {
            let addr = at.checked_add(u64::from(field.offset))?;
            plain_number(source, addr, field.size)
        };
        let uid = number(fields.uid)?;
        if uid == 0 {
            return None;
        }
        let type_id = number(fields.type_id)?;
        if type_id == 0 {
            return None;
        }
        let mut item = Item {
            uid,
            type_id,
            plus: number(fields.plus)?,
            dura: number(fields.dura)?,
            max_dura: number(fields.max_dura)?,
            socket1: number(fields.socket1)?,
            socket2: number(fields.socket2)?,
            enchant: number(fields.enchant)?,
            legendary: 0,
            effect: None,
            slot: None,
        };
        let family = type_id / 1000;
        let gear = type_id < 1_000_000
            && [
                (111, 118),
                (120, 121),
                (130, 139),
                (150, 152),
                (160, 160),
                (181, 199),
                (400, 599),
                (900, 900),
            ]
            .iter()
            .any(|(first, last)| *first <= family && family <= *last);
        if gear && number(fields.legendary_mark)? == 1 {
            item.legendary = number(fields.legendary)?;
        }
        if worn {
            item.effect = Some(number(fields.effect)?);
        }
        Some(item)
    }

    /// The same reading as [`read_bag`] for a build of the table and
    /// memory that does not change, in plain steps of its own.
    fn plain_bag(source: &FakeSource, located: &Located) -> Option<Bag> {
        let (bag, fields) = (located.build.bag?, located.build.item?);
        source.image_base().checked_add(u64::from(fields.tell))?;
        let mut four = Vec::new();
        for field in [bag.list, bag.list_len, bag.first, bag.count] {
            let addr = located.base.checked_add(u64::from(field.offset))?;
            four.push(plain_number(source, addr, field.size)?);
        }
        let (list, len, first, count) = (four[0], four[1], four[2], four[3]);
        if count > 64 || len > 4096 || count > len {
            return None;
        }
        if count > 0 && !plain_possible(list) {
            return None;
        }
        let mut found = Bag {
            items: Vec::new(),
            unreadable: Vec::new(),
        };
        for slot in 0..count {
            let index = ((u128::from(first) + u128::from(slot)) % u128::from(len)) as u64;
            let read = || {
                let place =
                    word(source, list + index * 8).filter(|place| plain_possible(*place))?;
                let at = word(source, place).filter(|at| plain_possible(*at))?;
                plain_item(source, &fields, at, false)
            };
            match read() {
                Some(item) => found.items.push(Item {
                    slot: Some(slot),
                    ..item
                }),
                None => found.unreadable.push(slot),
            }
        }
        Some(found)
    }

    /// The same reading as [`read_worn`] for a build of the table and
    /// memory that does not change, in plain steps of its own.
    fn plain_worn(source: &FakeSource, located: &Located) -> Option<Worn> {
        let (places, fields) = (located.build.worn?, located.build.item?);
        if places.iter().any(|place| place.grade == Grade::Guess) {
            return None;
        }
        source.image_base().checked_add(u64::from(fields.tell))?;
        let mut held = Vec::new();
        for place in places {
            let addr = located.base.checked_add(u64::from(place.offset))?;
            held.push(plain_number(source, addr, place.size)?);
        }
        let mut worn = Worn {
            pieces: [None; 8],
            unreadable: [false; 8],
        };
        for (place, at) in held.into_iter().enumerate() {
            if at == 0 {
                continue;
            }
            let piece = match plain_possible(at) {
                true => plain_item(source, &fields, at, true),
                false => None,
            };
            worn.pieces[place] = piece;
            worn.unreadable[place] = piece.is_none();
        }
        Some(worn)
    }

    /// What must hold of every bag that is read, whatever the memory held.
    fn check_bag(bag: &Bag, what: &str) {
        // No more than 64 slots. Each is an item or unreadable, not both.
        let slots = bag.items.len() + bag.unreadable.len();
        assert!(slots <= BAG_MOST, "{what}: {slots} slots");
        let mut seen: Vec<u64> = bag.items.iter().filter_map(|item| item.slot).collect();
        assert_eq!(
            seen.len(),
            bag.items.len(),
            "{what}: an item without a slot"
        );
        assert!(seen.windows(2).all(|pair| pair[0] < pair[1]), "{what}");
        assert!(
            bag.unreadable.windows(2).all(|pair| pair[0] < pair[1]),
            "{what}"
        );
        seen.extend(&bag.unreadable);
        seen.sort_unstable();
        assert_eq!(seen, (0..slots as u64).collect::<Vec<u64>>(), "{what}");
        for item in &bag.items {
            assert!(item.uid != 0 && item.type_id != 0, "{what}");
            assert_eq!(item.effect, None, "{what}");
        }
    }

    /// What must hold of all worn pieces that are read, whatever the memory
    /// held.
    fn check_worn(worn: &Worn, what: &str) {
        for (piece, unreadable) in worn.pieces.iter().zip(worn.unreadable) {
            assert!(piece.is_none() || !unreadable, "{what}");
            if let Some(piece) = piece {
                assert!(piece.uid != 0 && piece.type_id != 0, "{what}");
                assert!(piece.effect.is_some() && piece.slot.is_none(), "{what}");
            }
        }
    }

    #[test]
    fn arbitrary_images_stay_within_the_bound() {
        let mut arbitrary = Arbitrary(0x452_821E_638D_0137);
        let (mut bags, mut no_bags, mut items, mut lost) = (0, 0, 0, 0);
        let (mut worns, mut no_worns, mut pieces, mut lost_pieces) = (0, 0, 0, 0);
        for round in 0..5_000 {
            let (source, world) = arbitrary_image(&mut arbitrary);
            let own = build(world.build.name);
            // The record where it was laid, and a record said to lie at
            // some arbitrary place, of this build or of any.
            let anywhere = Located {
                build: match arbitrary.below(2) {
                    0 => own,
                    _ => &table()[arbitrary.below(table().len() as u64) as usize],
                },
                base: arbitrary_address(&mut arbitrary, &world),
            };
            for located in [here(&world, own), anywhere] {
                let what = format!("image {round}, {located:x?}");
                let plain = plain_bag(&source, &located);
                source.count_anew();
                let bag = read_bag(&source, &located);
                let cost = source.cost();
                assert!(cost.within(READ_BAG_MOST), "{what}: {cost:?}");
                assert_eq!(bag, plain, "{what}");
                match &bag {
                    Some(bag) => {
                        check_bag(bag, &what);
                        bags += 1;
                        items += bag.items.len();
                        lost += bag.unreadable.len();
                    }
                    None => no_bags += 1,
                }
                let plain = plain_worn(&source, &located);
                source.count_anew();
                let worn = read_worn(&source, &located);
                let cost = source.cost();
                assert!(cost.within(READ_WORN_MOST), "{what}: {cost:?}");
                assert_eq!(worn, plain, "{what}");
                match &worn {
                    Some(worn) => {
                        check_worn(worn, &what);
                        worns += 1;
                        pieces += worn.pieces.iter().flatten().count();
                        lost_pieces += worn.unreadable.iter().filter(|lost| **lost).count();
                    }
                    None => no_worns += 1,
                }
            }
            // One whole look at this client, when its record is found.
            source.count_anew();
            if let Some(found) = locate(&source) {
                let hero = read_hero(&source, &found);
                let bag = read_bag(&source, &found);
                let worn = read_worn(&source, &found);
                if let Some(hero) = &hero {
                    same_hero(&source, &found, hero);
                }
                let _ = (bag, worn);
            }
            assert!(source.cost().within(LOOK_MOST), "image {round}");
        }
        // The images were of every kind.
        let kinds = (
            bags,
            no_bags,
            items,
            lost,
            worns,
            no_worns,
            pieces,
            lost_pieces,
        );
        assert!(bags > 2_000 && no_bags > 2_000, "{kinds:?}");
        assert!(items > 5_000 && lost > 2_000, "{kinds:?}");
        assert!(worns > 2_000 && no_worns > 2_000, "{kinds:?}");
        assert!(pieces > 2_000 && lost_pieces > 1_000, "{kinds:?}");
    }

    #[test]
    fn a_changing_client_does_no_harm() {
        // Two arbitrary clients, and a change from one to the other before
        // some read: nothing panics, and the bounds hold.
        let mut arbitrary = Arbitrary(0x0BE5_466C_F34E_90C6);
        let (mut bags, mut worns) = (0, 0);
        for round in 0..2_000 {
            let (first, world) = arbitrary_image(&mut arbitrary);
            let then = match arbitrary.below(3) {
                // Another client altogether.
                0 => arbitrary_image(&mut arbitrary).0,
                // The same client with a few more changes.
                _ => {
                    let mut then = first.clone();
                    for _ in 0..1 + arbitrary.below(4) {
                        arbitrary_change(&mut arbitrary, &mut then, &world);
                    }
                    then
                }
            };
            let located = here(&world, build(world.build.name));
            let what = format!("image {round}");
            let source = Switching::new(&first, &then, arbitrary.below(120) as usize);
            if let Some(bag) = read_bag(&source, &located) {
                check_bag(&bag, &what);
                bags += 1;
            }
            assert!(source.cost.get().within(READ_BAG_MOST), "{what}");
            let source = Switching::new(&first, &then, arbitrary.below(60) as usize);
            if let Some(worn) = read_worn(&source, &located) {
                check_worn(&worn, &what);
                worns += 1;
            }
            assert!(source.cost.get().within(READ_WORN_MOST), "{what}");
        }
        assert!(bags > 200 && worns > 200, "{bags} bags, {worns} worn lists");
    }
}
