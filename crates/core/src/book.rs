//! The book: what is known of each character, and how the game's messages
//! change it.
//!
//! A [`Book`] belongs to one Windows user. It holds that person's own
//! characters, at most [`MAX_CHARACTERS`]. A character is known by its id.
//! Its name and its level are things that can change.
//!
//! What is known of a character is kept in sections. Three come from looks at
//! the game client's memory: the worn pieces, the bag and the silver. The
//! others come from the game's messages:
//!
//! | section | what it holds | the messages that fill it |
//! |---|---|---|
//! | a warehouse, one for a map | its items and its capacity | a list, a deposit, a withdrawal |
//! | the warehouse gold | one amount for all warehouses | the gold of the warehouse |
//! | the Treasure Bank | how many Meteors and DragonBalls | what the bank's keeper says |
//! | the Compose Bank | an amount for each of 21 categories | the bank's whole list |
//!
//! [`kinds::event`](crate::kinds::event) reads one message into events.
//! [`Book::feed`] takes the events of one message, with the time at which the
//! message was read. [`Book::look`] takes one look at memory, and says which
//! looks are believed. The book has no clock of its own. Every time is a number
//! that the caller passes in, in Unix seconds.
//!
//! ```
//! use ccomem_core::book::{Book, Seen};
//! use ccomem_core::kinds::Event;
//!
//! // A look at memory showed Alpha, with 250 silver.
//! let seen = Seen {
//!     uid: 1_000_001,
//!     name: String::from("Alpha"),
//!     level: 70,
//!     silver: Some(250),
//!     map_id: Some(1002),
//!     bag: None,
//!     bag_holes: 0,
//!     worn: None,
//!     worn_holes: [false; 8],
//! };
//! let mut book = Book::new();
//! // The first look alone shows nothing. The second one agrees with it.
//! assert!(!book.look(&seen, 1_900_000_000));
//! assert!(book.look(&seen, 1_900_000_002));
//!
//! // A message said how much gold Alpha's warehouses hold.
//! let events = [Event::WarehouseGold { amount: 3_900 }];
//! assert!(book.feed(1_000_001, &events, 1_900_000_005, Some(1002), false));
//!
//! let alpha = book.character(1_000_001).expect("Alpha is in the book");
//! let gold = alpha.warehouse_gold().expect("the gold is known now");
//! assert_eq!((gold.amount, gold.ts), (3_900, 1_900_000_005));
//! assert_eq!(book.rev(), 2);
//! ```
//!
//! # The rules
//!
//! - **Who is in the book.** Two looks in a row that agree let a character
//!   in. Events for a character that is not in the book are dropped. Nothing
//!   waits for it. A character that the person skips is not in the book.
//! - **Backlog.** A message that already sat in the game's buffer when the
//!   reader started changes nothing. Nobody knows when it came, or where the
//!   character stood then.
//! - **A warehouse belongs to a map.** A list does not say which warehouse
//!   it is. It is filed under the map that the character stands on: the one
//!   that comes with the message, or else the one of the last good look. With
//!   no map known the list is not kept.
//! - **The open warehouse.** The list that came last says which warehouse is
//!   open. A deposit puts its item into that one, and a withdrawal takes its
//!   item out of it. [`Book::feed`] says what happens when no list came.
//! - **The Treasure Bank.** A bare count line is the bank's only after the
//!   first line of the bank's menu, in the same dialog. A whole sentence
//!   with a total counts wherever it comes.
//! - **Times.** The `ts` of a section that messages fill is the time of the
//!   message that last stated it. A message that says what the book already
//!   holds moves the time, and that is no change. The `ts` of the worn
//!   pieces, the bag and the silver is the time of their last change: looks
//!   come all the time, and most show nothing new.
//! - **Changes.** [`Book::rev`] rises by one with every change of content.
//!   The times are not content.
//! - **Bounds.** Every list has a largest length. The constants of this
//!   module say them. No number in the book is above [`MAX_NUMBER`]. An
//!   event that holds a larger number is not believed and changes nothing.
//!
//! No input makes a function of this module panic.

use std::collections::{BTreeMap, BTreeSet};

use crate::kinds::{Event, ItemRec, Treasure, COMPOSE_CATEGORIES};

mod carried;

pub use carried::Seen;
use carried::{LastLook, Notes};

/// The most characters that one book holds. When one more comes, one without
/// a warehouse or a bank leaves, or the new one stays out.
pub const MAX_CHARACTERS: usize = 64;

/// The longest name that a character can have, counted in `char`s.
pub const MAX_NAME: usize = 32;

/// The most warehouses that the book keeps for one character. When a list
/// comes for one more, the one whose list is the oldest leaves.
pub const MAX_WAREHOUSES: usize = 16;

/// The most items that the book keeps of one warehouse. A list that is
/// longer is cut at its end.
pub const MAX_WAREHOUSE_ITEMS: usize = 200;

/// The most items that the book keeps of all warehouses of all characters
/// together. When there are more, the warehouse whose list is the oldest
/// leaves. So the book always fits into one answer of the local API, and its
/// file stays small.
pub const MAX_STORED_ITEMS: usize = 20_000;

/// The most items that the book keeps of a bag. A longer one is cut at its
/// end.
pub const MAX_BAG: usize = 64;

/// The places where a character can wear a piece: head, necklace, armor,
/// right hand, left hand, ring, bottle, boots.
pub const WORN_PLACES: usize = 8;

/// The most characters that can be on the list of those to skip.
pub const MAX_SKIPPED: usize = 1024;

/// The largest number that the book holds: 2^53 - 1. Every number of the
/// book can be written into JSON and read back the same. Ids, amounts and
/// times all keep to it.
pub const MAX_NUMBER: u64 = (1 << 53) - 1;

/// One item in the book. Each field is a number. The book has no names of
/// items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    /// The id of this one item.
    pub uid: u64,
    /// The item type number: what kind of item it is. 0 when a deposit named
    /// the item by its id alone.
    pub kind: u64,
    /// The "plus" of the item.
    pub plus: u64,
    /// How much durability is left.
    pub dura: u64,
    /// The durability of the item when it is whole.
    pub max_dura: u64,
    /// The number of the first socket.
    pub socket1: u64,
    /// The number of the second socket.
    pub socket2: u64,
    /// The enchant number.
    pub enchant: u64,
    /// The legendary id, 0 for none. A warehouse message does not say it. So
    /// an item of a warehouse has the one that the book knew of this same
    /// item before, and 0 when it knew none.
    pub legendary: u64,
}

impl From<ItemRec> for Item {
    /// The item of a record: every number as it is. The effect is no part of
    /// it: only a worn piece has one, see [`Piece`].
    fn from(record: ItemRec) -> Item {
        Item {
            uid: record.uid,
            kind: record.kind,
            plus: record.plus,
            dura: record.dura,
            max_dura: record.max_dura,
            socket1: record.socket1,
            socket2: record.socket2,
            enchant: record.enchant,
            legendary: record.legendary,
        }
    }
}

/// One worn piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    /// The piece as an item.
    pub item: Item,
    /// The number of the effect that the piece has, 0 for none.
    pub effect: u64,
}

impl From<ItemRec> for Piece {
    fn from(record: ItemRec) -> Piece {
        Piece {
            item: Item::from(record),
            effect: record.effect,
        }
    }
}

/// What a character wears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Worn {
    /// When the pieces last changed.
    pub ts: u64,
    /// The piece at each place: head, necklace, armor, right hand, left
    /// hand, ring, bottle, boots. `None` where nothing is worn.
    pub pieces: [Option<Piece>; WORN_PLACES],
}

/// What a character has in the bag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bag {
    /// When the items last changed.
    pub ts: u64,
    /// The items in the order of the bag, at most [`MAX_BAG`]. The place of
    /// an item in this list, counted from 0, is its slot.
    pub items: Vec<Item>,
}

/// A number, and a time: when a message last said it, or for the silver that
/// a character carries, when it last changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Amount {
    /// The number: an amount of gold or silver, or a count.
    pub amount: u64,
    /// The time.
    pub ts: u64,
}

/// The warehouse that a character has on one map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warehouse {
    /// The time of the message that last stated this warehouse: a list, a
    /// deposit, or a withdrawal that took something out.
    pub ts: u64,
    /// How many items the warehouse can hold, as its last list said. `None`
    /// when the list did not say.
    pub capacity: Option<u32>,
    /// The time of the last whole list.
    pub listed: u64,
    /// The items in the order of the list, at most [`MAX_WAREHOUSE_ITEMS`].
    /// The place of an item in this list, counted from 0, is its slot.
    pub items: Vec<Item>,
}

impl Warehouse {
    /// The id of the warehouse's keeper. It is always 0: no message that
    /// this program reads says who the keeper is.
    pub fn npc(&self) -> u64 {
        0
    }
}

/// The two counts of the Treasure Bank. A count is `None` until the bank
/// said it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreasureBank {
    /// The time of the message that last said one of the two counts.
    pub ts: u64,
    /// How many Meteors the bank holds.
    pub meteors: Option<Amount>,
    /// How many DragonBalls the bank holds.
    pub dragonballs: Option<Amount>,
}

/// What the Compose Bank holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComposeBank {
    /// The time of the bank's last list.
    pub ts: u64,
    /// The amount of each category: the 21 of [`COMPOSE_CATEGORIES`], each
    /// once, in that order.
    pub amounts: [(u32, u64); COMPOSE_CATEGORIES.len()],
}

/// The time that the book puts down for `now`. A time that does not fit is
/// taken as the largest number.
fn time(now: u64) -> u64 {
    now.min(MAX_NUMBER)
}

/// Whether a character can have this name: at most [`MAX_NAME`] `char`s, not
/// blank, and none of them a control character.
pub(crate) fn possible_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().nth(MAX_NAME).is_none()
        && !name.chars().any(char::is_control)
}

/// Which warehouse a deposit or a withdrawal changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Open {
    /// No list has come yet, or messages were missed since. Then it is the
    /// warehouse that the book already has for the map that the character
    /// stands on.
    #[default]
    NoList,
    /// The warehouse of this map: its list came last.
    On(u32),
    /// A list came that could not be filed under a map, or that was not
    /// believed. The open warehouse is not in the book.
    NotKept,
}

/// One character of the book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Character {
    pub(crate) uid: u64,
    pub(crate) name: String,
    pub(crate) level: u32,
    pub(crate) seen: u64,
    pub(crate) worn: Option<Worn>,
    pub(crate) bag: Option<Bag>,
    pub(crate) silver: Option<Amount>,
    pub(crate) warehouses: BTreeMap<u32, Warehouse>,
    pub(crate) warehouse_gold: Option<Amount>,
    pub(crate) treasure_bank: Option<TreasureBank>,
    pub(crate) compose_bank: Option<ComposeBank>,
    /// Not content: which warehouse is open.
    open: Open,
    /// Not content: the first line of the Treasure Bank's menu came, and the
    /// dialog has not ended since.
    in_bank_menu: bool,
    /// Not content: what the guards of the looks remember.
    notes: Notes,
}

impl Character {
    /// A character of which nothing but the look at it is known.
    pub(crate) fn new(uid: u64, name: &str, level: u32, seen: u64) -> Character {
        Character {
            uid,
            name: name.to_owned(),
            level,
            seen,
            worn: None,
            bag: None,
            silver: None,
            warehouses: BTreeMap::new(),
            warehouse_gold: None,
            treasure_bank: None,
            compose_bank: None,
            open: Open::NoList,
            in_bank_menu: false,
            notes: Notes::default(),
        }
    }

    /// The id of the character. It never changes.
    pub fn uid(&self) -> u64 {
        self.uid
    }

    /// The name of the character, at most [`MAX_NAME`] `char`s long.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The level of the character.
    pub fn level(&self) -> u32 {
        self.level
    }

    /// When the character was last looked at well.
    pub fn seen(&self) -> u64 {
        self.seen
    }

    /// What the character wears. `None` until a look showed it.
    pub fn worn(&self) -> Option<Worn> {
        self.worn
    }

    /// What the character has in the bag. `None` until a look showed it.
    pub fn bag(&self) -> Option<&Bag> {
        self.bag.as_ref()
    }

    /// The silver that the character carries. `None` until a look showed it.
    pub fn silver(&self) -> Option<Amount> {
        self.silver
    }

    /// The warehouses of the character, each with the id of its map, from
    /// the smallest map id up. At most [`MAX_WAREHOUSES`].
    pub fn warehouses(&self) -> impl Iterator<Item = (u32, &Warehouse)> {
        self.warehouses
            .iter()
            .map(|(&map, warehouse)| (map, warehouse))
    }

    /// The warehouse on the map with this id, when the book has it.
    pub fn warehouse(&self, map_id: u32) -> Option<&Warehouse> {
        self.warehouses.get(&map_id)
    }

    /// The gold of the character's warehouses. It is one amount for all of
    /// them. `None` until a message said it.
    pub fn warehouse_gold(&self) -> Option<Amount> {
        self.warehouse_gold
    }

    /// The counts of the Treasure Bank. `None` until the bank said one.
    pub fn treasure_bank(&self) -> Option<TreasureBank> {
        self.treasure_bank
    }

    /// What the Compose Bank holds. `None` until its list came.
    pub fn compose_bank(&self) -> Option<ComposeBank> {
        self.compose_bank
    }

    /// Takes one event of a live message. `map` is the map that the
    /// character stands on, when it is known. The answer says whether the
    /// content changed.
    fn take(&mut self, event: &Event, now: u64, map: Option<u32>) -> bool {
        match event {
            Event::WarehouseListed { capacity, items } => {
                self.take_list(map, *capacity, items, now)
            }
            Event::WarehouseDeposit { uid, item } => self.take_deposit(map, *uid, *item, now),
            Event::WarehouseWithdraw { uid } => self.take_withdrawal(map, *uid, now),
            Event::WarehouseGold { amount } => stated(&mut self.warehouse_gold, *amount, now),
            Event::DialogBegins | Event::DialogEnds => {
                self.in_bank_menu = false;
                false
            }
            Event::BankMenu => {
                self.in_bank_menu = true;
                false
            }
            // A bare count line can be another NPC's. Outside the bank's
            // menu it is dropped.
            Event::BankCount { which, total } => {
                self.in_bank_menu && self.take_count(*which, *total, now)
            }
            Event::BankSaid { which, total } => self.take_count(*which, *total, now),
            Event::ComposeBank { amounts } => self.take_amounts(amounts, now),
            Event::BagItemGone { .. } | Event::Silver { .. } => false,
        }
    }

    /// The legendary id of every item that the book knows with one: in the
    /// bag, worn, or in a warehouse. The id of an item is its own, and which
    /// legendary piece it is never changes.
    fn legendary_ids(&self) -> BTreeMap<u64, u64> {
        let bag = self.bag.iter().flat_map(|bag| &bag.items);
        let pieces = self
            .worn
            .iter()
            .flat_map(|worn| worn.pieces.iter().flatten());
        let stored = self.warehouses.values().flat_map(|kept| &kept.items);
        let items = bag.chain(pieces.map(|piece| &piece.item)).chain(stored);
        let legendary = items.filter(|item| item.legendary != 0);
        legendary.map(|item| (item.uid, item.legendary)).collect()
    }

    /// A whole list came. It is filed under the map that the character
    /// stands on, and that warehouse is the open one from now on.
    fn take_list(
        &mut self,
        map: Option<u32>,
        capacity: Option<u32>,
        items: &[ItemRec],
        now: u64,
    ) -> bool {
        let Some(map) = map else {
            // No map is known, so this list has no place, and it is not
            // kept. A warehouse is passed on under the id of its map, and
            // this program does not send what it cannot place.
            //
            // The list still tells which warehouse is open now: the one
            // that it lists, and the book does not have that one. What goes
            // into it or comes out of it must not be put down for another
            // warehouse.
            self.open = Open::NotKept;
            return false;
        };
        self.open = Open::On(map);
        let known = self.legendary_ids();
        let items: Vec<Item> = items
            .iter()
            .take(MAX_WAREHOUSE_ITEMS)
            .map(|&record| with_legendary(Item::from(record), &known))
            .collect();
        let known = self.warehouses.get(&map);
        let changed = known.is_none_or(|known| known.capacity != capacity || known.items != items);
        if known.is_none() && self.warehouses.len() >= MAX_WAREHOUSES {
            // There is no room for one more warehouse, so the one whose
            // list is the oldest leaves. Of lists as old as each other, the
            // first one is found: the one with the smallest map id.
            let oldest = self.warehouses.iter().min_by_key(|(_, kept)| kept.listed);
            if let Some(oldest) = oldest.map(|(&map, _)| map) {
                self.warehouses.remove(&oldest);
            }
        }
        let listed = Warehouse {
            ts: now,
            capacity,
            listed: now,
            items,
        };
        self.warehouses.insert(map, listed);
        changed
    }

    /// One item went into the open warehouse. The record of the item says
    /// what it is. Without a record only its id is known, and its type is
    /// 0.
    fn take_deposit(
        &mut self,
        map: Option<u32>,
        uid: u64,
        item: Option<ItemRec>,
        now: u64,
    ) -> bool {
        let item = match item {
            Some(record) => Item::from(record),
            None if uid != 0 => Item {
                uid,
                kind: 0,
                plus: 0,
                dura: 0,
                max_dura: 0,
                socket1: 0,
                socket2: 0,
                enchant: 0,
                legendary: 0,
            },
            None => return false,
        };
        let item = with_legendary(item, &self.legendary_ids());
        let Some(open) = self.open_warehouse(map) else {
            return false;
        };
        let mut items: Vec<Item> = open
            .items
            .iter()
            .copied()
            .filter(|kept| kept.uid != item.uid)
            .collect();
        items.push(item);
        // A full warehouse takes no further item: the list is cut at its
        // end.
        items.truncate(MAX_WAREHOUSE_ITEMS);
        let changed = items != open.items;
        open.items = items;
        open.ts = now;
        changed
    }

    /// One item went out of the open warehouse. When no item there has
    /// this id, the message stated nothing, and not even the time moves.
    fn take_withdrawal(&mut self, map: Option<u32>, uid: u64, now: u64) -> bool {
        let Some(open) = self.open_warehouse(map) else {
            return false;
        };
        let before = open.items.len();
        open.items.retain(|kept| kept.uid != uid);
        if open.items.len() == before {
            return false;
        }
        open.ts = now;
        true
    }

    /// The warehouse that a deposit or a withdrawal changes, when the book
    /// has it.
    fn open_warehouse(&mut self, map: Option<u32>) -> Option<&mut Warehouse> {
        let place = match self.open {
            Open::On(listed) => Some(listed),
            Open::NoList => map,
            Open::NotKept => None,
        }?;
        self.warehouses.get_mut(&place)
    }

    /// The Treasure Bank said how many of one treasure it holds.
    fn take_count(&mut self, which: Treasure, total: u64, now: u64) -> bool {
        let known = self.treasure_bank;
        let mut bank = TreasureBank {
            ts: now,
            meteors: known.and_then(|known| known.meteors),
            dragonballs: known.and_then(|known| known.dragonballs),
        };
        let count = match which {
            Treasure::Meteors => &mut bank.meteors,
            Treasure::DragonBalls => &mut bank.dragonballs,
        };
        let changed = stated(count, total, now);
        self.treasure_bank = Some(bank);
        changed
    }

    /// The Compose Bank's whole list came. It replaces all 21 amounts.
    fn take_amounts(&mut self, pairs: &[(u32, u64)], now: u64) -> bool {
        let amounts = COMPOSE_CATEGORIES.map(|category| {
            let last = pairs.iter().rev().find(|pair| pair.0 == category);
            (category, last.map_or(0, |pair| pair.1))
        });
        let changed = self.compose_bank.map(|bank| bank.amounts) != Some(amounts);
        self.compose_bank = Some(ComposeBank { ts: now, amounts });
        changed
    }
}

/// An item as a warehouse message describes it, with the legendary id that
/// is known of it: the message does not say one.
fn with_legendary(mut item: Item, known: &BTreeMap<u64, u64>) -> Item {
    if item.legendary == 0 {
        item.legendary = known.get(&item.uid).copied().unwrap_or(0);
    }
    item
}

/// Puts down a number that a message said, with the time of the message.
/// The answer says whether it is another number than before, or the first
/// one.
fn stated(known: &mut Option<Amount>, amount: u64, now: u64) -> bool {
    let changed = known.map(|known| known.amount) != Some(amount);
    *known = Some(Amount { amount, ts: now });
    changed
}

/// Whether every number of a record is one that the book can hold.
fn record_fits(record: &ItemRec) -> bool {
    let numbers = [
        record.uid,
        record.kind,
        record.plus,
        record.dura,
        record.max_dura,
        record.socket1,
        record.socket2,
        record.enchant,
        record.legendary,
        record.effect,
    ];
    numbers.into_iter().all(|number| number <= MAX_NUMBER)
}

/// Whether an event can be believed. An event that would put numbers into
/// the book is not believed when one of its numbers is above
/// [`MAX_NUMBER`]. The book holds no such number, and it makes no smaller
/// number of one.
fn believable(event: &Event) -> bool {
    let fits = |number: u64| number <= MAX_NUMBER;
    match event {
        Event::WarehouseListed { items, .. } => items.iter().all(record_fits),
        Event::WarehouseDeposit { uid, item } => {
            fits(*uid) && item.as_ref().is_none_or(record_fits)
        }
        Event::WarehouseGold { amount } => fits(*amount),
        Event::BankCount { total, .. } | Event::BankSaid { total, .. } => fits(*total),
        Event::ComposeBank { amounts } => amounts.iter().all(|pair| fits(pair.1)),
        // The others put no number into the content of the book, so there
        // is nothing to look at.
        Event::WarehouseWithdraw { .. }
        | Event::BagItemGone { .. }
        | Event::Silver { .. }
        | Event::DialogBegins
        | Event::DialogEnds
        | Event::BankMenu => true,
    }
}

/// What is known of the characters of one Windows user.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Book {
    pub(crate) characters: BTreeMap<u64, Character>,
    rev: u64,
    /// The ids of the characters to skip.
    skipped: BTreeSet<u64>,
    /// Not content: the last look at each game client.
    last_looks: BTreeMap<u32, LastLook>,
}

impl Book {
    /// A book with no character in it.
    pub fn new() -> Book {
        Book::default()
    }

    /// A number that rises by one with every change of the book's content.
    /// It starts at 0. A time that moves on is no change of content.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// The characters of the book, from the smallest id up. At most
    /// [`MAX_CHARACTERS`].
    pub fn characters(&self) -> impl Iterator<Item = &Character> {
        self.characters.values()
    }

    /// The character with this id, when it is in the book.
    pub fn character(&self, uid: u64) -> Option<&Character> {
        self.characters.get(&uid)
    }

    /// Puts down who a believed look showed: the id, the name and the level,
    /// at the time `now`. A character that is not in the book yet is let in,
    /// and when the book is full another one leaves, or the new one stays
    /// out.
    ///
    /// Gives `true` when the content of the book changed. A look that shows
    /// what the book holds moves only the time [`Character::seen`]. An id or
    /// a name that cannot be one changes nothing.
    fn admit(&mut self, uid: u64, name: &str, level: u32, now: u64) -> bool {
        if uid == 0 || uid > MAX_NUMBER || !possible_name(name) {
            return false;
        }
        let now = time(now);
        if let Some(character) = self.characters.get_mut(&uid) {
            character.seen = now;
            if character.name == name && character.level == level {
                return false;
            }
            character.name = name.to_owned();
            character.level = level;
        } else {
            if self.characters.len() >= MAX_CHARACTERS && !self.make_room() {
                return false;
            }
            self.characters
                .insert(uid, Character::new(uid, name, level, now));
        }
        self.rev = self.rev.saturating_add(1);
        true
    }

    /// Lets one character leave. What a look shows comes back with the next
    /// look. A warehouse or a bank comes back only when the person opens it
    /// again. So only a character without one leaves: the one that was not
    /// seen for the longest time. Gives `false` when there is none.
    fn make_room(&mut self) -> bool {
        let bare = |character: &&Character| {
            character.warehouses.is_empty()
                && character.treasure_bank.is_none()
                && character.compose_bank.is_none()
        };
        let bare = self.characters.values().filter(bare);
        let leaves = bare.min_by_key(|kept| kept.seen).map(Character::uid);
        leaves.is_some_and(|uid| self.characters.remove(&uid).is_some())
    }

    /// How many items the warehouses of all characters hold together.
    pub(crate) fn stored_items(&self) -> usize {
        let characters = self.characters.values();
        let warehouses = characters.flat_map(|character| character.warehouses.values());
        warehouses.map(|warehouse| warehouse.items.len()).sum()
    }

    /// Keeps to [`MAX_STORED_ITEMS`]: the oldest lists leave.
    fn drop_oldest_lists(&mut self) {
        while self.stored_items() > MAX_STORED_ITEMS {
            let lists = self.characters.values().flat_map(|character| {
                let warehouses = character.warehouses.iter();
                warehouses.map(|(&map, kept)| (kept.listed, character.uid, map))
            });
            let Some((_, uid, map)) = lists.min() else {
                return;
            };
            if let Some(character) = self.characters.get_mut(&uid) {
                character.warehouses.remove(&map);
            }
        }
    }

    /// Takes the events of one message of the character `uid`.
    ///
    /// `now` is the time at which the message was read. `map_id` is the map
    /// that the character stands on, when the caller knows it. With `None` it
    /// is the map of the last good look. Only the messages of a warehouse
    /// need it, and 0 is no map. `backlog` says that
    /// the message is older than the reader's own start.
    ///
    /// Gives `true` when the content of the book changed.
    ///
    /// A backlog message changes nothing. Events for a character that is not
    /// in the book change nothing either, and nothing of them is kept for
    /// later. An event with a number above [`MAX_NUMBER`] is not believed:
    /// it changes no content.
    ///
    /// What the events do:
    ///
    /// - **A whole list** replaces the list of the warehouse on `map_id`,
    ///   with its capacity, and makes that warehouse the open one. The first
    ///   [`MAX_WAREHOUSE_ITEMS`] items are kept. With no map known the list
    ///   has no place, and it is not kept: this program does not send what
    ///   it cannot place. The open warehouse is then one that the book does
    ///   not have, until the next list. The same holds for a list that is
    ///   not believed. A character has at most [`MAX_WAREHOUSES`] warehouses,
    ///   and all of them together hold at most [`MAX_STORED_ITEMS`] items.
    ///   When there are more, the one whose list is the oldest leaves.
    /// - **A deposit** puts its item at the end of the open warehouse. An
    ///   item with the same id that is there already is taken out first. A
    ///   full warehouse takes no further item.
    /// - **A withdrawal** takes every item with its id out of the open
    ///   warehouse. When there is none, nothing changes, and no time moves.
    /// - **While no list has come**, or none since messages were missed, the
    ///   open warehouse is the one that the
    ///   book already has for `map_id`. When it has none there, a deposit
    ///   or a withdrawal changes nothing: one item is not a list, so the
    ///   book starts no warehouse from it.
    /// - **The gold of the warehouse** replaces the amount.
    /// - **A dialog's beginning and its end** end the Treasure Bank's menu.
    ///   **The menu's first line** begins it. **A bare count** is taken
    ///   while the menu goes on, and dropped otherwise. **A sentence with a
    ///   total** is always taken. The book does no sums: the number that
    ///   the bank says takes the place of the count.
    /// - **The Compose Bank's list** replaces all 21 amounts. A category
    ///   that the list does not name is 0. Of a category that it names
    ///   twice, the last amount counts. A category that is none of the 21
    ///   is dropped.
    /// - What the server says about the silver and about an item that left
    ///   the bag changes no content. It is remembered, because a look that
    ///   shows no silver or an empty bag is judged by it.
    ///
    /// An event that says something of a section sets the `ts` of that
    /// section to `now`, also when it says what the book already holds.
    /// That alone is no change of content.
    pub fn feed(
        &mut self,
        uid: u64,
        events: &[Event],
        now: u64,
        map_id: Option<u32>,
        backlog: bool,
    ) -> bool {
        if backlog {
            return false;
        }
        let Some(character) = self.characters.get_mut(&uid) else {
            return false;
        };
        let now = time(now);
        let map = map_id.or(character.notes.map).filter(|&map| map != 0);
        let mut changed = false;
        for event in events {
            if !believable(event) {
                if matches!(event, Event::WarehouseListed { .. }) {
                    // Another warehouse is open now, and the book does not
                    // have its list.
                    character.open = Open::NotKept;
                }
                continue;
            }
            character.note(event, now);
            if character.take(event, now, map) {
                self.rev = self.rev.saturating_add(1);
                changed = true;
            }
        }
        if changed {
            self.drop_oldest_lists();
        }
        changed
    }

    /// Says that some messages of the character `uid` were missed. A dialog
    /// may have ended unseen. So the Treasure Bank's menu no longer goes on:
    /// a bare count is dropped until the menu's first line comes again.
    ///
    /// Another warehouse may have been opened unseen as well. Until the next
    /// list, a deposit or a withdrawal belongs to the warehouse on the map
    /// that the character stands on, when the book has one there. This
    /// changes no content.
    pub fn messages_missed(&mut self, uid: u64) {
        if let Some(character) = self.characters.get_mut(&uid) {
            character.in_bank_menu = false;
            if let Open::On(_) = character.open {
                character.open = Open::NoList;
            }
        }
    }

    /// Says that the game client of the character `uid` is gone: it was
    /// closed, or it can no longer be read. What the book knew only from
    /// the order of that client's messages and looks is forgotten: which
    /// warehouse is open, that the Treasure Bank's menu goes on, the map, a
    /// first look that waits for its second, and what the game said about the
    /// bag and the silver.
    ///
    /// This changes no content. The sections of the character stay. When a
    /// second client was left open with the same character, it is not
    /// believed now either: see [`Book::look_from`].
    pub fn client_gone(&mut self, uid: u64) {
        self.forget_client(uid);
        if let Some(character) = self.characters.get_mut(&uid) {
            character.open = Open::NoList;
            character.in_bank_menu = false;
            character.notes.end_client();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds;
    use crate::pb::{self, Value};

    /// The characters of these tests.
    const ALPHA: u64 = 3_300_417;
    const BRAVO: u64 = 3_300_985;
    const CHARLIE: u64 = 3_301_122;

    /// The time of a test's first message.
    const T: u64 = 1_900_000_000;

    /// Three maps. The tests put a warehouse on the first two.
    const MAP_A: u32 = 1002;
    const MAP_B: u32 = 1020;
    const MAP_C: u32 = 1508;

    const METEORS: Treasure = Treasure::Meteors;
    const DRAGONBALLS: Treasure = Treasure::DragonBalls;

    /// The first line of the Treasure Bank's menu, as the game writes it.
    const MENU_LINE: &str = "You may deposit an unlimited amount of Meteors and DragonBalls.";

    #[test]
    fn a_stored_legendary_piece_stays_one() {
        let piece = |legendary| ItemRec {
            legendary,
            ..record(71, 9)
        };
        let seen = |bag: &[ItemRec], worn: Option<ItemRec>| Seen {
            uid: ALPHA,
            name: "Alpha".to_owned(),
            level: 70,
            silver: None,
            map_id: Some(1002),
            bag: Some(bag.to_vec()),
            bag_holes: 0,
            worn: Some([worn, None, None, None, None, None, None, None]),
            worn_holes: [false; WORN_PLACES],
        };
        let filler = record(5, 9);
        let mut book = Book::new();
        // Worn, and then taken off.
        for now in T..T + 3 {
            book.look(&seen(&[filler], Some(piece(17))), now);
        }
        for now in T + 3..T + 30 {
            book.look(&seen(&[filler, piece(17)], None), now);
        }
        assert_eq!(character(&book, ALPHA).bag().unwrap().items.len(), 2);
        // The messages of a warehouse say nothing of it.
        let stored = |book: &Book| {
            let read = |book: &Book| -> Vec<(u64, u64)> {
                let items = &warehouse(book, ALPHA, 1002).items;
                items
                    .iter()
                    .map(|item| (item.uid, item.legendary))
                    .collect()
            };
            let file = crate::bookfile::to_bytes(book);
            assert_eq!(
                read(&crate::bookfile::from_bytes(&file).unwrap()),
                read(book)
            );
            read(book)
        };
        feed(&mut book, ALPHA, list(None, &[]), T + 30, 1002);
        feed(&mut book, ALPHA, deposit(piece(0)), T + 30, 1002);
        // One that nobody knew.
        feed(&mut book, ALPHA, deposit(record(72, 9)), T + 30, 1002);
        assert_eq!(stored(&book), [(71, 17), (72, 0)]);
        for now in T + 31..T + 60 {
            book.look(&seen(&[filler], None), now);
        }
        assert_eq!(character(&book, ALPHA).bag().unwrap().items.len(), 1);
        // Only the warehouse knows it now, and its list comes again.
        let again = list(None, &[record(72, 9), piece(0)]);
        feed(&mut book, ALPHA, again, T + 60, 1002);
        assert_eq!(stored(&book), [(72, 0), (71, 17)]);
        // Back in the bag, where the memory says it.
        feed(&mut book, ALPHA, withdraw(71), T + 61, 1002);
        for now in T + 61..T + 90 {
            book.look(&seen(&[filler, piece(17)], None), now);
        }
        assert_eq!(stored(&book), [(72, 0)]);
        let bag = character(&book, ALPHA).bag().unwrap();
        assert_eq!(bag.items[1].legendary, 17);
    }

    /// A book with these characters in it, each looked at a while before
    /// `T`.
    fn book_with(characters: &[(u64, &str)]) -> Book {
        let mut book = Book::new();
        for &(uid, name) in characters {
            assert!(book.admit(uid, name, 70, T - 600), "{name}");
        }
        book
    }

    /// A book with Alpha in it.
    fn alpha() -> Book {
        book_with(&[(ALPHA, "Alpha")])
    }

    /// Gives the event of one live message to the book. The character
    /// stands on `map`.
    fn feed(book: &mut Book, uid: u64, event: Event, now: u64, map: u32) -> bool {
        book.feed(uid, &[event], now, Some(map), false)
    }

    /// Gives the messages of a dialog to the book: one event each, all at
    /// the same time, live. The answer says whether any of them changed
    /// the book.
    fn hears(book: &mut Book, uid: u64, events: &[Event], now: u64) -> bool {
        let mut changed = false;
        for event in events {
            changed |= book.feed(uid, std::slice::from_ref(event), now, None, false);
        }
        changed
    }

    /// The book without what its guards remember of the messages. All the
    /// rest is there, the times too.
    fn content_of(book: &Book) -> Book {
        let mut book = book.clone();
        for character in book.characters.values_mut() {
            character.notes = Notes::default();
        }
        book
    }

    /// The record of an item with nothing but its id and its type.
    fn record(uid: u64, kind: u64) -> ItemRec {
        ItemRec {
            uid,
            kind,
            plus: 0,
            dura: 0,
            max_dura: 0,
            socket1: 0,
            socket2: 0,
            enchant: 0,
            legendary: 0,
            effect: 0,
        }
    }

    /// What the book keeps of a record.
    fn kept(record: ItemRec) -> Item {
        Item {
            uid: record.uid,
            kind: record.kind,
            plus: record.plus,
            dura: record.dura,
            max_dura: record.max_dura,
            socket1: record.socket1,
            socket2: record.socket2,
            enchant: record.enchant,
            legendary: record.legendary,
        }
    }

    fn list(capacity: Option<u32>, items: &[ItemRec]) -> Event {
        Event::WarehouseListed {
            capacity,
            items: items.to_vec(),
        }
    }

    /// A deposit as the game sends it: the id, and the record of the item.
    fn deposit(item: ItemRec) -> Event {
        Event::WarehouseDeposit {
            uid: item.uid,
            item: Some(item),
        }
    }

    fn withdraw(uid: u64) -> Event {
        Event::WarehouseWithdraw { uid }
    }

    fn gold(amount: u64) -> Event {
        Event::WarehouseGold { amount }
    }

    /// A bare count line.
    fn count(which: Treasure, total: u64) -> Event {
        Event::BankCount { which, total }
    }

    /// A whole sentence of the bank with a total in it.
    fn total(which: Treasure, total: u64) -> Event {
        Event::BankSaid { which, total }
    }

    /// The Compose Bank's list with these pairs, as they are given.
    fn compose(pairs: &[(u32, u64)]) -> Event {
        Event::ComposeBank {
            amounts: pairs.to_vec(),
        }
    }

    /// One event of each kind. Given live and in this order to a book that
    /// knows nothing, seven of them change it: the list, the deposit, the
    /// withdrawal, the gold, the two counts and the Compose Bank's list.
    fn one_of_each() -> Vec<Event> {
        vec![
            list(Some(40), &[record(501, 4_410), record(502, 7_020)]),
            deposit(record(503, 5_151)),
            withdraw(501),
            gold(81_000),
            Event::DialogBegins,
            Event::BankMenu,
            count(METEORS, 451),
            total(DRAGONBALLS, 12),
            Event::DialogEnds,
            compose(&[(117, 4), (444, 31)]),
            Event::Silver { amount: 9_300 },
            Event::BagItemGone { uid: 503 },
        ]
    }

    fn character(book: &Book, uid: u64) -> &Character {
        book.character(uid).expect("the character is in the book")
    }

    /// The warehouse that a character has on a map.
    fn warehouse(book: &Book, uid: u64, map: u32) -> &Warehouse {
        character(book, uid)
            .warehouse(map)
            .expect("the book has this warehouse")
    }

    /// The ids of the items of a warehouse, in their order.
    fn ids(book: &Book, uid: u64, map: u32) -> Vec<u64> {
        let items = &warehouse(book, uid, map).items;
        items.iter().map(|item| item.uid).collect()
    }

    /// The maps on which a character has a warehouse.
    fn maps(book: &Book, uid: u64) -> Vec<u32> {
        character(book, uid).warehouses().map(|one| one.0).collect()
    }

    /// How many Meteors and how many DragonBalls the Treasure Bank holds,
    /// in this order. `None` when the bank said nothing yet.
    fn bank(book: &Book, uid: u64) -> Option<(Option<u64>, Option<u64>)> {
        let bank = character(book, uid).treasure_bank()?;
        let number = |count: Option<Amount>| count.map(|count| count.amount);
        Some((number(bank.meteors), number(bank.dragonballs)))
    }

    /// The Compose Bank's amount of one category.
    fn composed(book: &Book, uid: u64, category: u32) -> Option<u64> {
        let bank = character(book, uid).compose_bank()?;
        let pair = bank.amounts.iter().find(|pair| pair.0 == category)?;
        Some(pair.1)
    }

    // ---- Who is in the book ----

    #[test]
    fn a_new_book_is_empty() {
        let book = Book::new();
        assert_eq!(book.rev(), 0);
        assert_eq!(book.characters().count(), 0);
        assert!(book.character(ALPHA).is_none());
    }

    #[test]
    fn a_character_comes_in() {
        let mut book = Book::new();
        assert!(book.admit(ALPHA, "Alpha", 112, T));
        assert_eq!(book.rev(), 1);
        let alpha = character(&book, ALPHA);
        assert_eq!(
            (alpha.uid(), alpha.name(), alpha.level(), alpha.seen()),
            (ALPHA, "Alpha", 112, T)
        );
        // Nothing is known of its things yet.
        assert_eq!(alpha.warehouses().count(), 0);
        assert!(alpha.warehouse(MAP_A).is_none());
        assert_eq!(alpha.warehouse_gold(), None);
        assert_eq!(alpha.treasure_bank(), None);
        assert_eq!(alpha.compose_bank(), None);
    }

    #[test]
    fn a_look_that_shows_nothing_new() {
        let mut book = Book::new();
        assert!(book.admit(ALPHA, "Alpha", 112, T));
        assert!(!book.admit(ALPHA, "Alpha", 112, T + 2));
        assert_eq!(book.rev(), 1);
        assert_eq!(character(&book, ALPHA).seen(), T + 2);
        assert_eq!(book.characters().count(), 1);
    }

    #[test]
    fn a_new_name_or_level_is_a_change() {
        let mut book = alpha();
        assert!(feed(&mut book, ALPHA, gold(81_000), T, MAP_A));
        let rev = book.rev();
        assert!(book.admit(ALPHA, "Alpha", 71, T + 2));
        assert_eq!(book.rev(), rev + 1);
        assert_eq!(character(&book, ALPHA).level(), 71);
        // The character has another name now. Its id is the same.
        assert!(book.admit(ALPHA, "Bravo", 71, T + 4));
        assert_eq!(book.rev(), rev + 2);
        assert_eq!(character(&book, ALPHA).name(), "Bravo");
        // A new name and a new level at once are one change.
        assert!(book.admit(ALPHA, "Charlie", 72, T + 6));
        assert_eq!(book.rev(), rev + 3);

        // It is still the same character, with what was known of it.
        assert_eq!(book.characters().count(), 1);
        let renamed = character(&book, ALPHA);
        assert_eq!(
            (renamed.name(), renamed.level(), renamed.seen()),
            ("Charlie", 72, T + 6)
        );
        let known = Amount {
            amount: 81_000,
            ts: T,
        };
        assert_eq!(renamed.warehouse_gold(), Some(known));
    }

    #[test]
    fn who_is_not_let_in() {
        let mut book = Book::new();
        // Nobody has the id 0, and no id is above the largest number.
        assert!(!book.admit(0, "Alpha", 70, T));
        assert!(!book.admit(MAX_NUMBER + 1, "Alpha", 70, T));
        assert!(!book.admit(u64::MAX, "Alpha", 70, T));
        // A character has a name, and no name is longer than 32.
        assert_eq!(MAX_NAME, 32);
        assert!(!book.admit(ALPHA, "", 70, T));
        assert!(!book.admit(ALPHA, &"a".repeat(33), 70, T));
        assert!(!book.admit(ALPHA, &"\u{e9}".repeat(33), 70, T));
        assert_eq!(book, Book::new());

        // The largest id and the longest names are let in. A name is
        // counted in characters, not in bytes.
        assert!(book.admit(MAX_NUMBER, &"a".repeat(32), 70, T));
        assert!(book.admit(ALPHA, &"\u{e9}".repeat(32), 70, T));
        assert_eq!(book.characters().count(), 2);
        assert_eq!(character(&book, ALPHA).name().len(), 64);

        // A look that shows no good name changes nothing of a character
        // that is in the book.
        let before = book.clone();
        assert!(!book.admit(ALPHA, "", 71, T + 2));
        assert!(!book.admit(ALPHA, &"a".repeat(33), 71, T + 2));
        assert_eq!(book, before);
    }

    #[test]
    fn characters_come_out_by_their_ids() {
        let book = book_with(&[(CHARLIE, "Charlie"), (ALPHA, "Alpha"), (BRAVO, "Bravo")]);
        let ids: Vec<u64> = book.characters().map(Character::uid).collect();
        assert_eq!(ids, [ALPHA, BRAVO, CHARLIE]);
        let names: Vec<&str> = book.characters().map(Character::name).collect();
        assert_eq!(names, ["Alpha", "Bravo", "Charlie"]);
    }

    #[test]
    fn nothing_waits_for_an_unknown_character() {
        let mut book = Book::new();
        for event in one_of_each() {
            assert!(!feed(&mut book, ALPHA, event, T, MAP_A));
        }
        assert!(!book.feed(ALPHA, &one_of_each(), T, Some(MAP_A), false));
        assert_eq!(book, Book::new());

        // Let in afterwards, the character has nothing of what was said
        // before.
        assert!(book.admit(ALPHA, "Alpha", 70, T + 2));
        let alpha = character(&book, ALPHA);
        assert_eq!(alpha.warehouses().count(), 0);
        assert_eq!(alpha.warehouse_gold(), None);
        assert_eq!(alpha.treasure_bank(), None);
        assert_eq!(alpha.compose_bank(), None);
        // The book does not know that a list came, or that the bank's menu
        // began.
        assert!(!feed(&mut book, ALPHA, withdraw(502), T + 3, MAP_A));
        assert!(!hears(&mut book, ALPHA, &[count(METEORS, 451)], T + 3));
        assert_eq!(book.rev(), 1);
    }

    #[test]
    fn what_a_character_hears_is_its_own() {
        let mut book = book_with(&[(ALPHA, "Alpha"), (BRAVO, "Bravo")]);
        for event in one_of_each() {
            feed(&mut book, BRAVO, event, T, MAP_B);
        }
        let bravo = character(&book, BRAVO).clone();
        assert_eq!(bravo.warehouses().count(), 1);

        for event in one_of_each() {
            feed(&mut book, ALPHA, event, T + 30, MAP_A);
        }
        assert_eq!(*character(&book, BRAVO), bravo);
        // The same events gave Alpha the same things, on its own map.
        assert_eq!(ids(&book, ALPHA, MAP_A), ids(&book, BRAVO, MAP_B));
        assert_eq!(bank(&book, ALPHA), bank(&book, BRAVO));
        assert_eq!(maps(&book, ALPHA), [MAP_A]);
        assert_eq!(maps(&book, BRAVO), [MAP_B]);
    }

    // ---- Warehouses ----

    #[test]
    fn a_list_then_a_deposit() {
        let mut book = alpha();
        let rev = book.rev();
        let first = ItemRec {
            uid: 80_117_340,
            kind: 4_410,
            plus: 6,
            dura: 1_875,
            max_dura: 2_400,
            socket1: 13,
            socket2: 255,
            enchant: 190,
            legendary: 0,
            effect: 0,
        };
        let second = record(80_117_341, 7_020);
        assert!(feed(
            &mut book,
            ALPHA,
            list(Some(40), &[first, second]),
            T,
            MAP_A
        ));
        assert_eq!(book.rev(), rev + 1);

        // Every number of a record is kept. A message says no legendary id,
        // so that is 0.
        let first_kept = Item {
            uid: 80_117_340,
            kind: 4_410,
            plus: 6,
            dura: 1_875,
            max_dura: 2_400,
            socket1: 13,
            socket2: 255,
            enchant: 190,
            legendary: 0,
        };
        let listed = Warehouse {
            ts: T,
            capacity: Some(40),
            listed: T,
            items: vec![first_kept, kept(second)],
        };
        assert_eq!(*warehouse(&book, ALPHA, MAP_A), listed);
        assert_eq!(maps(&book, ALPHA), [MAP_A]);
        // The keeper of a warehouse is not read from any message.
        assert_eq!(warehouse(&book, ALPHA, MAP_A).npc(), 0);

        // A deposit goes to the end of the list: the item's slot is 2. The
        // deposit moves `ts` and leaves `listed`.
        let third = ItemRec {
            plus: 2,
            ..record(80_200_900, 5_151)
        };
        assert!(feed(&mut book, ALPHA, deposit(third), T + 9, MAP_A));
        assert_eq!(book.rev(), rev + 2);
        let after = warehouse(&book, ALPHA, MAP_A);
        assert_eq!(
            (after.ts, after.listed, after.capacity),
            (T + 9, T, Some(40))
        );
        assert_eq!(after.items, [first_kept, kept(second), kept(third)]);
        assert_eq!(after.npc(), 0);
    }

    #[test]
    fn a_deposit_of_an_item_that_is_there() {
        let mut book = alpha();
        let items = [record(501, 4_410), record(502, 7_020), record(503, 5_151)];
        feed(&mut book, ALPHA, list(Some(40), &items), T, MAP_A);
        let rev = book.rev();

        // The item comes with another plus. Its old record goes, and the new
        // one is the last of the list.
        let again = ItemRec {
            plus: 4,
            ..items[1]
        };
        assert!(feed(&mut book, ALPHA, deposit(again), T + 5, MAP_A));
        let moved = [kept(items[0]), kept(items[2]), kept(again)];
        assert_eq!(warehouse(&book, ALPHA, MAP_A).items, moved);
        assert_eq!(book.rev(), rev + 1);

        // The same deposit once more leaves the list as it is. Only the
        // time moves.
        assert!(!feed(&mut book, ALPHA, deposit(again), T + 6, MAP_A));
        assert_eq!(book.rev(), rev + 1);
        let after = warehouse(&book, ALPHA, MAP_A);
        assert_eq!((after.ts, after.listed), (T + 6, T));
        assert_eq!(after.items, moved);
    }

    #[test]
    fn what_a_deposit_calls_its_item() {
        let mut book = alpha();
        feed(
            &mut book,
            ALPHA,
            list(Some(40), &[record(501, 4_410)]),
            T,
            MAP_A,
        );

        // The id of the record counts, also when the message itself names
        // another id.
        let moved = Event::WarehouseDeposit {
            uid: 777,
            item: Some(record(502, 7_020)),
        };
        assert!(feed(&mut book, ALPHA, moved, T + 1, MAP_A));
        assert_eq!(ids(&book, ALPHA, MAP_A), [501, 502]);

        // With no record, only the id is known. The type is 0 then.
        let bare = Event::WarehouseDeposit {
            uid: 503,
            item: None,
        };
        assert!(feed(&mut book, ALPHA, bare, T + 2, MAP_A));
        assert_eq!(
            warehouse(&book, ALPHA, MAP_A).items,
            [
                kept(record(501, 4_410)),
                kept(record(502, 7_020)),
                kept(record(503, 0))
            ]
        );

        // With neither, there is nothing to put in.
        let nothing = Event::WarehouseDeposit { uid: 0, item: None };
        let before = book.clone();
        assert!(!feed(&mut book, ALPHA, nothing, T + 3, MAP_A));
        assert_eq!(book, before);
    }

    #[test]
    fn a_withdrawal() {
        let mut book = alpha();
        let items = [record(501, 4_410), record(502, 7_020), record(503, 5_151)];
        feed(&mut book, ALPHA, list(Some(40), &items), T, MAP_A);
        let rev = book.rev();

        assert!(feed(&mut book, ALPHA, withdraw(502), T + 5, MAP_A));
        assert_eq!(book.rev(), rev + 1);
        let after = warehouse(&book, ALPHA, MAP_A);
        assert_eq!((after.ts, after.listed), (T + 5, T));
        // The item after it moves up: its slot is 1 now.
        assert_eq!(after.items, [kept(items[0]), kept(items[2])]);
    }

    #[test]
    fn a_withdrawal_of_an_unknown_item() {
        let mut book = alpha();
        let items = [record(501, 4_410), record(502, 7_020)];
        feed(&mut book, ALPHA, list(Some(40), &items), T, MAP_A);

        // Nothing changes, not even the time.
        let before = book.clone();
        assert!(!feed(&mut book, ALPHA, withdraw(590), T + 5, MAP_A));
        assert_eq!(book, before);

        // The same withdrawal twice: the second one finds nothing.
        assert!(feed(&mut book, ALPHA, withdraw(501), T + 6, MAP_A));
        let before = book.clone();
        assert!(!feed(&mut book, ALPHA, withdraw(501), T + 7, MAP_A));
        assert_eq!(book, before);
        assert_eq!(warehouse(&book, ALPHA, MAP_A).ts, T + 6);
    }

    #[test]
    fn an_id_that_a_list_has_twice() {
        let mut book = alpha();
        // A list is kept as it was said, also with an id in it twice.
        let twice = [record(501, 4_410), record(502, 7_020), record(501, 4_411)];
        feed(&mut book, ALPHA, list(Some(40), &twice), T, MAP_A);
        assert_eq!(ids(&book, ALPHA, MAP_A), [501, 502, 501]);

        // A deposit leaves one item with its id: the new one.
        assert!(feed(
            &mut book,
            ALPHA,
            deposit(record(501, 4_412)),
            T + 1,
            MAP_A
        ));
        assert_eq!(
            warehouse(&book, ALPHA, MAP_A).items,
            [kept(record(502, 7_020)), kept(record(501, 4_412))]
        );

        // A withdrawal takes every item with its id.
        feed(&mut book, ALPHA, list(Some(40), &twice), T + 2, MAP_A);
        assert!(feed(&mut book, ALPHA, withdraw(501), T + 3, MAP_A));
        assert_eq!(ids(&book, ALPHA, MAP_A), [502]);
    }

    #[test]
    fn a_second_list_on_another_map() {
        let mut book = alpha();
        let here = [record(501, 4_410), record(502, 7_020)];
        let there = [record(601, 5_151)];
        assert!(feed(&mut book, ALPHA, list(Some(40), &here), T, MAP_A));
        assert!(feed(
            &mut book,
            ALPHA,
            list(Some(20), &there),
            T + 60,
            MAP_B
        ));

        // Two warehouses, each with its own list, capacity and times.
        assert_eq!(maps(&book, ALPHA), [MAP_A, MAP_B]);
        let first = warehouse(&book, ALPHA, MAP_A).clone();
        assert_eq!((first.capacity, first.listed, first.ts), (Some(40), T, T));
        assert_eq!(first.items, [kept(here[0]), kept(here[1])]);
        let second = warehouse(&book, ALPHA, MAP_B);
        assert_eq!(
            (second.capacity, second.listed, second.ts),
            (Some(20), T + 60, T + 60)
        );
        assert_eq!(second.items, [kept(there[0])]);

        // The list that came last is the open warehouse: a deposit goes
        // there.
        assert!(feed(
            &mut book,
            ALPHA,
            deposit(record(602, 4_410)),
            T + 70,
            MAP_B
        ));
        assert_eq!(ids(&book, ALPHA, MAP_B), [601, 602]);
        // It stays the open one wherever the character stands.
        assert!(feed(
            &mut book,
            ALPHA,
            deposit(record(603, 4_410)),
            T + 80,
            MAP_A
        ));
        assert!(feed(&mut book, ALPHA, withdraw(601), T + 81, MAP_A));
        assert_eq!(ids(&book, ALPHA, MAP_B), [602, 603]);
        // An item of the first warehouse is not taken out of the second.
        assert!(!feed(&mut book, ALPHA, withdraw(501), T + 82, MAP_A));
        assert_eq!(*warehouse(&book, ALPHA, MAP_A), first);

        // The list of the first warehouse makes that one the open one
        // again.
        assert!(!feed(
            &mut book,
            ALPHA,
            list(Some(40), &here),
            T + 90,
            MAP_A
        ));
        assert!(feed(&mut book, ALPHA, withdraw(501), T + 91, MAP_B));
        assert_eq!(ids(&book, ALPHA, MAP_A), [502]);
        assert_eq!(ids(&book, ALPHA, MAP_B), [602, 603]);
    }

    #[test]
    fn a_list_that_says_nothing_new() {
        let mut book = alpha();
        let items = [record(501, 4_410), record(502, 7_020)];
        assert!(feed(&mut book, ALPHA, list(Some(40), &items), T, MAP_A));
        let rev = book.rev();

        assert!(!feed(
            &mut book,
            ALPHA,
            list(Some(40), &items),
            T + 1,
            MAP_A
        ));
        assert_eq!(book.rev(), rev);
        let again = Warehouse {
            ts: T + 1,
            capacity: Some(40),
            listed: T + 1,
            items: vec![kept(items[0]), kept(items[1])],
        };
        assert_eq!(*warehouse(&book, ALPHA, MAP_A), again);

        // After a deposit the old list is news: the deposited item is gone.
        assert!(feed(
            &mut book,
            ALPHA,
            deposit(record(503, 5_151)),
            T + 2,
            MAP_A
        ));
        assert!(feed(&mut book, ALPHA, list(Some(40), &items), T + 3, MAP_A));
        assert_eq!(book.rev(), rev + 2);
        assert_eq!(ids(&book, ALPHA, MAP_A), [501, 502]);
    }

    #[test]
    fn a_list_replaces_the_list() {
        let mut book = alpha();
        let (one, two, three) = (record(501, 4_410), record(502, 7_020), record(503, 5_151));
        feed(&mut book, ALPHA, list(Some(40), &[one, two]), T, MAP_A);
        let rev = book.rev();

        // Other items.
        assert!(feed(
            &mut book,
            ALPHA,
            list(Some(40), &[three]),
            T + 30,
            MAP_A
        ));
        assert_eq!(warehouse(&book, ALPHA, MAP_A).items, [kept(three)]);
        // The same items in another order have other slots.
        assert!(feed(
            &mut book,
            ALPHA,
            list(Some(40), &[three, one]),
            T + 31,
            MAP_A
        ));
        assert!(feed(
            &mut book,
            ALPHA,
            list(Some(40), &[one, three]),
            T + 32,
            MAP_A
        ));
        assert_eq!(ids(&book, ALPHA, MAP_A), [501, 503]);
        // An item with one other number is another item.
        let worn = ItemRec { dura: 9, ..three };
        assert!(feed(
            &mut book,
            ALPHA,
            list(Some(40), &[one, worn]),
            T + 33,
            MAP_A
        ));
        // Another capacity alone is a change, and so is none at all.
        assert!(feed(
            &mut book,
            ALPHA,
            list(Some(60), &[one, worn]),
            T + 34,
            MAP_A
        ));
        assert_eq!(warehouse(&book, ALPHA, MAP_A).capacity, Some(60));
        assert!(feed(
            &mut book,
            ALPHA,
            list(None, &[one, worn]),
            T + 35,
            MAP_A
        ));
        assert_eq!(warehouse(&book, ALPHA, MAP_A).capacity, None);
        assert!(feed(
            &mut book,
            ALPHA,
            list(Some(0), &[one, worn]),
            T + 36,
            MAP_A
        ));
        assert_eq!(warehouse(&book, ALPHA, MAP_A).capacity, Some(0));

        // An empty list empties the warehouse. The warehouse stays known.
        assert!(feed(&mut book, ALPHA, list(Some(0), &[]), T + 37, MAP_A));
        let emptied = Warehouse {
            ts: T + 37,
            capacity: Some(0),
            listed: T + 37,
            items: Vec::new(),
        };
        assert_eq!(*warehouse(&book, ALPHA, MAP_A), emptied);
        assert_eq!(book.rev(), rev + 8);
    }

    #[test]
    fn a_list_with_201_items_keeps_200() {
        assert_eq!(MAX_WAREHOUSE_ITEMS, 200);
        let items: Vec<ItemRec> = (0..kinds::MAX_ITEMS as u64)
            .map(|place| record(90_000 + place, 6_000 + place % 9))
            .collect();
        let first_200: Vec<Item> = items[..200].iter().map(|&one| kept(one)).collect();

        // Of 201 items, and of as many as an event can hold, the first 200
        // are kept in their order.
        for length in [201, kinds::MAX_ITEMS] {
            let mut book = alpha();
            assert!(feed(
                &mut book,
                ALPHA,
                list(Some(240), &items[..length]),
                T,
                MAP_A
            ));
            assert_eq!(warehouse(&book, ALPHA, MAP_A).items, first_200, "{length}");
        }
        // 199 and 200 items are all kept.
        for length in [199, 200] {
            let mut book = alpha();
            assert!(feed(
                &mut book,
                ALPHA,
                list(Some(240), &items[..length]),
                T,
                MAP_A
            ));
            assert_eq!(
                warehouse(&book, ALPHA, MAP_A).items,
                first_200[..length],
                "{length}"
            );
        }

        // The 201st item never came into the book. So a list without it is
        // the same list.
        let mut book = alpha();
        feed(&mut book, ALPHA, list(Some(240), &items[..201]), T, MAP_A);
        assert!(!feed(
            &mut book,
            ALPHA,
            list(Some(240), &items[..200]),
            T + 1,
            MAP_A
        ));
    }

    #[test]
    fn a_full_warehouse_takes_no_further_item() {
        let items: Vec<ItemRec> = (0..200)
            .map(|place| record(90_000 + place, 6_000 + place % 9))
            .collect();
        let mut book = alpha();
        feed(&mut book, ALPHA, list(Some(200), &items), T, MAP_A);
        let rev = book.rev();
        let full = ids(&book, ALPHA, MAP_A);
        assert_eq!(full.len(), 200);

        assert!(!feed(
            &mut book,
            ALPHA,
            deposit(record(77, 4_410)),
            T + 5,
            MAP_A
        ));
        assert_eq!(ids(&book, ALPHA, MAP_A), full);
        assert_eq!(book.rev(), rev);

        // An item that is in it can still move to the end.
        assert!(feed(&mut book, ALPHA, deposit(items[0]), T + 6, MAP_A));
        let after = ids(&book, ALPHA, MAP_A);
        assert_eq!(after.len(), 200);
        assert_eq!((after[0], after[199]), (90_001, 90_000));
        assert_eq!(book.rev(), rev + 1);
    }

    #[test]
    fn a_deposit_where_no_list_ever_came() {
        // The book has no warehouse for the item to go into, and one item
        // is not a list. So the book starts none.
        let mut book = alpha();
        let untouched = book.clone();
        assert!(!feed(
            &mut book,
            ALPHA,
            deposit(record(501, 4_410)),
            T,
            MAP_A
        ));
        assert!(!feed(&mut book, ALPHA, withdraw(501), T + 1, MAP_A));
        assert_eq!(book, untouched);

        // The same when the book has a warehouse, but on another map.
        feed(
            &mut book,
            ALPHA,
            list(Some(40), &[record(601, 5_151)]),
            T + 2,
            MAP_B,
        );
        book.client_gone(ALPHA);
        let before = book.clone();
        assert!(!feed(
            &mut book,
            ALPHA,
            deposit(record(501, 4_410)),
            T + 3,
            MAP_A
        ));
        assert!(!feed(&mut book, ALPHA, withdraw(601), T + 4, MAP_A));
        assert_eq!(content_of(&book), content_of(&before));
    }

    #[test]
    fn with_no_list_yet_the_map_decides() {
        let mut book = alpha();
        let here = [record(501, 4_410), record(502, 7_020)];
        feed(&mut book, ALPHA, list(Some(40), &here), T, MAP_A);
        feed(
            &mut book,
            ALPHA,
            list(Some(20), &[record(601, 5_151)]),
            T + 1,
            MAP_B,
        );
        // The game was closed and started again. No list has come from the
        // new game client.
        let rev = book.rev();
        book.client_gone(ALPHA);
        assert_eq!(book.rev(), rev);

        // A deposit and a withdrawal change the warehouse of the map that
        // the character stands on.
        assert!(feed(
            &mut book,
            ALPHA,
            deposit(record(503, 5_151)),
            T + 50,
            MAP_A
        ));
        assert!(feed(&mut book, ALPHA, withdraw(501), T + 51, MAP_A));
        assert_eq!(ids(&book, ALPHA, MAP_A), [502, 503]);
        assert_eq!(warehouse(&book, ALPHA, MAP_A).ts, T + 51);
        assert!(feed(&mut book, ALPHA, withdraw(601), T + 52, MAP_B));
        assert!(warehouse(&book, ALPHA, MAP_B).items.is_empty());

        // On a map where the book has no warehouse, and with no map known,
        // they change nothing.
        let before = book.clone();
        let more = deposit(record(504, 4_410));
        assert!(!feed(&mut book, ALPHA, more.clone(), T + 53, MAP_C));
        for nowhere in [None, Some(0)] {
            assert!(!book.feed(ALPHA, std::slice::from_ref(&more), T + 54, nowhere, false));
            assert!(!book.feed(ALPHA, &[withdraw(502)], T + 55, nowhere, false));
        }
        assert_eq!(content_of(&book), content_of(&before));
    }

    #[test]
    fn a_list_with_no_map_is_not_kept() {
        for nowhere in [None, Some(0)] {
            let mut book = alpha();
            feed(
                &mut book,
                ALPHA,
                list(Some(40), &[record(501, 4_410)]),
                T,
                MAP_A,
            );
            let rev = book.rev();
            let known = warehouse(&book, ALPHA, MAP_A).clone();

            let unplaced = list(Some(60), &[record(701, 5_151)]);
            assert!(!book.feed(ALPHA, &[unplaced], T + 5, nowhere, false));
            assert_eq!(maps(&book, ALPHA), [MAP_A]);

            // That list is the open warehouse now, and the book does not
            // have it. What goes into it or comes out of it is not put down
            // for another warehouse.
            assert!(!feed(
                &mut book,
                ALPHA,
                deposit(record(702, 4_410)),
                T + 6,
                MAP_A
            ));
            assert!(!feed(&mut book, ALPHA, withdraw(501), T + 7, MAP_A));
            assert_eq!(*warehouse(&book, ALPHA, MAP_A), known);
            assert_eq!(book.rev(), rev);

            // The next list with a map is kept, and is the open one.
            assert!(feed(
                &mut book,
                ALPHA,
                list(Some(60), &[record(701, 5_151)]),
                T + 8,
                MAP_B
            ));
            assert!(feed(
                &mut book,
                ALPHA,
                deposit(record(702, 4_410)),
                T + 9,
                MAP_A
            ));
            assert_eq!(ids(&book, ALPHA, MAP_B), [701, 702]);
            assert_eq!(*warehouse(&book, ALPHA, MAP_A), known);
        }
    }

    #[test]
    fn at_most_16_warehouses_of_a_character() {
        assert_eq!(MAX_WAREHOUSES, 16);
        let mut book = alpha();
        let one = |uid: u64| list(Some(40), &[record(uid, 4_410)]);
        for place in 0..16_u32 {
            let now = T + 10 * u64::from(place);
            assert!(feed(
                &mut book,
                ALPHA,
                one(800 + u64::from(place)),
                now,
                2_000 + place
            ));
        }
        assert_eq!(maps(&book, ALPHA).len(), 16);

        // The game is started again, and an item goes into the second
        // warehouse. That moves its `ts`. Its list stays as old as it is.
        book.client_gone(ALPHA);
        assert!(feed(
            &mut book,
            ALPHA,
            deposit(record(790, 7_020)),
            T + 200,
            2_001
        ));
        // The first warehouse is listed again. Now the list of the second
        // one is the oldest.
        assert!(!feed(&mut book, ALPHA, one(800), T + 210, 2_000));
        // A 17th warehouse takes the place of the one whose list is the
        // oldest.
        let rev = book.rev();
        assert!(feed(&mut book, ALPHA, one(900), T + 220, 2_016));
        assert_eq!(book.rev(), rev + 1);
        let after = maps(&book, ALPHA);
        assert_eq!(after.len(), 16);
        assert!(!after.contains(&2_001));
        assert!(after.contains(&2_000) && after.contains(&2_002) && after.contains(&2_016));
        assert_eq!(ids(&book, ALPHA, 2_016), [900]);

        // A list for a map that the book has needs no room.
        assert!(feed(&mut book, ALPHA, one(901), T + 230, 2_005));
        assert_eq!(maps(&book, ALPHA), after);
    }

    #[test]
    fn of_equally_old_lists_which_one_leaves() {
        let mut book = alpha();
        let one = |uid: u64| list(Some(40), &[record(uid, 4_410)]);
        for map in (2_000..2_016_u32).rev() {
            assert!(feed(&mut book, ALPHA, one(800), T, map));
        }
        assert!(feed(&mut book, ALPHA, one(900), T, 1_999));
        let after = maps(&book, ALPHA);
        assert_eq!(after.len(), 16);
        assert_eq!((after[0], after[1]), (1_999, 2_001));
    }

    // ---- The gold of the warehouses ----

    #[test]
    fn warehouse_gold() {
        let mut book = alpha();
        let rev = book.rev();
        let known = |book: &Book| character(book, ALPHA).warehouse_gold();
        assert_eq!(known(&book), None);

        // 0 is an amount: now the gold is known.
        assert!(feed(&mut book, ALPHA, gold(0), T, MAP_A));
        assert_eq!(known(&book), Some(Amount { amount: 0, ts: T }));
        assert_eq!(book.rev(), rev + 1);

        // Said once more, the amount is no news. Its time moves on.
        assert!(!feed(&mut book, ALPHA, gold(0), T + 3, MAP_A));
        assert_eq!(
            known(&book),
            Some(Amount {
                amount: 0,
                ts: T + 3
            })
        );
        assert_eq!(book.rev(), rev + 1);

        // Gold is of no map: it needs none.
        assert!(book.feed(ALPHA, &[gold(2_750_400)], T + 5, None, false));
        assert_eq!(
            known(&book),
            Some(Amount {
                amount: 2_750_400,
                ts: T + 5
            })
        );

        // The largest amount that the book holds, and one more.
        assert!(feed(&mut book, ALPHA, gold(MAX_NUMBER), T + 6, MAP_A));
        assert!(!feed(&mut book, ALPHA, gold(MAX_NUMBER + 1), T + 7, MAP_A));
        assert_eq!(
            known(&book),
            Some(Amount {
                amount: MAX_NUMBER,
                ts: T + 6
            })
        );
        assert_eq!(book.rev(), rev + 3);
        // The gold belongs to no warehouse.
        assert_eq!(character(&book, ALPHA).warehouses().count(), 0);
    }

    // ---- The Treasure Bank ----

    /// The events of the messages that the game sends when the bank's menu
    /// opens, in their order.
    fn menu(meteors: u64, dragonballs: u64) -> [Event; 5] {
        [
            Event::DialogBegins,
            Event::BankMenu,
            count(DRAGONBALLS, dragonballs),
            count(METEORS, meteors),
            Event::DialogEnds,
        ]
    }

    #[test]
    fn both_counts_from_one_menu() {
        let mut book = alpha();
        let rev = book.rev();
        assert_eq!(bank(&book, ALPHA), None);

        assert!(hears(&mut book, ALPHA, &menu(2_912, 37), T));
        let said = TreasureBank {
            ts: T,
            meteors: Some(Amount {
                amount: 2_912,
                ts: T,
            }),
            dragonballs: Some(Amount { amount: 37, ts: T }),
        };
        assert_eq!(character(&book, ALPHA).treasure_bank(), Some(said));
        // Two counts became known: two changes.
        assert_eq!(book.rev(), rev + 2);

        // The same when all five come in one call.
        let mut book = alpha();
        assert!(book.feed(ALPHA, &menu(2_912, 37), T, None, false));
        assert_eq!(character(&book, ALPHA).treasure_bank(), Some(said));
        assert_eq!(book.rev(), rev + 2);
    }

    #[test]
    fn a_sentence_with_a_total_counts_anywhere() {
        // An answer of the bank comes without the menu, and without the
        // beginning of a dialog.
        let mut book = alpha();
        assert!(hears(&mut book, ALPHA, &[total(METEORS, 512)], T));
        assert_eq!(bank(&book, ALPHA), Some((Some(512), None)));
        let mut book = alpha();
        assert!(hears(&mut book, ALPHA, &[total(DRAGONBALLS, 3)], T));
        assert_eq!(bank(&book, ALPHA), Some((None, Some(3))));

        // It counts after a beginning, after an end, and in the menu.
        let spoken = [
            Event::DialogBegins,
            total(METEORS, 511),
            Event::DialogEnds,
            total(METEORS, 510),
            Event::BankMenu,
            total(METEORS, 509),
        ];
        for (step, event) in spoken.into_iter().enumerate() {
            let said = matches!(event, Event::BankSaid { .. });
            assert_eq!(hears(&mut book, ALPHA, &[event], T + 1), said, "{step}");
        }
        assert_eq!(bank(&book, ALPHA), Some((Some(509), Some(3))));
    }

    #[test]
    fn a_count_is_unknown_until_it_is_said() {
        let mut book = alpha();
        assert_eq!(character(&book, ALPHA).treasure_bank(), None);
        // A dialog and the menu's first line alone say no count.
        assert!(!hears(
            &mut book,
            ALPHA,
            &[Event::DialogBegins, Event::BankMenu, Event::DialogEnds],
            T
        ));
        assert_eq!(character(&book, ALPHA).treasure_bank(), None);

        assert!(hears(&mut book, ALPHA, &[total(DRAGONBALLS, 4)], T + 1));
        let half = TreasureBank {
            ts: T + 1,
            meteors: None,
            dragonballs: Some(Amount {
                amount: 4,
                ts: T + 1,
            }),
        };
        assert_eq!(character(&book, ALPHA).treasure_bank(), Some(half));
    }

    #[test]
    fn a_total_replaces_the_count() {
        let mut book = alpha();
        hears(&mut book, ALPHA, &menu(2_912, 37), T);

        // The keeper answers with a sentence, and the dialog ends. The time
        // of a count is that of the message that said this count. The time
        // of the section is that of the last message that said either.
        let answer = [total(METEORS, 2_900), Event::DialogEnds];
        assert!(hears(&mut book, ALPHA, &answer, T + 4));
        let after = TreasureBank {
            ts: T + 4,
            meteors: Some(Amount {
                amount: 2_900,
                ts: T + 4,
            }),
            dragonballs: Some(Amount { amount: 37, ts: T }),
        };
        assert_eq!(character(&book, ALPHA).treasure_bank(), Some(after));

        // The book does no sums. A total takes the place of the count,
        // however far the two are apart.
        let answer = [total(METEORS, 55), Event::DialogEnds];
        assert!(hears(&mut book, ALPHA, &answer, T + 8));
        assert_eq!(bank(&book, ALPHA), Some((Some(55), Some(37))));
        // 0 is a count.
        let answer = [total(METEORS, 0), Event::DialogEnds];
        assert!(hears(&mut book, ALPHA, &answer, T + 9));
        assert_eq!(bank(&book, ALPHA), Some((Some(0), Some(37))));
    }

    #[test]
    fn a_bare_count_needs_the_menu_line() {
        let both = [count(METEORS, 451), count(DRAGONBALLS, 12)];
        let orders: [&[Event]; 6] = [
            // No dialog and no menu.
            &[both[0].clone(), both[1].clone()],
            // No beginning and no menu, and then an end.
            &[both[0].clone(), both[1].clone(), Event::DialogEnds],
            // A dialog of somebody who is not the bank.
            &[
                Event::DialogBegins,
                both[0].clone(),
                both[1].clone(),
                Event::DialogEnds,
            ],
            // The counts before the menu's first line.
            &[
                Event::DialogBegins,
                both[0].clone(),
                both[1].clone(),
                Event::BankMenu,
                Event::DialogEnds,
            ],
            // The line in one dialog, the counts in the next.
            &[
                Event::DialogBegins,
                Event::BankMenu,
                Event::DialogEnds,
                Event::DialogBegins,
                both[0].clone(),
                both[1].clone(),
                Event::DialogEnds,
            ],
            // The line, the end of its dialog, then the counts.
            &[
                Event::BankMenu,
                Event::DialogEnds,
                both[0].clone(),
                both[1].clone(),
            ],
        ];
        for (number, order) in orders.into_iter().enumerate() {
            // One message at a time, and then all in one call.
            for at_once in [false, true] {
                let mut book = alpha();
                let rev = book.rev();
                let changed = if at_once {
                    book.feed(ALPHA, order, T, None, false)
                } else {
                    hears(&mut book, ALPHA, order, T)
                };
                assert!(!changed, "order {number}");
                assert_eq!(bank(&book, ALPHA), None, "order {number}");
                assert_eq!(book.rev(), rev, "order {number}");
            }
        }
    }

    #[test]
    fn counts_stop_with_the_dialog() {
        for cut in [Event::DialogBegins, Event::DialogEnds] {
            let mut book = alpha();
            let heard = [
                Event::DialogBegins,
                Event::BankMenu,
                count(DRAGONBALLS, 12),
                cut.clone(),
                count(METEORS, 451),
                Event::DialogEnds,
            ];
            assert!(hears(&mut book, ALPHA, &heard, T));
            assert_eq!(bank(&book, ALPHA), Some((None, Some(12))), "{cut:?}");
        }
    }

    #[test]
    fn an_end_without_a_beginning() {
        let mut book = alpha();
        // An end with nothing before it opens nothing.
        assert!(!hears(
            &mut book,
            ALPHA,
            &[Event::DialogEnds, count(METEORS, 451)],
            T
        ));
        assert_eq!(bank(&book, ALPHA), None);

        // The menu's line counts with no beginning before it. When the
        // keeper answers a choice, the game sends no beginning, so the book
        // asks for none. The counts after the line are the bank's until
        // the end.
        let heard = [
            Event::BankMenu,
            count(METEORS, 451),
            Event::DialogEnds,
            count(DRAGONBALLS, 12),
            Event::DialogEnds,
        ];
        assert!(hears(&mut book, ALPHA, &heard, T + 1));
        assert_eq!(bank(&book, ALPHA), Some((Some(451), None)));
    }

    #[test]
    fn the_menu_line_twice() {
        let mut book = alpha();
        let heard = [
            Event::DialogBegins,
            Event::BankMenu,
            Event::BankMenu,
            count(METEORS, 451),
            Event::DialogEnds,
            Event::DialogBegins,
            Event::BankMenu,
            count(DRAGONBALLS, 12),
        ];
        assert!(hears(&mut book, ALPHA, &heard, T));
        assert_eq!(bank(&book, ALPHA), Some((Some(451), Some(12))));
    }

    #[test]
    fn a_dialog_inside_a_dialog() {
        // A second beginning before the first dialog's end: the menu of
        // the first one is over.
        let mut book = alpha();
        let heard = [
            Event::DialogBegins,
            Event::BankMenu,
            Event::DialogBegins,
            count(METEORS, 451),
            Event::DialogEnds,
            count(DRAGONBALLS, 12),
            Event::DialogEnds,
        ];
        assert!(!hears(&mut book, ALPHA, &heard, T));
        assert_eq!(bank(&book, ALPHA), None);

        // And the menu of the second one counts.
        let heard = [
            Event::DialogBegins,
            Event::DialogBegins,
            Event::BankMenu,
            count(METEORS, 451),
        ];
        assert!(hears(&mut book, ALPHA, &heard, T + 1));
        assert_eq!(bank(&book, ALPHA), Some((Some(451), None)));
    }

    #[test]
    fn one_characters_menu_is_not_anothers() {
        // Alpha is in the bank's menu. A count that Bravo hears is neither
        // Alpha's nor the bank's.
        let mut book = book_with(&[(ALPHA, "Alpha"), (BRAVO, "Bravo")]);
        hears(&mut book, ALPHA, &[Event::DialogBegins, Event::BankMenu], T);
        let heard = [count(METEORS, 451), Event::DialogEnds];
        assert!(!hears(&mut book, BRAVO, &heard, T + 1));
        assert_eq!((bank(&book, ALPHA), bank(&book, BRAVO)), (None, None));

        // Alpha is in the bank's menu. Bravo talks to somebody else.
        let mut book = book_with(&[(ALPHA, "Alpha"), (BRAVO, "Bravo")]);
        hears(&mut book, ALPHA, &[Event::DialogBegins, Event::BankMenu], T);
        hears(&mut book, BRAVO, &[Event::DialogBegins], T);
        assert!(!hears(&mut book, BRAVO, &[count(METEORS, 451)], T + 1));
        assert!(hears(&mut book, ALPHA, &[count(METEORS, 2_912)], T + 1));
        // The end of Bravo's dialog does not end Alpha's menu.
        hears(&mut book, BRAVO, &[Event::DialogEnds], T + 2);
        assert!(hears(&mut book, ALPHA, &[count(DRAGONBALLS, 37)], T + 2));
        // Now Alpha's dialog ends and Bravo opens the bank's menu.
        hears(&mut book, ALPHA, &[Event::DialogEnds], T + 3);
        hears(&mut book, BRAVO, &[Event::BankMenu], T + 3);
        assert!(!hears(&mut book, ALPHA, &[count(METEORS, 1)], T + 4));
        assert!(hears(&mut book, BRAVO, &[count(DRAGONBALLS, 12)], T + 4));

        assert_eq!(bank(&book, ALPHA), Some((Some(2_912), Some(37))));
        assert_eq!(bank(&book, BRAVO), Some((None, Some(12))));
    }

    #[test]
    fn a_count_that_says_nothing_new() {
        let mut book = alpha();
        hears(&mut book, ALPHA, &menu(2_912, 37), T);
        let rev = book.rev();

        assert!(!hears(&mut book, ALPHA, &menu(2_912, 37), T + 60));
        assert_eq!(book.rev(), rev);
        let again = TreasureBank {
            ts: T + 60,
            meteors: Some(Amount {
                amount: 2_912,
                ts: T + 60,
            }),
            dragonballs: Some(Amount {
                amount: 37,
                ts: T + 60,
            }),
        };
        assert_eq!(character(&book, ALPHA).treasure_bank(), Some(again));

        // One count said again: its time moves, the other's stays.
        assert!(!hears(&mut book, ALPHA, &[total(DRAGONBALLS, 37)], T + 90));
        assert_eq!(book.rev(), rev);
        let after = TreasureBank {
            ts: T + 90,
            meteors: Some(Amount {
                amount: 2_912,
                ts: T + 60,
            }),
            dragonballs: Some(Amount {
                amount: 37,
                ts: T + 90,
            }),
        };
        assert_eq!(character(&book, ALPHA).treasure_bank(), Some(after));
    }

    #[test]
    fn missed_messages_end_the_menu() {
        let mut book = book_with(&[(ALPHA, "Alpha"), (BRAVO, "Bravo")]);
        hears(&mut book, ALPHA, &[Event::DialogBegins, Event::BankMenu], T);
        hears(&mut book, BRAVO, &[Event::DialogBegins, Event::BankMenu], T);
        let rev = book.rev();
        // The end of Alpha's dialog may be among the messages that were
        // missed.
        book.messages_missed(ALPHA);
        assert_eq!(book.rev(), rev);
        assert!(!hears(
            &mut book,
            ALPHA,
            &[count(METEORS, 451), Event::DialogEnds],
            T + 1
        ));
        assert_eq!(bank(&book, ALPHA), None);
        // Bravo missed nothing.
        assert!(hears(&mut book, BRAVO, &[count(METEORS, 451)], T + 1));

        // A whole sentence still counts, and so does the next menu.
        assert!(hears(&mut book, ALPHA, &[total(METEORS, 450)], T + 2));
        assert!(hears(&mut book, ALPHA, &menu(449, 12), T + 3));
        assert_eq!(bank(&book, ALPHA), Some((Some(449), Some(12))));

        // For a character that is not in the book there is nothing to do.
        let before = book.clone();
        book.messages_missed(CHARLIE);
        book.messages_missed(0);
        assert_eq!(book, before);
    }

    #[test]
    fn missed_messages_close_the_warehouse() {
        let mut book = alpha();
        feed(
            &mut book,
            ALPHA,
            list(Some(40), &[record(501, 4_410)]),
            T,
            MAP_A,
        );
        book.messages_missed(ALPHA);
        // The list of the warehouse on the other map may have been missed.
        let item = deposit(record(502, 7_020));
        assert!(!feed(&mut book, ALPHA, item.clone(), T + 1, MAP_C));
        assert_eq!(ids(&book, ALPHA, MAP_A), [501]);
        // Where the book has a warehouse, the map says which one it is.
        assert!(feed(&mut book, ALPHA, item.clone(), T + 2, MAP_A));
        assert_eq!(ids(&book, ALPHA, MAP_A), [501, 502]);

        // A list that had no place still has none.
        book.feed(ALPHA, &[list(Some(40), &[])], T + 3, None, false);
        book.messages_missed(ALPHA);
        assert!(!feed(&mut book, ALPHA, withdraw(501), T + 4, MAP_A));
    }

    #[test]
    fn what_a_client_that_is_gone_leaves() {
        let mut book = book_with(&[(ALPHA, "Alpha"), (BRAVO, "Bravo")]);
        for uid in [ALPHA, BRAVO] {
            feed(
                &mut book,
                uid,
                list(Some(40), &[record(501, 4_410)]),
                T,
                MAP_A,
            );
            hears(&mut book, uid, &[Event::DialogBegins, Event::BankMenu], T);
        }
        let rev = book.rev();
        let sections = character(&book, ALPHA).warehouse(MAP_A).cloned();
        book.client_gone(ALPHA);
        // The content stays.
        assert_eq!(book.rev(), rev);
        assert_eq!(character(&book, ALPHA).warehouse(MAP_A).cloned(), sections);

        // The menu of the old game client is over.
        assert!(!hears(&mut book, ALPHA, &[count(METEORS, 451)], T + 1));
        // No warehouse is open: on another map a deposit finds none.
        assert!(!feed(
            &mut book,
            ALPHA,
            deposit(record(502, 7_020)),
            T + 2,
            MAP_C
        ));
        assert_eq!(ids(&book, ALPHA, MAP_A), [501]);

        // Bravo's game client is still there.
        assert!(hears(&mut book, BRAVO, &[count(METEORS, 451)], T + 1));
        assert!(feed(
            &mut book,
            BRAVO,
            deposit(record(502, 7_020)),
            T + 2,
            MAP_C
        ));
        assert_eq!(ids(&book, BRAVO, MAP_A), [501, 502]);

        // For a character that is not in the book there is nothing to do.
        let before = book.clone();
        book.client_gone(CHARLIE);
        book.client_gone(0);
        assert_eq!(book, before);
    }

    #[test]
    fn other_messages_do_not_end_the_menu() {
        let mut book = alpha();
        hears(&mut book, ALPHA, &[Event::DialogBegins, Event::BankMenu], T);
        let between = [
            gold(81_000),
            list(Some(40), &[record(501, 4_410)]),
            deposit(record(502, 7_020)),
            withdraw(501),
            compose(&[(117, 4)]),
            total(DRAGONBALLS, 12),
            count(DRAGONBALLS, 11),
            Event::Silver { amount: 9_300 },
            Event::BagItemGone { uid: 502 },
        ];
        for event in between {
            feed(&mut book, ALPHA, event, T + 1, MAP_A);
        }
        assert!(hears(&mut book, ALPHA, &[count(METEORS, 451)], T + 2));
        assert_eq!(bank(&book, ALPHA), Some((Some(451), Some(11))));
    }

    #[test]
    fn a_dialog_in_the_backlog() {
        // The menu's first line sat in the buffer before the reader
        // started. The count that comes live is nobody's.
        let mut book = alpha();
        let old = [Event::DialogBegins, Event::BankMenu];
        assert!(!book.feed(ALPHA, &old, T, None, true));
        assert!(!hears(&mut book, ALPHA, &[count(METEORS, 451)], T + 1));
        assert_eq!(bank(&book, ALPHA), None);

        // A backlog message does not end a menu either.
        hears(&mut book, ALPHA, &old, T + 2);
        assert!(!book.feed(ALPHA, &[Event::DialogEnds], T + 3, None, true));
        assert!(hears(&mut book, ALPHA, &[count(METEORS, 451)], T + 4));
        assert_eq!(bank(&book, ALPHA), Some((Some(451), None)));
    }

    // ---- The Compose Bank ----

    #[test]
    fn the_compose_bank() {
        let mut book = alpha();
        let rev = book.rev();
        assert_eq!(character(&book, ALPHA).compose_bank(), None);

        let first = compose(&[(117, 4), (444, 31), (900, 2)]);
        assert!(feed(&mut book, ALPHA, first, T, MAP_A));
        assert_eq!(book.rev(), rev + 1);
        let said = character(&book, ALPHA)
            .compose_bank()
            .expect("the bank's list came");
        assert_eq!(said.ts, T);
        // All 21 categories are there, from the smallest number up. A
        // category that the list does not name is 0.
        let categories: Vec<u32> = said.amounts.iter().map(|pair| pair.0).collect();
        assert_eq!(categories, COMPOSE_CATEGORIES);
        let named: Vec<(u32, u64)> = said
            .amounts
            .iter()
            .copied()
            .filter(|pair| pair.1 != 0)
            .collect();
        assert_eq!(named, [(117, 4), (444, 31), (900, 2)]);

        // Each list replaces all amounts: a category that is missing now is
        // 0 now.
        assert!(feed(&mut book, ALPHA, compose(&[(444, 30)]), T + 5, MAP_A));
        assert_eq!(composed(&book, ALPHA, 117), Some(0));
        assert_eq!(composed(&book, ALPHA, 444), Some(30));
        assert_eq!(composed(&book, ALPHA, 900), Some(0));
        assert_eq!(book.rev(), rev + 2);

        // The bank lists these amounts once more. Only the time moves.
        assert!(!book.feed(ALPHA, &[compose(&[(444, 30)])], T + 9, None, false));
        let again = character(&book, ALPHA)
            .compose_bank()
            .expect("the bank's list came");
        assert_eq!(again.ts, T + 9);
        assert_eq!(composed(&book, ALPHA, 444), Some(30));
        assert_eq!(book.rev(), rev + 2);
    }

    #[test]
    fn an_unknown_category_is_dropped() {
        let mut book = alpha();
        let pairs = [(118, 7), (119, 99), (0, 5), (4_000_000_000, 1), (1_118, 3)];
        assert!(feed(&mut book, ALPHA, compose(&pairs), T, MAP_A));
        let said = character(&book, ALPHA)
            .compose_bank()
            .expect("the bank's list came");
        let categories: Vec<u32> = said.amounts.iter().map(|pair| pair.0).collect();
        assert_eq!(categories, COMPOSE_CATEGORIES);
        let named: Vec<(u32, u64)> = said
            .amounts
            .iter()
            .copied()
            .filter(|pair| pair.1 != 0)
            .collect();
        assert_eq!(named, [(118, 7)]);

        // A list with no pair of the 21 says the same as one with 0
        // everywhere.
        let mut book = alpha();
        assert!(feed(&mut book, ALPHA, compose(&[(119, 99)]), T, MAP_A));
        assert!(!feed(&mut book, ALPHA, compose(&[]), T + 1, MAP_A));
        assert!(COMPOSE_CATEGORIES
            .iter()
            .all(|&category| composed(&book, ALPHA, category) == Some(0)));
    }

    #[test]
    fn the_last_pair_of_a_category_counts() {
        let mut book = alpha();
        let pairs = [(150, 1), (160, 6), (150, 8), (160, 0)];
        assert!(feed(&mut book, ALPHA, compose(&pairs), T, MAP_A));
        assert_eq!(composed(&book, ALPHA, 150), Some(8));
        assert_eq!(composed(&book, ALPHA, 160), Some(0));
    }

    #[test]
    fn an_empty_compose_bank_is_known_too() {
        let mut book = alpha();
        let rev = book.rev();
        // Nothing in the bank is something to know.
        assert!(feed(&mut book, ALPHA, compose(&[]), T, MAP_A));
        assert_eq!(book.rev(), rev + 1);
        let said = character(&book, ALPHA)
            .compose_bank()
            .expect("the bank's list came");
        assert_eq!(said.ts, T);
        assert!(said.amounts.iter().all(|pair| pair.1 == 0));
        assert_eq!(said.amounts.len(), 21);
    }

    // ---- Backlog, changes and bounds ----

    #[test]
    fn backlog_changes_nothing() {
        let mut filled = alpha();
        for event in one_of_each() {
            feed(&mut filled, ALPHA, event, T, MAP_A);
        }
        // Live, these events changed the book seven times.
        assert_eq!(filled.rev(), alpha().rev() + 7);

        // On a book that knows nothing of the character, and on one that
        // knows a lot.
        for start in [alpha(), filled] {
            let mut book = start.clone();
            for event in one_of_each() {
                assert!(!book.feed(ALPHA, &[event], T + 50, Some(MAP_B), true));
            }
            assert!(!book.feed(ALPHA, &one_of_each(), T + 50, Some(MAP_B), true));
            // Nothing at all: not the content, not a time, not `rev`.
            assert_eq!(book, start);
        }
    }

    #[test]
    fn a_backlog_list_opens_no_warehouse() {
        let mut book = alpha();
        feed(
            &mut book,
            ALPHA,
            list(Some(40), &[record(501, 4_410)]),
            T,
            MAP_A,
        );
        let old = list(Some(20), &[record(601, 5_151)]);
        assert!(!book.feed(ALPHA, &[old], T + 1, Some(MAP_B), true));
        assert!(feed(
            &mut book,
            ALPHA,
            deposit(record(502, 7_020)),
            T + 2,
            MAP_B
        ));
        assert_eq!(maps(&book, ALPHA), [MAP_A]);
        assert_eq!(ids(&book, ALPHA, MAP_A), [501, 502]);
    }

    #[test]
    fn rev_rises_with_every_change_of_content() {
        let mut book = alpha();
        let item = record(501, 4_410);
        // Each step: an event, and whether it changes the content.
        let steps = [
            (list(Some(40), &[item]), true),
            (list(Some(40), &[item]), false),
            (deposit(record(502, 7_020)), true),
            (deposit(record(502, 7_020)), false),
            (withdraw(501), true),
            (withdraw(501), false),
            (gold(0), true),
            (gold(0), false),
            (gold(1), true),
            (Event::DialogBegins, false),
            (Event::BankMenu, false),
            (count(METEORS, 451), true),
            (count(METEORS, 451), false),
            (total(METEORS, 450), true),
            (Event::DialogEnds, false),
            (count(METEORS, 451), false),
            (compose(&[(117, 4)]), true),
            (compose(&[(117, 4)]), false),
            (compose(&[]), true),
            (Event::Silver { amount: 9_300 }, false),
            (Event::BagItemGone { uid: 502 }, false),
        ];
        for (step, (event, changes)) in steps.into_iter().enumerate() {
            let rev = book.rev();
            let now = T + step as u64;
            assert_eq!(
                feed(&mut book, ALPHA, event, now, MAP_A),
                changes,
                "step {step}"
            );
            assert_eq!(book.rev(), rev + u64::from(changes), "step {step}");
        }

        // The events of one message: every change counts.
        let rev = book.rev();
        let several = [gold(2), gold(3), gold(3), gold(4)];
        assert!(book.feed(ALPHA, &several, T + 90, None, false));
        assert_eq!(book.rev(), rev + 3);
        // No event, no change.
        assert!(!book.feed(ALPHA, &[], T + 91, None, false));
        assert_eq!(book.rev(), rev + 3);
    }

    #[test]
    fn a_number_too_large_is_not_believed() {
        assert_eq!(MAX_NUMBER, 9_007_199_254_740_991);
        let large = MAX_NUMBER + 1;
        let good = record(501, 4_410);
        let mut book = alpha();
        let known = [
            list(Some(40), &[good]),
            gold(81_000),
            Event::BankMenu,
            count(METEORS, 451),
            compose(&[(117, 4)]),
        ];
        for event in known {
            feed(&mut book, ALPHA, event, T, MAP_A);
        }

        // One event for each place where a number can be.
        let mut events = vec![
            gold(large),
            gold(u64::MAX),
            count(METEORS, large),
            count(DRAGONBALLS, large),
            total(METEORS, large),
            total(DRAGONBALLS, large),
            compose(&[(117, large)]),
            // A category that the game does not have is dropped, but its
            // amount still makes the whole list unbelievable.
            compose(&[(117, 5), (119, large)]),
            Event::WarehouseDeposit {
                uid: large,
                item: None,
            },
            Event::WarehouseDeposit {
                uid: large,
                item: Some(record(502, 7_020)),
            },
            // These three put no number into the book. They change nothing
            // with a number that fits, and nothing with one that does not.
            withdraw(large),
            Event::Silver { amount: large },
            Event::BagItemGone { uid: large },
        ];
        let too_large = [
            ItemRec { uid: large, ..good },
            ItemRec {
                kind: large,
                ..good
            },
            ItemRec {
                plus: large,
                ..good
            },
            ItemRec {
                dura: large,
                ..good
            },
            ItemRec {
                max_dura: large,
                ..good
            },
            ItemRec {
                socket1: large,
                ..good
            },
            ItemRec {
                socket2: large,
                ..good
            },
            ItemRec {
                enchant: large,
                ..good
            },
        ];
        for bad in too_large {
            events.push(list(Some(40), &[record(503, 5_151), bad]));
            events.push(Event::WarehouseDeposit {
                uid: 502,
                item: Some(bad),
            });
        }
        // Even one in an item that would not be kept.
        let mut long: Vec<ItemRec> = (0..300).map(|place| record(600 + place, 5_151)).collect();
        long[299].plus = large;
        events.push(list(Some(40), &long));

        let before = book.clone();
        let mut closed = false;
        for event in events {
            assert!(
                !feed(&mut book, ALPHA, event.clone(), T + 9, MAP_B),
                "{event:?}"
            );
            // A list closes the open warehouse, and that is all it does.
            let mut after = content_of(&book);
            if let Some(alpha) = after.characters.get_mut(&ALPHA) {
                let open = std::mem::replace(&mut alpha.open, Open::On(MAP_A));
                let listed = matches!(event, Event::WarehouseListed { .. });
                assert_eq!(open == Open::NotKept, listed || closed, "{event:?}");
                closed |= listed;
            }
            assert_eq!(after, content_of(&before), "{event:?}");
        }

        // The largest number itself is believed in every place.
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
        assert!(feed(
            &mut book,
            ALPHA,
            list(Some(u32::MAX), &[good, largest]),
            T + 10,
            MAP_A
        ));
        let after = warehouse(&book, ALPHA, MAP_A);
        assert_eq!(after.capacity, Some(u32::MAX));
        assert_eq!(after.items, [kept(good), kept(largest)]);
        assert!(feed(&mut book, ALPHA, withdraw(MAX_NUMBER), T + 11, MAP_A));
        assert!(feed(&mut book, ALPHA, deposit(largest), T + 12, MAP_A));
        assert_eq!(ids(&book, ALPHA, MAP_A), [501, MAX_NUMBER]);
        assert!(feed(&mut book, ALPHA, gold(MAX_NUMBER), T + 13, MAP_A));
        // The bank's menu still goes on, so the largest count is taken too.
        assert!(feed(
            &mut book,
            ALPHA,
            count(METEORS, MAX_NUMBER),
            T + 14,
            MAP_A
        ));
        assert!(feed(
            &mut book,
            ALPHA,
            total(DRAGONBALLS, MAX_NUMBER),
            T + 15,
            MAP_A
        ));
        assert_eq!(
            bank(&book, ALPHA),
            Some((Some(MAX_NUMBER), Some(MAX_NUMBER)))
        );
        assert!(feed(
            &mut book,
            ALPHA,
            compose(&[(117, MAX_NUMBER)]),
            T + 16,
            MAP_A
        ));
        assert_eq!(composed(&book, ALPHA, 117), Some(MAX_NUMBER));
    }

    #[test]
    fn a_list_not_believed_opens_another() {
        let mut book = alpha();
        feed(
            &mut book,
            ALPHA,
            list(Some(40), &[record(501, 4_410)]),
            T,
            MAP_A,
        );
        let bad = ItemRec {
            dura: MAX_NUMBER + 1,
            ..record(601, 5_151)
        };
        assert!(!feed(
            &mut book,
            ALPHA,
            list(Some(20), &[bad]),
            T + 1,
            MAP_B
        ));
        // What goes in now goes into neither warehouse of the book.
        assert!(!feed(
            &mut book,
            ALPHA,
            deposit(record(502, 7_020)),
            T + 2,
            MAP_B
        ));
        assert_eq!(maps(&book, ALPHA), [MAP_A]);
        assert_eq!(ids(&book, ALPHA, MAP_A), [501]);
    }

    #[test]
    fn all_warehouses_share_one_bound() {
        let names: Vec<(u64, &str)> = (1..=8).map(|uid| (uid, "Charlie")).collect();
        let mut book = book_with(&names);
        let items: Vec<ItemRec> = (1..=200).map(|uid| record(uid, 4_410)).collect();
        let full = list(Some(200), &items);
        // 100 lists of 200 items are as many as fit.
        for number in 0..100 {
            let (uid, map) = (1 + number % 8, 1 + (number / 8) as u32);
            assert!(feed(&mut book, uid, full.clone(), T + number, map));
        }
        assert_eq!(book.stored_items(), MAX_STORED_ITEMS);
        assert!(book.character(1).is_some_and(|c| c.warehouse(1).is_some()));
        // One item more, and the oldest list leaves.
        let one = list(Some(200), &items[..1]);
        assert!(feed(&mut book, 8, one, T + 100, 16));
        assert_eq!(book.stored_items(), MAX_STORED_ITEMS - 199);
        assert!(book.character(1).is_some_and(|c| c.warehouse(1).is_none()));
        assert_eq!(ids(&book, 8, 16), [1]);
    }

    #[test]
    fn a_time_too_large_is_the_largest_number() {
        for late in [MAX_NUMBER, MAX_NUMBER + 1, u64::MAX] {
            let mut book = Book::new();
            assert!(book.admit(ALPHA, "Alpha", 70, late));
            assert!(book.feed(ALPHA, &one_of_each(), late, Some(MAP_A), false));
            let alpha = character(&book, ALPHA);
            assert_eq!(alpha.seen(), MAX_NUMBER);
            let kept = warehouse(&book, ALPHA, MAP_A);
            assert_eq!((kept.ts, kept.listed), (MAX_NUMBER, MAX_NUMBER));
            let gold = alpha.warehouse_gold().expect("the gold was said");
            assert_eq!(gold.ts, MAX_NUMBER);
            let bank = alpha.treasure_bank().expect("the bank said its counts");
            let times = [
                Some(bank.ts),
                bank.meteors.map(|count| count.ts),
                bank.dragonballs.map(|count| count.ts),
            ];
            assert_eq!(times, [Some(MAX_NUMBER); 3]);
            let composed = alpha.compose_bank().expect("the bank's list came");
            assert_eq!(composed.ts, MAX_NUMBER);
        }
    }

    #[test]
    fn messages_fill_no_silver_and_no_bag() {
        let mut book = alpha();
        for event in one_of_each() {
            feed(&mut book, ALPHA, event, T, MAP_A);
        }
        let before = content(&book, ALPHA);
        let rev = book.rev();
        let carried = [
            Event::Silver { amount: 0 },
            Event::Silver { amount: 9_300 },
            Event::BagItemGone { uid: 502 },
            Event::BagItemGone { uid: 503 },
        ];
        for event in carried {
            assert!(!feed(&mut book, ALPHA, event, T + 5, MAP_A));
        }
        // An item that left the bag is not taken out of a warehouse.
        assert_eq!(ids(&book, ALPHA, MAP_A), [502, 503]);
        assert_eq!(content(&book, ALPHA), before);
        assert_eq!(book.rev(), rev);
        // The looks bring the silver and the bag, not the messages.
        assert_eq!(character(&book, ALPHA).silver(), None);
        assert_eq!(character(&book, ALPHA).bag(), None);
    }

    #[test]
    fn from_messages_to_the_book() {
        let mut book = alpha();
        let mut read = |number: u32, payload: Vec<u8>, now: u64| {
            let events = kinds::event(number, &payload, Some(ALPHA));
            book.feed(ALPHA, &events, now, Some(MAP_A), false)
        };
        let number = Value::Varint;

        // 1102: a list with one item, in a warehouse for 40.
        let item = pb::encode(&[(1, number(501)), (2, number(4_410)), (8, number(3))]);
        let listed = pb::encode(&[(2, number(1)), (5, Value::Bytes(&item)), (6, number(40))]);
        assert!(read(1102, listed, T));
        // 1009: the gold of the warehouses.
        let gold = pb::encode(&[(2, number(81_000)), (5, number(9))]);
        assert!(read(1009, gold.clone(), T + 1));
        // 2032: the bank's menu, one message for each line.
        let edge = |kind: u64| pb::encode(&[(5, number(255)), (6, number(kind))]);
        let line = |words: &str| pb::encode(&[(6, number(1)), (7, Value::Bytes(words.as_bytes()))]);
        assert!(!read(2032, edge(200), T + 2));
        assert!(!read(2032, line(MENU_LINE), T + 2));
        assert!(read(2032, line("DragonBalls: 37"), T + 2));
        assert!(read(2032, line("Meteors: 2,912"), T + 2));
        assert!(!read(2032, edge(100), T + 2));
        assert!(!read(2032, line("Meteors: 2,913"), T + 2));
        // 7015: the Compose Bank's list.
        let pair = pb::encode(&[(1, number(117)), (2, number(4))]);
        let amounts = pb::encode(&[(1, number(1)), (2, Value::Bytes(&pair))]);
        assert!(read(7015, amounts, T + 3));
        // A message of another kind says nothing, whatever is in it.
        assert!(!read(1010, gold, T + 4));

        let alpha = character(&book, ALPHA);
        let plus_3 = Item {
            plus: 3,
            ..kept(record(501, 4_410))
        };
        let listed = Warehouse {
            ts: T,
            capacity: Some(40),
            listed: T,
            items: vec![plus_3],
        };
        assert_eq!(alpha.warehouse(MAP_A), Some(&listed));
        let gold = Amount {
            amount: 81_000,
            ts: T + 1,
        };
        assert_eq!(alpha.warehouse_gold(), Some(gold));
        assert_eq!(bank(&book, ALPHA), Some((Some(2_912), Some(37))));
        assert_eq!(composed(&book, ALPHA, 117), Some(4));
        assert_eq!(composed(&book, ALPHA, 118), Some(0));
    }

    // ---- Any events at all ----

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

        /// True once in `times` times.
        fn once_in(&mut self, times: usize) -> bool {
            self.below(times) == 0
        }

        fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
            choices[self.below(choices.len())]
        }

        /// A number that is often small, and sometimes at an edge of what
        /// the book holds.
        fn number(&mut self) -> u64 {
            match self.below(24) {
                0 => 0,
                1 => MAX_NUMBER,
                2 => MAX_NUMBER + 1,
                3 => u64::MAX,
                _ => self.roll() % 5_000,
            }
        }

        /// The id of an item. There are few, so that a deposit or a
        /// withdrawal often meets an item that is there.
        fn item_id(&mut self) -> u64 {
            match self.below(40) {
                0 => 0,
                1 => MAX_NUMBER,
                2 => MAX_NUMBER + 1,
                _ => 600 + self.below(12) as u64,
            }
        }
    }

    /// What kind of sequence one round is.
    #[derive(Clone, Copy)]
    struct Mood {
        /// How many steps the sequence has.
        steps: usize,
        /// How many maps the character walks on.
        maps: u32,
        /// Lists come often, and Alpha hears nearly all of it.
        many_lists: bool,
        /// Lists are often as long as a warehouse can be, or longer.
        long_lists: bool,
        /// More characters than the book holds ask to come in.
        crowd: bool,
    }

    fn some_mood(dice: &mut Dice) -> Mood {
        let plain = Mood {
            steps: 1 + dice.below(40),
            maps: 4,
            many_lists: false,
            long_lists: false,
            crowd: false,
        };
        match dice.below(16) {
            0 => Mood {
                crowd: true,
                ..plain
            },
            1 => Mood {
                steps: 300,
                maps: 40,
                many_lists: true,
                ..plain
            },
            2 => Mood {
                long_lists: true,
                ..plain
            },
            _ => plain,
        }
    }

    fn some_record(dice: &mut Dice) -> ItemRec {
        let mut one = record(dice.item_id(), 1 + dice.roll() % 900);
        if dice.once_in(3) {
            one.plus = dice.roll() % 13;
            one.dura = dice.number();
            one.socket1 = dice.pick(&[0, 13, 255]);
        }
        one
    }

    fn some_list(dice: &mut Dice, mood: Mood) -> Vec<ItemRec> {
        let length = if mood.long_lists && dice.once_in(2) {
            dice.pick(&[199, 200, 201, 1_001])
        } else {
            dice.below(7)
        };
        let mut items: Vec<ItemRec> = (0..length as u64)
            .map(|place| {
                if length > 20 {
                    record(10_000 + place, 1 + place % 7)
                } else {
                    some_record(dice)
                }
            })
            .collect();
        // Now and then one item of a long list has a number that does not
        // fit.
        if length > 20 && dice.once_in(8) {
            let place = dice.below(length);
            items[place].enchant = MAX_NUMBER + 1;
        }
        items
    }

    fn some_pairs(dice: &mut Dice) -> Vec<(u32, u64)> {
        let length = dice.below(30);
        (0..length)
            .map(|_| {
                let category = match dice.below(8) {
                    0 => dice.roll() as u32,
                    1 => 0,
                    _ => dice.pick(&COMPOSE_CATEGORIES),
                };
                let amount = match dice.below(60) {
                    0 => MAX_NUMBER + 1,
                    1 => MAX_NUMBER,
                    _ => dice.roll() % 40,
                };
                (category, amount)
            })
            .collect()
    }

    fn some_event(dice: &mut Dice, mood: Mood) -> Event {
        if mood.many_lists && dice.once_in(2) {
            return list(Some(40), &some_list(dice, mood));
        }
        match dice.below(18) {
            0..=2 => {
                let capacity = dice.pick(&[None, Some(0), Some(40), Some(60), Some(u32::MAX)]);
                list(capacity, &some_list(dice, mood))
            }
            3..=5 => Event::WarehouseDeposit {
                uid: dice.item_id(),
                item: (!dice.once_in(4)).then(|| some_record(dice)),
            },
            6 | 7 => withdraw(dice.item_id()),
            8 => gold(dice.number()),
            9 => Event::DialogBegins,
            10 => Event::DialogEnds,
            11 => Event::BankMenu,
            12 | 13 => count(dice.pick(&[METEORS, DRAGONBALLS]), dice.number()),
            14 => total(dice.pick(&[METEORS, DRAGONBALLS]), dice.number()),
            15 => compose(&some_pairs(dice)),
            16 => Event::Silver {
                amount: dice.number(),
            },
            _ => Event::BagItemGone {
                uid: dice.item_id(),
            },
        }
    }

    fn some_map(dice: &mut Dice, mood: Mood) -> Option<u32> {
        match dice.below(12) {
            0 => None,
            1 => Some(0),
            2 => Some(dice.roll() as u32),
            _ => Some(1_000 + (dice.roll() % u64::from(mood.maps)) as u32),
        }
    }

    fn some_time(dice: &mut Dice, step: usize) -> u64 {
        match dice.below(30) {
            0 => 0,
            1 => MAX_NUMBER + 1,
            2 => u64::MAX,
            _ => T + 3 * step as u64,
        }
    }

    fn some_character(dice: &mut Dice, mood: Mood) -> u64 {
        if mood.many_lists && !dice.once_in(10) {
            return ALPHA;
        }
        match dice.below(16) {
            0 => 0,
            1 => MAX_NUMBER + 1,
            2 => 40_000 + dice.below(70) as u64,
            3..=5 => BRAVO,
            6 | 7 => CHARLIE,
            _ => ALPHA,
        }
    }

    fn some_name(dice: &mut Dice) -> String {
        match dice.below(12) {
            0 => String::new(),
            1 => "b".repeat(33),
            2 => "\u{e9}".repeat(32),
            3 => String::from("Bravo"),
            4 => String::from("Charlie"),
            _ => String::from("Alpha"),
        }
    }

    /// What the book says of one character, without any time.
    #[derive(Debug, PartialEq)]
    struct Content {
        name: String,
        level: u32,
        warehouses: Vec<(u32, Option<u32>, Vec<Item>)>,
        gold: Option<u64>,
        bank: Option<(Option<u64>, Option<u64>)>,
        composed: Option<[(u32, u64); 21]>,
    }

    fn content(book: &Book, uid: u64) -> Option<Content> {
        let character = book.character(uid)?;
        Some(Content {
            name: character.name().to_owned(),
            level: character.level(),
            warehouses: character
                .warehouses()
                .map(|(map, kept)| (map, kept.capacity, kept.items.clone()))
                .collect(),
            gold: character.warehouse_gold().map(|gold| gold.amount),
            bank: bank(book, uid),
            composed: character.compose_bank().map(|bank| bank.amounts),
        })
    }

    /// The most of each thing that any book of the sequences held.
    #[derive(Debug, Default, PartialEq)]
    struct Most {
        characters: usize,
        warehouses: usize,
        items: usize,
    }

    /// Checks what every book must keep to, whatever was given to it.
    fn check(book: &Book, most: &mut Most) {
        let fits = |number: u64| number <= MAX_NUMBER;
        let count = book.characters().count();
        assert!(count <= MAX_CHARACTERS);
        most.characters = most.characters.max(count);
        let mut last = 0;
        for character in book.characters() {
            // From the smallest id up, so no id is 0 and none comes twice.
            assert!(character.uid() > last && fits(character.uid()));
            last = character.uid();
            let length = character.name().chars().count();
            assert!((1..=MAX_NAME).contains(&length));
            assert!(fits(character.seen()));

            let warehouses = character.warehouses().count();
            assert!(warehouses <= MAX_WAREHOUSES);
            most.warehouses = most.warehouses.max(warehouses);
            for (map, kept) in character.warehouses() {
                assert_ne!(map, 0);
                assert!(kept.items.len() <= MAX_WAREHOUSE_ITEMS);
                most.items = most.items.max(kept.items.len());
                assert!(fits(kept.ts) && fits(kept.listed));
                assert_eq!(kept.npc(), 0);
                for item in &kept.items {
                    let numbers = [
                        item.uid,
                        item.kind,
                        item.plus,
                        item.dura,
                        item.max_dura,
                        item.socket1,
                        item.socket2,
                        item.enchant,
                    ];
                    assert!(numbers.into_iter().all(fits));
                    assert_eq!(item.legendary, 0);
                }
            }
            if let Some(gold) = character.warehouse_gold() {
                assert!(fits(gold.amount) && fits(gold.ts));
            }
            if let Some(bank) = character.treasure_bank() {
                assert!(fits(bank.ts));
                // A bank is there because a count was said.
                assert!(bank.meteors.is_some() || bank.dragonballs.is_some());
                for said in [bank.meteors, bank.dragonballs].into_iter().flatten() {
                    assert!(fits(said.amount) && fits(said.ts));
                }
            }
            if let Some(bank) = character.compose_bank() {
                assert!(fits(bank.ts));
                let categories: Vec<u32> = bank.amounts.iter().map(|pair| pair.0).collect();
                assert_eq!(categories, COMPOSE_CATEGORIES);
                assert!(bank.amounts.iter().all(|pair| fits(pair.1)));
            }
        }
    }

    #[test]
    fn arbitrary_event_sequences_never_panic() {
        let mut dice = Dice(70_152_032);
        let mut most = Most::default();
        let (mut feeds, mut changes) = (0_u32, 0_u32);
        let (mut looks, mut news) = (0_u32, 0_u32);
        for _ in 0..5_000 {
            let mood = some_mood(&mut dice);
            let mut book = Book::new();
            if !dice.once_in(4) {
                book.admit(ALPHA, "Alpha", 70, T);
            }
            if mood.crowd {
                for number in 0..70 {
                    book.admit(40_000 + number, "Charlie", 30, T);
                }
            }
            for step in 0..mood.steps {
                let uid = some_character(&mut dice, mood);
                let now = some_time(&mut dice, step);
                let before = content(&book, uid);
                let rev = book.rev();
                match dice.below(12) {
                    0 | 1 => {
                        // A look. Often it shows what the book holds.
                        let name = some_name(&mut dice);
                        let level = dice.pick(&[70, 70, 70, 71, 0, u32::MAX]);
                        let changed = book.admit(uid, &name, level, now);
                        assert_eq!(changed, content(&book, uid) != before);
                        assert_eq!(book.rev(), rev + u64::from(changed));
                        looks += 1;
                        news += u32::from(changed);
                    }
                    2 => {
                        if dice.once_in(2) {
                            book.messages_missed(uid);
                        } else {
                            book.client_gone(uid);
                        }
                        assert_eq!(content(&book, uid), before);
                        assert_eq!(book.rev(), rev);
                    }
                    3 => {
                        // One message with several events.
                        let events: Vec<Event> = (0..2 + dice.below(3))
                            .map(|_| some_event(&mut dice, mood))
                            .collect();
                        let map = some_map(&mut dice, mood);
                        let changed = book.feed(uid, &events, now, map, false);
                        let rose = book.rev() - rev;
                        assert_eq!(changed, rose > 0);
                        assert!(rose <= events.len() as u64);
                        assert!(changed || content(&book, uid) == before);
                    }
                    _ => {
                        let event = some_event(&mut dice, mood);
                        let map = some_map(&mut dice, mood);
                        let backlog = dice.once_in(12);
                        let changed =
                            book.feed(uid, std::slice::from_ref(&event), now, map, backlog);
                        // The answer, `rev` and the content say the same.
                        assert_eq!(changed, content(&book, uid) != before, "{event:?}");
                        assert_eq!(book.rev(), rev + u64::from(changed));
                        assert!(!(changed && (backlog || before.is_none())));
                        feeds += 1;
                        changes += u32::from(changed);
                    }
                }
                check(&book, &mut most);
            }
        }
        // The sequences reached every bound, and none went past one.
        let bounds = Most {
            characters: MAX_CHARACTERS,
            warehouses: MAX_WAREHOUSES,
            items: MAX_WAREHOUSE_ITEMS,
        };
        assert_eq!(most, bounds);
        // Many of the events changed a book, and many did not. The same
        // goes for the looks.
        for (some, all) in [(changes, feeds), (news, looks)] {
            assert!(some > all / 10 && all - some > all / 10, "{some} of {all}");
        }
    }
}
