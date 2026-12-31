//! Five kinds of the game's messages, read into plain events.
//!
//! Every message that the game client receives has a number. The number says
//! what kind of message it is. This module looks into five kinds, and only
//! for what belongs to the person's own character:
//!
//! | number | the message | what is read from it |
//! |---|---|---|
//! | 1102 | the warehouse | its whole list, a deposit, a withdrawal |
//! | 1009 | an item message | the warehouse's gold, an item gone from the bag |
//! | 1017 | attributes | the own character's silver |
//! | 2032 | what an NPC says | where a dialog begins and ends, the Treasure Bank's counts |
//! | 7015 | the Compose Bank | its amounts |
//!
//! [`event`] is the one way in. It gives [`Event`]s: plain values that hold
//! numbers and nothing else.
//!
//! ```
//! use ccomem_core::kinds::{self, Event};
//! use ccomem_core::pb::{self, Value};
//!
//! // Message 1009 with action 9 carries the gold of the warehouse.
//! let payload = pb::encode(&[(2, Value::Varint(3_900)), (5, Value::Varint(9))]);
//! assert_eq!(
//!     kinds::event(1009, &payload, None),
//!     [Event::WarehouseGold { amount: 3_900 }]
//! );
//!
//! // A message of any other kind gives nothing, whatever is in it.
//! assert!(kinds::event(1010, &payload, None).is_empty());
//! ```
//!
//! # What is not read
//!
//! - A message with any other number is dropped by its number. Not one byte
//!   of its payload is read. Chat, other players and movement are such
//!   messages.
//! - Of message 1017 only the records about the own character are used. When
//!   the caller knows no own character, the message is not read at all.
//! - Of message 2032 a line of text is compared with the fixed sentences of
//!   the Treasure Bank. An event says which sentence it was and which number
//!   was in it. The text is not kept, not given back and not written
//!   anywhere.
//! - Nothing here turns a payload into text.
//!
//! # How a message is read
//!
//! The payload is protobuf and is read with [`crate::pb`]. A payload that is
//! not sound protobuf gives nothing. A payload with no field gives nothing.
//!
//! A field that should be there once is read as its last value. A number may
//! be a varint or a fixed value. Where a number is expected and the field
//! holds bytes, the field counts as missing.
//!
//! No input makes [`event`] panic.

use crate::pb::{self, Message, Value};

/// Message 1102: the warehouse.
pub const WAREHOUSE: u32 = 1102;

/// Message 1009: an item message. Two of its actions are read.
pub const ITEM: u32 = 1009;

/// Message 1017: attributes of characters. The own character's silver is
/// read.
pub const ATTRIBUTES: u32 = 1017;

/// Message 2032: what an NPC says, one piece in each message.
pub const NPC_SAYS: u32 = 2032;

/// Message 7015: the Compose Bank.
pub const COMPOSE_BANK: u32 = 7015;

/// The five kinds that are looked into. Every other kind is dropped unread.
pub const KINDS: [u32; 5] = [WAREHOUSE, ITEM, ATTRIBUTES, NPC_SAYS, COMPOSE_BANK];

/// The most events that one message gives.
pub const MAX_EVENTS: usize = 8;

/// The most item records that are taken from one list of a warehouse. The
/// game's own lists have 80 at most.
pub const MAX_ITEMS: usize = 1_000;

/// The 21 categories of the Compose Bank, by the numbers that message 7015
/// has for them, from the smallest up. Each stands for a kind of equipment.
/// Their names are not this program's business.
pub const COMPOSE_CATEGORIES: [u32; 21] = [
    111, 113, 114, 117, 118, 120, 121, 130, 131, 132, 133, 134, 150, 151, 152, 160, 421, 444, 500,
    555, 900,
];

/// One item as a warehouse message describes it, or as the game client's
/// memory holds it. Each field is the number that the record holds, as wide
/// as a message can write a number. A field that the record leaves out is 0.
/// There are no names of items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemRec {
    /// The id of this one item. Never 0.
    pub uid: u64,
    /// The item type number: what kind of item it is. Never 0.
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
    /// The legendary id, 0 for none. Only memory knows it: a message does not
    /// say it, and then it is 0.
    pub legendary: u64,
    /// The number of the effect of a worn piece, 0 for none. Only memory
    /// knows it, as the legendary id.
    pub effect: u64,
}

/// One of the two things that the Treasure Bank keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Treasure {
    /// Meteors.
    Meteors,
    /// DragonBalls.
    DragonBalls,
}

/// What one message says about the own character's things.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 1102: the whole list of the warehouse that the character has open.
    /// The message does not say which warehouse it is.
    WarehouseListed {
        /// How many items the warehouse can hold. `None` when the message has
        /// no such number, or one that does not fit.
        capacity: Option<u32>,
        /// The items in the order of the message, at most [`MAX_ITEMS`].
        items: Vec<ItemRec>,
    },
    /// 1102: one item went from the bag into the open warehouse.
    WarehouseDeposit {
        /// The id of the item as the message itself names it. 0 when it
        /// names none. Then `item` is there.
        uid: u64,
        /// The record of the item: the first one in the message that can be
        /// read. `None` when there is none. Then `uid` is not 0.
        item: Option<ItemRec>,
    },
    /// 1102: one item went from the open warehouse to the bag.
    WarehouseWithdraw {
        /// The id of the item. Never 0.
        uid: u64,
    },
    /// 1009: how much gold the character's warehouses hold. It is one amount
    /// for all of them.
    WarehouseGold {
        /// The gold. 0 when the message has no amount.
        amount: u64,
    },
    /// 1009: the server took an item out of the bag.
    BagItemGone {
        /// The id of the item. Never 0.
        uid: u64,
    },
    /// 1017: the server says how much silver the own character carries.
    Silver {
        /// The silver. 0 when the record has no amount.
        amount: u64,
    },
    /// 2032: an NPC's dialog begins.
    DialogBegins,
    /// 2032: an NPC's dialog ends.
    DialogEnds,
    /// 2032: the first line of the Treasure Bank's menu. The count lines that
    /// come after it, before the dialog ends, are the bank's.
    BankMenu,
    /// 2032: a bare count line, such as the bank's menu has two of. Other
    /// NPCs can say such a line too. So it is the bank's only after
    /// [`Event::BankMenu`] in the same dialog.
    BankCount {
        /// What was counted.
        which: Treasure,
        /// How many the line names.
        total: u64,
    },
    /// 2032: one of the bank's three whole sentences with a total in them.
    /// Such a sentence needs no menu before it. It counts wherever it comes.
    BankSaid {
        /// What the total is of.
        which: Treasure,
        /// How many the bank says it holds now.
        total: u64,
    },
    /// 7015: what the Compose Bank holds.
    ComposeBank {
        /// The amount of each category: always the 21 of
        /// [`COMPOSE_CATEGORIES`], each once, in that order. A category that
        /// the message does not name has 0.
        amounts: Vec<(u32, u64)>,
    },
}

/// The events that one message gives.
///
/// `number` says what kind of message it is, and `payload` is what follows
/// its header. `own_uid` is the id of the person's own character, when the
/// caller knows it. Only message 1017 needs it.
///
/// The list is empty for a message that says nothing about the own
/// character's things. It never holds more than [`MAX_EVENTS`] events. Only
/// message 1017 can give more than one.
///
/// For a number that is not one of [`KINDS`], the payload is not read.
pub fn event(number: u32, payload: &[u8], own_uid: Option<u64>) -> Vec<Event> {
    read(number, own_uid, || payload)
}

/// One of the five kinds, with what the reading of it needs.
enum Kind {
    Warehouse,
    Item,
    /// With the id of the own character.
    Attributes(u64),
    NpcSays,
    ComposeBank,
}

/// Does the work of [`event`]. The payload is not handed over but asked for,
/// and only after the number was found to be one of the five. That is what
/// lets a test hold that other messages are never looked into.
fn read<'a>(number: u32, own_uid: Option<u64>, payload: impl FnOnce() -> &'a [u8]) -> Vec<Event> {
    let kind = match number {
        WAREHOUSE => Kind::Warehouse,
        ITEM => Kind::Item,
        // Nobody has the id 0. A record without an id reads as 0, and it
        // must not become the own character's.
        ATTRIBUTES => match own_uid {
            Some(own) if own != 0 => Kind::Attributes(own),
            _ => return Vec::new(),
        },
        NPC_SAYS => Kind::NpcSays,
        COMPOSE_BANK => Kind::ComposeBank,
        _ => return Vec::new(),
    };
    let Some(message) = pb::try_decode(payload()) else {
        return Vec::new();
    };
    if message.is_empty() {
        return Vec::new();
    }
    match kind {
        Kind::Warehouse => warehouse(&message).into_iter().collect(),
        Kind::Item => item(&message).into_iter().collect(),
        Kind::Attributes(own) => silver(&message, own),
        Kind::NpcSays => npc_says(&message).into_iter().collect(),
        Kind::ComposeBank => vec![compose_bank(&message)],
    }
}

/// The last value of a field as a number. `None` when the message has no
/// such field, and when the field holds bytes.
fn number(message: &Message<'_>, field: u32) -> Option<u64> {
    pb::one(message, field).and_then(Value::int)
}

/// The same, with 0 for a number that is not there. The game leaves a field
/// that is 0 out of a message.
fn number_or_0(message: &Message<'_>, field: u32) -> u64 {
    number(message, field).unwrap_or(0)
}

/// A number that stands for one thing: an id, or an item type. 0 stands for
/// nothing, so it reads as missing.
fn nonzero(message: &Message<'_>, field: u32) -> Option<u64> {
    number(message, field).filter(|&number| number != 0)
}

// ---- Message 1102: the warehouse ----

/// Field 2 of message 1102: what the message does. It is one of the three
/// actions below. With any other number the message gives nothing.
const WAREHOUSE_ACTION: u32 = 2;

/// Action 1: the message is the whole list of the open warehouse.
const ACTION_LIST: u64 = 1;

/// Action 2: one item was put into the open warehouse.
const ACTION_DEPOSIT: u64 = 2;

/// Action 3: one item was taken out of the open warehouse.
const ACTION_WITHDRAW: u64 = 3;

/// Field 4 of message 1102: the id of the one item that a deposit or a
/// withdrawal moves.
const WAREHOUSE_MOVED: u32 = 4;

/// Field 5 of message 1102, any number of times: one item record each.
const WAREHOUSE_RECORD: u32 = 5;

/// Field 6 of message 1102: how many items the warehouse can hold.
const WAREHOUSE_CAPACITY: u32 = 6;

/// Field 1 of an item record: the id of the item. A record without it is
/// not a record.
const RECORD_UID: u32 = 1;

/// Field 2 of an item record: the item type number. A record without it is
/// not a record.
const RECORD_KIND: u32 = 2;

/// Field 4 of an item record: the first socket.
const RECORD_SOCKET1: u32 = 4;

/// Field 5 of an item record: the second socket.
const RECORD_SOCKET2: u32 = 5;

/// Field 8 of an item record: the plus.
const RECORD_PLUS: u32 = 8;

/// Field 10 of an item record: the durability that is left.
const RECORD_DURA: u32 = 10;

/// Field 11 of an item record: the durability of the whole item.
const RECORD_MAX_DURA: u32 = 11;

/// Field 12 of an item record: the enchant number.
const RECORD_ENCHANT: u32 = 12;

/// Reads message 1102.
fn warehouse(message: &Message<'_>) -> Option<Event> {
    match number(message, WAREHOUSE_ACTION)? {
        ACTION_LIST => Some(Event::WarehouseListed {
            capacity: number(message, WAREHOUSE_CAPACITY)
                .and_then(|capacity| u32::try_from(capacity).ok()),
            items: records(message).take(MAX_ITEMS).collect(),
        }),
        ACTION_DEPOSIT => {
            let uid = nonzero(message, WAREHOUSE_MOVED);
            let item = records(message).next();
            if uid.is_none() && item.is_none() {
                return None;
            }
            Some(Event::WarehouseDeposit {
                uid: uid.unwrap_or(0),
                item,
            })
        }
        ACTION_WITHDRAW => {
            nonzero(message, WAREHOUSE_MOVED).map(|uid| Event::WarehouseWithdraw { uid })
        }
        _ => None,
    }
}

/// Every item record that a warehouse message holds, in the message's
/// order. What is in the field of the records but is not a record is left
/// out.
fn records<'m>(message: &'m Message<'_>) -> impl Iterator<Item = ItemRec> + 'm {
    pb::many(message, WAREHOUSE_RECORD)
        .iter()
        .filter_map(|value| item_record(value.bytes()?))
}

/// Reads one item record. `None` for bytes that are not a message, and for a
/// message without an id or without an item type.
fn item_record(bytes: &[u8]) -> Option<ItemRec> {
    let record = pb::try_decode(bytes)?;
    Some(ItemRec {
        uid: nonzero(&record, RECORD_UID)?,
        kind: nonzero(&record, RECORD_KIND)?,
        plus: number_or_0(&record, RECORD_PLUS),
        dura: number_or_0(&record, RECORD_DURA),
        max_dura: number_or_0(&record, RECORD_MAX_DURA),
        socket1: number_or_0(&record, RECORD_SOCKET1),
        socket2: number_or_0(&record, RECORD_SOCKET2),
        enchant: number_or_0(&record, RECORD_ENCHANT),
        legendary: 0,
        effect: 0,
    })
}

// ---- Message 1009: an item message ----

/// Field 1 of message 1009: the id of the item that the message is about.
const ITEM_UID: u32 = 1;

/// Field 2 of message 1009: a number that belongs to the action. For the
/// gold of the warehouse it is the amount.
const ITEM_AMOUNT: u32 = 2;

/// Field 5 of message 1009: what the message does. Two actions are read.
/// With any other number the message gives nothing.
const ITEM_ACTION: u32 = 5;

/// Action 3: the item left the bag.
const ACTION_GONE: u64 = 3;

/// Action 9: the message carries the gold of the warehouse.
const ACTION_GOLD: u64 = 9;

/// Reads message 1009.
fn item(message: &Message<'_>) -> Option<Event> {
    match number(message, ITEM_ACTION)? {
        ACTION_GONE => nonzero(message, ITEM_UID).map(|uid| Event::BagItemGone { uid }),
        ACTION_GOLD => Some(Event::WarehouseGold {
            amount: number_or_0(message, ITEM_AMOUNT),
        }),
        _ => None,
    }
}

// ---- Message 1017: attributes ----

/// Field 1 of message 1017, any number of times: one record each. A record
/// says that one attribute of one character has a new value.
const ATTRIBUTE_RECORD: u32 = 1;

/// Field 1 of an attribute record: the id of the character.
const ATTRIBUTE_WHO: u32 = 1;

/// Field 2 of an attribute record: which attribute it is.
const ATTRIBUTE_WHICH: u32 = 2;

/// Field 3 of an attribute record: the new value.
const ATTRIBUTE_VALUE: u32 = 3;

/// The attribute that is the silver a character carries.
const SILVER: u64 = 5;

/// The attributes that the server tells a client of its own character and of
/// nobody else.
///
/// - 5: the silver carried.
/// - 6: the experience gained towards the next level.
/// - 10: the stamina left.
/// - 29: how full the bar is that opens the XP skills.
const OWN_ONLY: [u64; 4] = [SILVER, 6, 10, 29];

/// Whose character a client plays, as the server sees it: the ids of the
/// records in a message 1017 that carry an attribute only the own character
/// is told. Each id once, at most [`MAX_EVENTS`] of them. There is one, or
/// none.
///
/// For another message the payload is not read, and the list is empty.
pub fn own_only(number: u32, payload: &[u8]) -> Vec<u64> {
    let mut ids = Vec::new();
    if number != ATTRIBUTES {
        return ids;
    }
    let Some(message) = pb::try_decode(payload) else {
        return ids;
    };
    for value in pb::many(&message, ATTRIBUTE_RECORD) {
        let Some(record) = value.bytes().and_then(pb::try_decode) else {
            continue;
        };
        let named = nonzero(&record, ATTRIBUTE_WHO);
        let own = OWN_ONLY.contains(&number_or_0(&record, ATTRIBUTE_WHICH));
        if let Some(uid) = named.filter(|uid| own && !ids.contains(uid)) {
            ids.push(uid);
            if ids.len() == MAX_EVENTS {
                break;
            }
        }
    }
    ids
}

/// Reads message 1017 for the character with the id `own`: one event for
/// each record of that character's silver, in the order of the message.
///
/// Of more than [`MAX_EVENTS`] such records the last ones are given. The
/// last event is then still the last word of the server.
fn silver(message: &Message<'_>, own: u64) -> Vec<Event> {
    let mut events: Vec<Event> = pb::many(message, ATTRIBUTE_RECORD)
        .iter()
        .rev()
        .filter_map(|value| own_silver(value.bytes()?, own))
        .take(MAX_EVENTS)
        .map(|amount| Event::Silver { amount })
        .collect();
    events.reverse();
    events
}

/// The amount in one attribute record, when the record is the silver of the
/// character with the id `own`. Nothing of anybody else's record is used.
fn own_silver(bytes: &[u8], own: u64) -> Option<u64> {
    let record = pb::try_decode(bytes)?;
    let is_own_silver = number_or_0(&record, ATTRIBUTE_WHO) == own
        && number_or_0(&record, ATTRIBUTE_WHICH) == SILVER;
    is_own_silver.then(|| number_or_0(&record, ATTRIBUTE_VALUE))
}

// ---- Message 2032: what an NPC says ----

/// Field 5 of message 2032. It holds [`EDGE_MARK`] in the message that
/// begins a dialog and in the one that ends it.
const DIALOG_EDGE: u32 = 5;

/// What field 5 holds at the two edges of a dialog.
const EDGE_MARK: u64 = 255;

/// Field 6 of message 2032: what kind of message of a dialog this is. Three
/// kinds are read. With any other number the message gives nothing.
const DIALOG_KIND: u32 = 6;

/// Kind 1: a line of text that the NPC says.
const KIND_LINE: u64 = 1;

/// Kind 100, with the mark of an edge: the dialog ends.
const KIND_ENDS: u64 = 100;

/// Kind 200, with the mark of an edge: the dialog begins.
const KIND_BEGINS: u64 = 200;

/// Field 7 of message 2032: the text of a line.
const DIALOG_TEXT: u32 = 7;

/// The first line of the Treasure Bank's menu.
const BANK_MENU: &str = "You may deposit an unlimited amount of Meteors and DragonBalls.";

/// One part of a sentence that the Treasure Bank says.
enum Part {
    /// These words, letter for letter.
    Words(&'static str),
    /// A number that is read and left: how many were moved.
    Moved,
    /// The number that the sentence is read for: how many the bank holds.
    Total,
    /// What the bank counts: "Meteor" or "DragonBall", and an "s" after it
    /// when there is one.
    Which,
}

/// A bare count line, such as the bank's menu has: "Meteors: 3,580".
const COUNT_LINE: &[Part] = &[Part::Which, Part::Words(": "), Part::Total];

/// The three whole sentences with a total in them. The bank says them
/// before a withdrawal, after a withdrawal and after a deposit.
const TOTAL_SENTENCES: [&[Part]; 3] = [
    &[
        Part::Words("You have "),
        Part::Total,
        Part::Words(" "),
        Part::Which,
        Part::Words(". How many would you like to withdraw?"),
    ],
    &[
        Part::Words("You have withdrawn "),
        Part::Moved,
        Part::Words(" "),
        Part::Which,
        Part::Words(". You have "),
        Part::Total,
        Part::Words(" left."),
    ],
    &[
        Part::Words("You have deposited "),
        Part::Moved,
        Part::Words(" "),
        Part::Which,
        Part::Words(". You now have "),
        Part::Total,
        Part::Words(" in total."),
    ],
];

/// The most digits that a number of the bank has. A longer one is not a
/// number, so a total is always below 10^15.
const MAX_DIGITS: usize = 15;

/// The most digits before the first separator of a number that is written
/// with separators, such as "3,580".
const MAX_LEADING_DIGITS: usize = 3;

/// The most groups of a separator and three digits that such a number has.
const MAX_GROUPS: usize = 4;

/// Reads message 2032.
fn npc_says(message: &Message<'_>) -> Option<Event> {
    let at_an_edge = number(message, DIALOG_EDGE) == Some(EDGE_MARK);
    match number(message, DIALOG_KIND)? {
        KIND_BEGINS if at_an_edge => Some(Event::DialogBegins),
        KIND_ENDS if at_an_edge => Some(Event::DialogEnds),
        KIND_LINE => {
            let text = pb::one(message, DIALOG_TEXT)?.bytes()?;
            // The text ends before its first zero byte, as `pb::text` ends
            // it.
            bank_line(text.split(|&byte| byte == 0).next()?)
        }
        _ => None,
    }
}

/// What a line of text is, when it is one of the Treasure Bank's lines. The
/// line is only compared. Nothing of it is copied or kept.
fn bank_line(line: &[u8]) -> Option<Event> {
    if line == BANK_MENU.as_bytes() {
        return Some(Event::BankMenu);
    }
    if let Some((which, total)) = is_sentence(line, COUNT_LINE) {
        return Some(Event::BankCount { which, total });
    }
    TOTAL_SENTENCES
        .iter()
        .find_map(|sentence| is_sentence(line, sentence))
        .map(|(which, total)| Event::BankSaid { which, total })
}

/// Compares a line with one sentence, part by part. Gives what the line
/// counts and the total that it names, when the line is that sentence from
/// its first byte to its last.
fn is_sentence(line: &[u8], sentence: &[Part]) -> Option<(Treasure, u64)> {
    let mut rest = line;
    let mut which = None;
    let mut total = None;
    for part in sentence {
        rest = match part {
            Part::Words(words) => rest.strip_prefix(words.as_bytes())?,
            Part::Moved => number_at(rest)?.1,
            Part::Total => {
                let (number, rest) = number_at(rest)?;
                total = Some(number);
                rest
            }
            Part::Which => {
                let (treasure, rest) = treasure_at(rest)?;
                which = Some(treasure);
                rest
            }
        };
    }
    if !rest.is_empty() {
        return None;
    }
    Some((which?, total?))
}

/// Takes the name of a treasure from the front of a line. Gives the treasure
/// and what follows its name.
fn treasure_at(line: &[u8]) -> Option<(Treasure, &[u8])> {
    let (treasure, rest) = match line.strip_prefix(b"Meteor") {
        Some(rest) => (Treasure::Meteors, rest),
        None => (Treasure::DragonBalls, line.strip_prefix(b"DragonBall")?),
    };
    Some((treasure, rest.strip_prefix(b"s").unwrap_or(rest)))
}

/// Takes a number from the front of a line: every digit and every separator
/// up to the first byte that is neither. Gives the number and what follows
/// it. `None` when what was taken is not a number as the bank writes one.
fn number_at(line: &[u8]) -> Option<(u64, &[u8])> {
    let length = line
        .iter()
        .take_while(|byte| byte.is_ascii_digit() || **byte == b',')
        .count();
    let (written, rest) = line.split_at_checked(length)?;
    Some((bank_number(written)?, rest))
}

/// Reads a number as the bank writes one. It is either 1 to 15 digits, or 1
/// to 3 digits and then 1 to 4 groups of a separator and three digits:
/// "3580", "3,580", "86,420,135". Anything else is not a number.
fn bank_number(written: &[u8]) -> Option<u64> {
    let mut groups = written.split(|&byte| byte == b',');
    let leading = groups.next()?;
    let mut separated = 0_usize;
    for group in groups {
        if group.len() != 3 {
            return None;
        }
        separated += 1;
    }
    let most = if separated == 0 {
        MAX_DIGITS
    } else {
        MAX_LEADING_DIGITS
    };
    if leading.is_empty() || leading.len() > most || separated > MAX_GROUPS {
        return None;
    }
    // At most 15 digits are left by now, so the number fits with room.
    written
        .iter()
        .filter(|&&byte| byte != b',')
        .try_fold(0_u64, |number, &byte| {
            let digit = char::from(byte).to_digit(10)?;
            number.checked_mul(10)?.checked_add(u64::from(digit))
        })
}

// ---- Message 7015: the Compose Bank ----

/// Field 2 of message 7015, any number of times: one pair each. A pair is a
/// category and the amount that the bank holds of it. The message leaves a
/// category that the bank holds nothing of out.
const BANK_PAIR: u32 = 2;

/// Field 1 of a pair: the category. A pair without it, or with a number that
/// is none of the 21, is left out.
const PAIR_CATEGORY: u32 = 1;

/// Field 2 of a pair: the amount.
const PAIR_AMOUNT: u32 = 2;

/// Reads message 7015. Every message of this kind is the whole list, so each
/// of the 21 categories gets an amount: the one of its last pair, or 0.
fn compose_bank(message: &Message<'_>) -> Event {
    let mut amounts: Vec<(u32, u64)> = COMPOSE_CATEGORIES
        .iter()
        .map(|&category| (category, 0))
        .collect();
    for value in pb::many(message, BANK_PAIR) {
        let Some(pair) = value.bytes().and_then(pb::try_decode) else {
            continue;
        };
        let Some(category) = number(&pair, PAIR_CATEGORY) else {
            continue;
        };
        let known = amounts
            .iter_mut()
            .find(|(known, _)| u64::from(*known) == category);
        if let Some((_, amount)) = known {
            *amount = number_or_0(&pair, PAIR_AMOUNT);
        }
    }
    Event::ComposeBank { amounts }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The own character of these tests, and somebody else.
    const ALPHA: u64 = 1_000_001;
    const BRAVO: u64 = 1_000_002;

    /// The value of one field of a test message. It owns its bytes, so that a
    /// message with records in it can be built in one go.
    #[derive(Debug, Clone)]
    enum Wire {
        Number(u64),
        Bytes(Vec<u8>),
        Fixed32(u32),
        Fixed64(u64),
    }

    use Wire::{Bytes, Number};

    /// A message from its fields, in the order given.
    fn message(parts: &[(u32, Wire)]) -> Vec<u8> {
        let fields: Vec<(u32, Value<'_>)> = parts
            .iter()
            .map(|(number, part)| {
                let value = match part {
                    Wire::Number(number) => Value::Varint(*number),
                    Wire::Bytes(bytes) => Value::Bytes(bytes),
                    Wire::Fixed32(number) => Value::Fixed32(*number),
                    Wire::Fixed64(number) => Value::Fixed64(*number),
                };
                (*number, value)
            })
            .collect();
        pb::encode(&fields)
    }

    /// A message as a field of another message.
    fn nested(parts: &[(u32, Wire)]) -> Wire {
        Bytes(message(parts))
    }

    fn text(words: &str) -> Wire {
        Bytes(words.as_bytes().to_vec())
    }

    /// An item with nothing but its id and its type.
    fn item(uid: u64, kind: u64) -> ItemRec {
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

    /// An item with a number in every field.
    fn full_item() -> ItemRec {
        ItemRec {
            uid: 6_020_011,
            kind: 7_316,
            plus: 5,
            dura: 2_995,
            max_dura: 4_200,
            socket1: 31,
            socket2: 22,
            enchant: 14,
            legendary: 0,
            effect: 0,
        }
    }

    /// The record of an item as the game writes it: a field that is 0 is
    /// left out.
    fn record(item: ItemRec) -> Wire {
        let fields = [
            (1, item.uid),
            (2, item.kind),
            (4, item.socket1),
            (5, item.socket2),
            (8, item.plus),
            (10, item.dura),
            (11, item.max_dura),
            (12, item.enchant),
        ];
        let parts: Vec<(u32, Wire)> = fields
            .into_iter()
            .filter(|&(_, value)| value != 0)
            .map(|(number, value)| (number, Number(value)))
            .collect();
        nested(&parts)
    }

    fn listed(capacity: Option<u32>, items: Vec<ItemRec>) -> Event {
        Event::WarehouseListed { capacity, items }
    }

    /// One record of message 1017: who, which attribute, its value.
    fn attribute(who: u64, which: u64, value: u64) -> Wire {
        nested(&[(1, Number(who)), (2, Number(which)), (3, Number(value))])
    }

    fn silver(amount: u64) -> Event {
        Event::Silver { amount }
    }

    /// A line of text that an NPC says.
    fn line(words: &str) -> Vec<u8> {
        message(&[(6, Number(1)), (7, text(words))])
    }

    /// What a line of text gives.
    fn said(words: &str) -> Vec<Event> {
        event(2032, &line(words), None)
    }

    /// The two names of each treasure, as the bank writes them.
    const NAMES: [(&str, Treasure); 4] = [
        ("Meteor", Treasure::Meteors),
        ("Meteors", Treasure::Meteors),
        ("DragonBall", Treasure::DragonBalls),
        ("DragonBalls", Treasure::DragonBalls),
    ];

    /// A bare count line with this name and this number.
    fn count_line(name: &str, total: &str) -> String {
        format!("{name}: {total}")
    }

    /// The sentence that the bank says before a withdrawal.
    fn holds(name: &str, total: &str) -> String {
        format!("You have {total} {name}. How many would you like to withdraw?")
    }

    /// The sentence that the bank says after a withdrawal.
    fn withdrew(moved: &str, name: &str, total: &str) -> String {
        format!("You have withdrawn {moved} {name}. You have {total} left.")
    }

    /// The sentence that the bank says after a deposit.
    fn deposited(moved: &str, name: &str, total: &str) -> String {
        format!("You have deposited {moved} {name}. You now have {total} in total.")
    }

    fn count(which: Treasure, total: u64) -> Event {
        Event::BankCount { which, total }
    }

    fn total(which: Treasure, total: u64) -> Event {
        Event::BankSaid { which, total }
    }

    /// One pair of message 7015: a category and its amount.
    fn pair(category: u64, amount: u64) -> Wire {
        nested(&[(1, Number(category)), (2, Number(amount))])
    }

    /// The Compose Bank with these amounts and 0 everywhere else.
    fn bank(named: &[(u32, u64)]) -> Event {
        let amounts = COMPOSE_CATEGORIES
            .iter()
            .map(|&category| {
                let amount = named
                    .iter()
                    .rev()
                    .find(|(known, _)| *known == category)
                    .map_or(0, |(_, amount)| *amount);
                (category, amount)
            })
            .collect();
        Event::ComposeBank { amounts }
    }

    const MENU: &str = "You may deposit an unlimited amount of Meteors and DragonBalls.";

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

        fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
            choices[self.below(choices.len())]
        }

        /// A number that is often small, and sometimes at an edge.
        fn number(&mut self) -> u64 {
            match self.below(10) {
                0 => 0,
                1 => 1,
                2 => u64::from(u32::MAX),
                3 => u64::from(u32::MAX) + 1,
                4 => u64::MAX,
                5 => self.roll(),
                _ => self.roll() % 100_000,
            }
        }
    }

    // ---- The numbers of the five kinds ----

    #[test]
    fn who_is_told_what_only_the_own_one_is() {
        let record =
            |uid: u64, which: u64| nested(&[(1, Number(uid)), (2, Number(which)), (3, Number(9))]);
        let said = |records: Vec<Wire>| {
            let fields: Vec<_> = records.into_iter().map(|one| (1, one)).collect();
            own_only(ATTRIBUTES, &message(&fields))
        };
        for which in 0..64 {
            let own = [5, 6, 10, 29].contains(&which);
            let ids = said(vec![record(1_000_202, which)]);
            assert_eq!(ids, if own { vec![1_000_202] } else { vec![] }, "{which}");
        }
        // Each once, in the order of the message, and no record without an id.
        let many = [(7, 5), (9, 1), (8, 6), (7, 10), (0, 5)];
        let many = many.map(|(uid, which)| record(uid, which));
        assert_eq!(said(many.to_vec()), [7, 8]);
        let crowd = (1..100).map(|uid| record(uid, 29)).collect();
        assert_eq!(said(crowd).len(), MAX_EVENTS);
        // Another message, and bytes that are no message.
        let one = message(&[(1, record(7, 5))]);
        for number in [WAREHOUSE, ITEM, NPC_SAYS, COMPOSE_BANK, 1018] {
            assert_eq!(own_only(number, &one), []);
        }
        assert_eq!(own_only(ATTRIBUTES, &[0xFF; 40]), []);
        assert_eq!(own_only(ATTRIBUTES, &[]), []);
    }

    #[test]
    fn the_five_kinds() {
        assert_eq!(
            (WAREHOUSE, ITEM, ATTRIBUTES, NPC_SAYS, COMPOSE_BANK),
            (1102, 1009, 1017, 2032, 7015)
        );
        assert_eq!(KINDS, [1102, 1009, 1017, 2032, 7015]);
    }

    // ---- 1102, the warehouse ----

    #[test]
    fn warehouse_list() {
        let second = item(6_020_012, 9_154);
        let payload = message(&[
            (2, Number(1)),
            (5, record(full_item())),
            (5, record(second)),
            (6, Number(80)),
        ]);
        assert_eq!(
            event(1102, &payload, None),
            [listed(Some(80), vec![full_item(), second])]
        );
        // Who the own character is does not matter to this message.
        assert_eq!(
            event(1102, &payload, Some(ALPHA)),
            event(1102, &payload, None)
        );
    }

    #[test]
    fn a_list_without_items_is_still_a_list() {
        assert_eq!(
            event(1102, &message(&[(2, Number(1))]), None),
            [listed(None, Vec::new())]
        );
        assert_eq!(
            event(1102, &message(&[(2, Number(1)), (6, Number(60))]), None),
            [listed(Some(60), Vec::new())]
        );
        // A capacity of 0 is a number too.
        assert_eq!(
            event(1102, &message(&[(2, Number(1)), (6, Number(0))]), None),
            [listed(Some(0), Vec::new())]
        );
    }

    #[test]
    fn item_record_fields_by_number() {
        let plain = item(7, 9);
        let cases = [
            (
                4,
                ItemRec {
                    socket1: 21,
                    ..plain
                },
            ),
            (
                5,
                ItemRec {
                    socket2: 21,
                    ..plain
                },
            ),
            (8, ItemRec { plus: 21, ..plain }),
            (10, ItemRec { dura: 21, ..plain }),
            (
                11,
                ItemRec {
                    max_dura: 21,
                    ..plain
                },
            ),
            (
                12,
                ItemRec {
                    enchant: 21,
                    ..plain
                },
            ),
        ];
        for (number, expected) in cases {
            let one = nested(&[(1, Number(7)), (2, Number(9)), (number, Number(21))]);
            let payload = message(&[(2, Number(1)), (5, one)]);
            assert_eq!(
                event(1102, &payload, None),
                [listed(None, vec![expected])],
                "field {number}"
            );
        }
        // The other fields of a record are not part of an item.
        for number in [3, 6, 7, 9, 13, 14, 15, 16, 100] {
            let one = nested(&[(1, Number(7)), (2, Number(9)), (number, Number(21))]);
            let payload = message(&[(2, Number(1)), (5, one)]);
            assert_eq!(
                event(1102, &payload, None),
                [listed(None, vec![plain])],
                "field {number}"
            );
        }
    }

    #[test]
    fn a_record_without_uid_or_type_is_not_one() {
        let good = item(7, 9);
        let not_records = [
            nested(&[(2, Number(9))]),
            nested(&[(1, Number(0)), (2, Number(9))]),
            nested(&[(1, Number(7))]),
            nested(&[(1, Number(7)), (2, Number(0))]),
            nested(&[(1, text("7")), (2, Number(9))]),
            nested(&[(1, Number(7)), (2, text("9"))]),
            // The last value of a field counts, and here it is no number.
            nested(&[(1, Number(7)), (1, text("7")), (2, Number(9))]),
            nested(&[(8, Number(3)), (10, Number(100))]),
            Bytes(Vec::new()),
            Bytes(vec![0xFF, 0xFF]),
            Bytes(vec![0x08]),
            // Not a nested message at all, but a number in the same field.
            Number(7),
            Wire::Fixed32(7),
            Wire::Fixed64(7),
        ];
        for not_a_record in not_records {
            let payload = message(&[
                (2, Number(1)),
                (5, record(good)),
                (5, not_a_record.clone()),
                (5, record(full_item())),
            ]);
            assert_eq!(
                event(1102, &payload, None),
                [listed(None, vec![good, full_item()])],
                "{not_a_record:?}"
            );
        }
    }

    #[test]
    fn the_last_value_of_a_field_counts() {
        // In a record: two ids, two types, two plus values.
        let one = nested(&[
            (1, Number(6)),
            (1, Number(7)),
            (2, Number(8)),
            (2, Number(9)),
            (8, Number(1)),
            (8, Number(2)),
        ]);
        // In the message: two actions, two capacities.
        let payload = message(&[
            (2, Number(3)),
            (6, Number(40)),
            (5, one),
            (2, Number(1)),
            (6, Number(80)),
        ]);
        let expected = ItemRec {
            plus: 2,
            ..item(7, 9)
        };
        assert_eq!(
            event(1102, &payload, None),
            [listed(Some(80), vec![expected])]
        );
        // A text first and a number last: the number counts.
        let one = nested(&[(1, text("x")), (1, Number(7)), (2, Number(9))]);
        let payload = message(&[(2, Number(1)), (5, one)]);
        assert_eq!(
            event(1102, &payload, None),
            [listed(None, vec![item(7, 9)])]
        );
    }

    #[test]
    fn bytes_in_a_number_field_read_as_0() {
        let one = nested(&[
            (1, Number(7)),
            (2, Number(9)),
            (4, text("x")),
            (5, text("x")),
            (8, text("x")),
            (10, text("x")),
            (11, text("x")),
            (12, text("x")),
        ]);
        let payload = message(&[(2, Number(1)), (5, one)]);
        assert_eq!(
            event(1102, &payload, None),
            [listed(None, vec![item(7, 9)])]
        );
    }

    #[test]
    fn a_fixed_value_is_a_number_too() {
        let one = nested(&[
            (1, Wire::Fixed32(7)),
            (2, Wire::Fixed64(9)),
            (8, Wire::Fixed32(4)),
        ]);
        let payload = message(&[(2, Wire::Fixed32(1)), (5, one), (6, Wire::Fixed64(80))]);
        let expected = ItemRec {
            plus: 4,
            ..item(7, 9)
        };
        assert_eq!(
            event(1102, &payload, None),
            [listed(Some(80), vec![expected])]
        );
        let deposit = message(&[(2, Wire::Fixed64(2)), (4, Wire::Fixed32(7))]);
        assert_eq!(
            event(1102, &deposit, None),
            [Event::WarehouseDeposit { uid: 7, item: None }]
        );
    }

    #[test]
    fn numbers_keep_all_their_64_bits() {
        let large = ItemRec {
            uid: u64::MAX,
            kind: u64::MAX - 1,
            plus: u64::MAX - 2,
            dura: u64::MAX - 3,
            max_dura: u64::MAX - 4,
            socket1: u64::MAX - 5,
            socket2: u64::MAX - 6,
            enchant: u64::MAX - 7,
            legendary: 0,
            effect: 0,
        };
        let payload = message(&[(2, Number(1)), (5, record(large))]);
        assert_eq!(event(1102, &payload, None), [listed(None, vec![large])]);
        let payload = message(&[(2, Number(3)), (4, Number(u64::MAX))]);
        assert_eq!(
            event(1102, &payload, None),
            [Event::WarehouseWithdraw { uid: u64::MAX }]
        );
    }

    #[test]
    fn a_capacity_that_is_none() {
        let with = |capacity: Wire| message(&[(2, Number(1)), (6, capacity)]);
        let largest = u64::from(u32::MAX);
        assert_eq!(
            event(1102, &with(Number(largest)), None),
            [listed(Some(u32::MAX), Vec::new())]
        );
        // One more does not fit, and bytes are no number.
        let none = [
            Number(largest + 1),
            Number(u64::MAX),
            Wire::Fixed64(1 << 40),
            text("80"),
            Bytes(Vec::new()),
        ];
        for capacity in none {
            assert_eq!(
                event(1102, &with(capacity.clone()), None),
                [listed(None, Vec::new())],
                "{capacity:?}"
            );
        }
    }

    #[test]
    fn at_most_1000_records_from_one_list() {
        assert_eq!(MAX_ITEMS, 1_000);
        let items: Vec<ItemRec> = (1..=1_001).map(|uid| item(uid, 50 + uid % 7)).collect();
        let mut parts = vec![(2, Number(1)), (6, Number(80))];
        parts.extend(items.iter().map(|&one| (5, record(one))));

        // 1,000 records are all taken.
        let exactly = message(&parts[..1_002]);
        assert_eq!(
            event(1102, &exactly, None),
            [listed(Some(80), items[..1_000].to_vec())]
        );
        // Of 1,001 the last one is left out.
        let one_more = message(&parts);
        assert_eq!(
            event(1102, &one_more, None),
            [listed(Some(80), items[..1_000].to_vec())]
        );
    }

    #[test]
    fn what_is_no_record_is_not_counted() {
        // 1,000 good records with a bad one before each: all 1,000 good ones
        // are taken, and the one after them is not.
        let items: Vec<ItemRec> = (1..=1_001).map(|uid| item(uid, 5)).collect();
        let mut parts = vec![(2, Number(1))];
        for &one in &items {
            parts.push((5, nested(&[(2, Number(5))])));
            parts.push((5, record(one)));
        }
        assert_eq!(
            event(1102, &message(&parts), None),
            [listed(None, items[..1_000].to_vec())]
        );
    }

    #[test]
    fn a_deposit() {
        let payload = message(&[
            (2, Number(2)),
            (4, Number(full_item().uid)),
            (5, record(full_item())),
        ]);
        assert_eq!(
            event(1102, &payload, None),
            [Event::WarehouseDeposit {
                uid: full_item().uid,
                item: Some(full_item())
            }]
        );
    }

    #[test]
    fn a_deposit_with_only_an_id_or_a_record() {
        // The id alone.
        let payload = message(&[(2, Number(2)), (4, Number(77))]);
        assert_eq!(
            event(1102, &payload, None),
            [Event::WarehouseDeposit {
                uid: 77,
                item: None
            }]
        );
        // The id, and records that are none.
        let payload = message(&[
            (2, Number(2)),
            (4, Number(77)),
            (5, nested(&[(1, Number(77))])),
            (5, Bytes(vec![0xFF])),
        ]);
        assert_eq!(
            event(1102, &payload, None),
            [Event::WarehouseDeposit {
                uid: 77,
                item: None
            }]
        );
        // The record alone: with no id, with an id of 0, with an id that is
        // no number.
        for id in [None, Some(Number(0)), Some(text("77"))] {
            let mut parts = vec![(2, Number(2)), (5, record(full_item()))];
            parts.extend(id.clone().map(|id| (4, id)));
            assert_eq!(
                event(1102, &message(&parts), None),
                [Event::WarehouseDeposit {
                    uid: 0,
                    item: Some(full_item())
                }],
                "{id:?}"
            );
        }
        // Neither: nothing was deposited.
        for parts in [
            vec![(2, Number(2))],
            vec![(2, Number(2)), (4, Number(0))],
            vec![(2, Number(2)), (5, nested(&[(1, Number(77))]))],
            vec![(2, Number(2)), (6, Number(80))],
        ] {
            assert_eq!(event(1102, &message(&parts), None), [], "{parts:?}");
        }
    }

    #[test]
    fn a_deposit_takes_its_first_good_record() {
        let payload = message(&[
            (2, Number(2)),
            (4, Number(1)),
            (5, nested(&[(1, Number(1))])),
            (5, record(item(2, 9))),
            (5, record(item(3, 9))),
        ]);
        // The id of the message and the id of the record are each given as
        // they are, also when they differ.
        assert_eq!(
            event(1102, &payload, None),
            [Event::WarehouseDeposit {
                uid: 1,
                item: Some(item(2, 9))
            }]
        );
    }

    #[test]
    fn a_withdrawal() {
        let payload = message(&[(2, Number(3)), (4, Number(77))]);
        assert_eq!(
            event(1102, &payload, None),
            [Event::WarehouseWithdraw { uid: 77 }]
        );
        // A record in it changes nothing.
        let payload = message(&[(2, Number(3)), (4, Number(77)), (5, record(full_item()))]);
        assert_eq!(
            event(1102, &payload, None),
            [Event::WarehouseWithdraw { uid: 77 }]
        );
        // Without an id nothing was withdrawn.
        for parts in [
            vec![(2, Number(3))],
            vec![(2, Number(3)), (4, Number(0))],
            vec![(2, Number(3)), (4, text("77"))],
            vec![(2, Number(3)), (5, record(full_item()))],
        ] {
            assert_eq!(event(1102, &message(&parts), None), [], "{parts:?}");
        }
    }

    #[test]
    fn other_warehouse_actions_give_nothing() {
        let rest = [(4, Number(77)), (5, record(full_item())), (6, Number(80))];
        // No action at all.
        assert_eq!(event(1102, &message(&rest), None), []);
        let actions = [
            Number(0),
            Number(4),
            Number(5),
            Number(9),
            Number(255),
            Number(257),
            Number((1 << 32) + 1),
            Number(u64::MAX),
            text("1"),
            Bytes(vec![1]),
            Bytes(Vec::new()),
        ];
        for action in actions {
            let mut parts = vec![(2, action.clone())];
            parts.extend(rest.iter().cloned());
            assert_eq!(event(1102, &message(&parts), None), [], "{action:?}");
        }
    }

    // ---- 1009, an item message ----

    #[test]
    fn the_gold_of_the_warehouse() {
        let payload = message(&[(2, Number(250_000)), (5, Number(9))]);
        assert_eq!(
            event(1009, &payload, None),
            [Event::WarehouseGold { amount: 250_000 }]
        );
        // More than 32 bits hold.
        let payload = message(&[(2, Number(5_000_000_000)), (5, Number(9))]);
        assert_eq!(
            event(1009, &payload, None),
            [Event::WarehouseGold {
                amount: 5_000_000_000
            }]
        );
        // An id in the message changes nothing.
        let payload = message(&[(1, Number(77)), (2, Number(12)), (5, Number(9))]);
        assert_eq!(
            event(1009, &payload, None),
            [Event::WarehouseGold { amount: 12 }]
        );
    }

    #[test]
    fn gold_without_an_amount_is_0() {
        // The game leaves a field that is 0 out.
        for parts in [
            vec![(5, Number(9))],
            vec![(2, Number(0)), (5, Number(9))],
            vec![(2, text("12")), (5, Number(9))],
        ] {
            assert_eq!(
                event(1009, &message(&parts), None),
                [Event::WarehouseGold { amount: 0 }],
                "{parts:?}"
            );
        }
    }

    #[test]
    fn an_item_leaves_the_bag() {
        let payload = message(&[(1, Number(77)), (5, Number(3))]);
        assert_eq!(
            event(1009, &payload, None),
            [Event::BagItemGone { uid: 77 }]
        );
        // An amount in the message changes nothing.
        let payload = message(&[(1, Number(77)), (2, Number(12)), (5, Number(3))]);
        assert_eq!(
            event(1009, &payload, None),
            [Event::BagItemGone { uid: 77 }]
        );
        // Without an id nothing is known to be gone.
        for parts in [
            vec![(5, Number(3))],
            vec![(1, Number(0)), (5, Number(3))],
            vec![(1, text("77")), (5, Number(3))],
            vec![(2, Number(77)), (5, Number(3))],
        ] {
            assert_eq!(event(1009, &message(&parts), None), [], "{parts:?}");
        }
    }

    #[test]
    fn other_item_actions_give_nothing() {
        // No action at all.
        let payload = message(&[(1, Number(77)), (2, Number(12))]);
        assert_eq!(event(1009, &payload, None), []);
        for action in (0..=300).chain([1 << 32, (1 << 32) + 3, (1 << 32) + 9, u64::MAX]) {
            if action == 3 || action == 9 {
                continue;
            }
            let payload = message(&[(1, Number(77)), (2, Number(12)), (5, Number(action))]);
            assert_eq!(event(1009, &payload, None), [], "action {action}");
        }
        for action in [text("3"), text("9"), Bytes(vec![9]), Bytes(Vec::new())] {
            let payload = message(&[(1, Number(77)), (2, Number(12)), (5, action.clone())]);
            assert_eq!(event(1009, &payload, None), [], "{action:?}");
        }
    }

    // ---- 1017, attributes ----

    #[test]
    fn the_own_characters_silver() {
        let payload = message(&[(1, attribute(ALPHA, 5, 730_120))]);
        assert_eq!(event(1017, &payload, Some(ALPHA)), [silver(730_120)]);
        let payload = message(&[(1, attribute(ALPHA, 5, 5_000_000_000))]);
        assert_eq!(event(1017, &payload, Some(ALPHA)), [silver(5_000_000_000)]);
    }

    #[test]
    fn silver_without_an_amount_is_0() {
        // The game leaves a field that is 0 out.
        let records = [
            nested(&[(1, Number(ALPHA)), (2, Number(5))]),
            nested(&[(1, Number(ALPHA)), (2, Number(5)), (3, Number(0))]),
            nested(&[(1, Number(ALPHA)), (2, Number(5)), (3, text("9"))]),
        ];
        for one in records {
            let payload = message(&[(1, one.clone())]);
            assert_eq!(event(1017, &payload, Some(ALPHA)), [silver(0)], "{one:?}");
        }
    }

    #[test]
    fn somebody_elses_record_gives_nothing() {
        let payload = message(&[(1, attribute(BRAVO, 5, 730_120))]);
        assert_eq!(event(1017, &payload, Some(ALPHA)), []);
        // The same message is Bravo's silver when Bravo is the own character.
        assert_eq!(event(1017, &payload, Some(BRAVO)), [silver(730_120)]);
        // A record that names nobody, or whose id is no number, is nobody's.
        let nobodys = [
            nested(&[(2, Number(5)), (3, Number(9))]),
            nested(&[(1, text("1000001")), (2, Number(5)), (3, Number(9))]),
            nested(&[(1, Number(0)), (2, Number(5)), (3, Number(9))]),
        ];
        for one in nobodys {
            let payload = message(&[(1, one.clone())]);
            assert_eq!(event(1017, &payload, Some(ALPHA)), [], "{one:?}");
        }
    }

    #[test]
    fn other_attributes_give_nothing() {
        for which in (0..=64).chain([255, 261, (1 << 32) + 5, u64::MAX]) {
            if which == 5 {
                continue;
            }
            let payload = message(&[(1, attribute(ALPHA, which, 730_120))]);
            assert_eq!(event(1017, &payload, Some(ALPHA)), [], "attribute {which}");
        }
        // No attribute, and one that is no number.
        let payload = message(&[(1, nested(&[(1, Number(ALPHA)), (3, Number(9))]))]);
        assert_eq!(event(1017, &payload, Some(ALPHA)), []);
        let one = nested(&[(1, Number(ALPHA)), (2, text("5")), (3, Number(9))]);
        assert_eq!(event(1017, &message(&[(1, one)]), Some(ALPHA)), []);
    }

    #[test]
    fn without_an_own_character_nothing() {
        let payload = message(&[
            (1, attribute(ALPHA, 5, 730_120)),
            (1, attribute(0, 5, 9)),
            (1, nested(&[(2, Number(5)), (3, Number(9))])),
        ]);
        assert_eq!(event(1017, &payload, None), []);
        // 0 is nobody's id: a record without an id must not become the own
        // character's.
        assert_eq!(event(1017, &payload, Some(0)), []);
        assert_eq!(event(1017, &payload, Some(ALPHA)), [silver(730_120)]);
    }

    #[test]
    fn several_records_in_one_message() {
        let payload = message(&[
            (1, attribute(ALPHA, 1, 900)),
            (1, attribute(ALPHA, 5, 100)),
            (1, attribute(BRAVO, 5, 200)),
            (1, Bytes(vec![0xFF, 0xFF])),
            (1, Number(5)),
            (1, Bytes(Vec::new())),
            (1, attribute(ALPHA, 5, 300)),
            (1, attribute(BRAVO, 1, 400)),
        ]);
        // One event for each record of the own character's silver, in the
        // order of the message. A record that cannot be read does not spoil
        // the others.
        assert_eq!(
            event(1017, &payload, Some(ALPHA)),
            [silver(100), silver(300)]
        );
        assert_eq!(event(1017, &payload, Some(BRAVO)), [silver(200)]);
    }

    #[test]
    fn of_too_many_records_the_last_are_given() {
        assert_eq!(MAX_EVENTS, 8);
        let records = |count: u64| {
            let parts: Vec<(u32, Wire)> = (1..=count)
                .map(|amount| (1, attribute(ALPHA, 5, amount)))
                .collect();
            message(&parts)
        };
        let all: Vec<Event> = (1..=8).map(silver).collect();
        assert_eq!(event(1017, &records(8), Some(ALPHA)), all);
        // Of nine the first is left out, so that the last event is still the
        // server's last word.
        let last: Vec<Event> = (2..=9).map(silver).collect();
        assert_eq!(event(1017, &records(9), Some(ALPHA)), last);
        let last: Vec<Event> = (493..=500).map(silver).collect();
        assert_eq!(event(1017, &records(500), Some(ALPHA)), last);
    }

    #[test]
    fn a_fixed_id_is_the_same_character() {
        let one = nested(&[
            (1, Wire::Fixed32(1_000_001)),
            (2, Wire::Fixed64(5)),
            (3, Wire::Fixed32(77)),
        ]);
        assert_eq!(
            event(1017, &message(&[(1, one)]), Some(ALPHA)),
            [silver(77)]
        );
    }

    #[test]
    fn records_in_another_field_give_nothing() {
        for number in [2, 3, 5, 100] {
            let payload = message(&[(number, attribute(ALPHA, 5, 9))]);
            assert_eq!(event(1017, &payload, Some(ALPHA)), [], "field {number}");
        }
    }

    // ---- 2032, what an NPC says ----

    #[test]
    fn a_dialog_begins_and_ends() {
        let begins = message(&[(5, Number(255)), (6, Number(200))]);
        assert_eq!(event(2032, &begins, None), [Event::DialogBegins]);
        let ends = message(&[(5, Number(255)), (6, Number(100))]);
        assert_eq!(event(2032, &ends, None), [Event::DialogEnds]);
        // Other fields beside them change nothing.
        let begins = message(&[
            (3, Number(4_321)),
            (4, Number(1)),
            (5, Number(255)),
            (6, Number(200)),
            (7, text(MENU)),
        ]);
        assert_eq!(event(2032, &begins, None), [Event::DialogBegins]);
    }

    #[test]
    fn without_its_mark_a_dialog_has_no_end() {
        for kind in [200, 100] {
            for parts in [
                vec![(6, Number(kind))],
                vec![(5, Number(0)), (6, Number(kind))],
                vec![(5, Number(254)), (6, Number(kind))],
                vec![(5, Number(256)), (6, Number(kind))],
                vec![(5, text("255")), (6, Number(kind))],
                vec![(4, Number(255)), (6, Number(kind))],
            ] {
                assert_eq!(event(2032, &message(&parts), None), [], "{parts:?}");
            }
        }
        // The mark with another kind of message is neither.
        for kind in [0, 2, 3, 4, 99, 101, 199, 201, 255, 456] {
            let payload = message(&[(5, Number(255)), (6, Number(kind))]);
            assert_eq!(event(2032, &payload, None), [], "kind {kind}");
        }
        assert_eq!(event(2032, &message(&[(5, Number(255))]), None), []);
    }

    #[test]
    fn the_first_line_of_the_banks_menu() {
        assert_eq!(said(MENU), [Event::BankMenu]);
    }

    #[test]
    fn a_count_line() {
        assert_eq!(said("Meteors: 3,580"), [count(Treasure::Meteors, 3_580)]);
        assert_eq!(said("DragonBalls: 46"), [count(Treasure::DragonBalls, 46)]);
        // Each of the two names is read with its "s" and without it.
        for (name, which) in NAMES {
            for (written, number) in [("0", 0), ("2", 2), ("46", 46), ("3,580", 3_580)] {
                let words = count_line(name, written);
                assert_eq!(said(&words), [count(which, number)], "{words}");
            }
        }
    }

    #[test]
    fn the_three_sentences_with_a_total() {
        assert_eq!(
            said("You have 46 DragonBalls. How many would you like to withdraw?"),
            [total(Treasure::DragonBalls, 46)]
        );
        assert_eq!(
            said("You have withdrawn 20 Meteors. You have 3,560 left."),
            [total(Treasure::Meteors, 3_560)]
        );
        assert_eq!(
            said("You have deposited 2 DragonBalls. You now have 48 in total."),
            [total(Treasure::DragonBalls, 48)]
        );
        // Each of the two names is read with its "s" and without it.
        for (name, which) in NAMES {
            for (written, number) in [("0", 0), ("2", 2), ("46", 46), ("3,580", 3_580)] {
                for words in [
                    holds(name, written),
                    withdrew("9", name, written),
                    deposited("9", name, written),
                ] {
                    assert_eq!(said(&words), [total(which, number)], "{words}");
                }
            }
        }
    }

    #[test]
    fn the_total_is_the_second_number() {
        // The first number is how many were moved. It is read and left.
        assert_eq!(
            said(&withdrew("640", "Meteors", "12")),
            [total(Treasure::Meteors, 12)]
        );
        assert_eq!(
            said(&deposited("12", "Meteors", "640")),
            [total(Treasure::Meteors, 640)]
        );
        // It has to be a number all the same.
        for moved in ["", "nine", "6,40", "-6", "6.5", "6 4"] {
            for words in [
                withdrew(moved, "Meteors", "12"),
                deposited(moved, "Meteors", "12"),
            ] {
                assert_eq!(said(&words), [], "{words}");
            }
        }
    }

    #[test]
    fn numbers_as_the_bank_writes_them() {
        let cases = [
            ("0", 0),
            ("6", 6),
            ("999", 999),
            ("1000", 1_000),
            ("1,000", 1_000),
            ("3580", 3_580),
            ("3,580", 3_580),
            ("24,680", 24_680),
            ("135,791", 135_791),
            ("86,420,135", 86_420_135),
            ("9,753,108,642", 9_753_108_642),
            ("999,999,999,999,999", 999_999_999_999_999),
            ("999999999999999", 999_999_999_999_999),
            ("100000000000000", 100_000_000_000_000),
            // Zeros in front are digits too.
            ("006", 6),
            ("000,006", 6),
            ("0,000", 0),
            ("000000000000000", 0),
        ];
        for (written, number) in cases {
            let words = count_line("Meteors", written);
            assert_eq!(said(&words), [count(Treasure::Meteors, number)], "{words}");
            for words in [
                holds("DragonBalls", written),
                withdrew(written, "DragonBalls", written),
                deposited(written, "DragonBalls", written),
            ] {
                assert_eq!(
                    said(&words),
                    [total(Treasure::DragonBalls, number)],
                    "{words}"
                );
            }
        }
    }

    #[test]
    fn what_is_not_a_number() {
        let not_numbers = [
            "",
            " ",
            // A letter in the number.
            "35a",
            "a35",
            "3a5",
            "x",
            "3,5a0",
            "O",
            // Separators at the wrong places.
            "3,58",
            "3,5801",
            ",580",
            "3,",
            "3,,580",
            "35801,246",
            "3580,124",
            "3,580,",
            "3,58,012",
            "3,580,1",
            ",",
            // Other ways to write a number.
            "-6",
            "+6",
            "3.580",
            "3 580",
            "3_580",
            "0x10",
            "1e3",
            "\u{663}",
            "\u{FF13}",
            // 16 digits, and five groups after the first: too large.
            "1000000000000000",
            "9999999999999999",
            "1,000,000,000,000,000",
            "0,000,000,000,000,000",
            "18446744073709551616",
        ];
        for written in not_numbers {
            for words in [
                count_line("Meteors", written),
                holds("Meteors", written),
                withdrew("2", "Meteors", written),
                deposited("2", "Meteors", written),
            ] {
                assert_eq!(said(&words), [], "{words}");
            }
        }
        // Thousands of digits are not a number either.
        let long = "9".repeat(5_000);
        assert_eq!(said(&count_line("Meteors", &long)), []);
        let long = format!("1{}", ",000".repeat(900));
        assert_eq!(said(&count_line("Meteors", &long)), []);
    }

    #[test]
    fn almost_the_sentence_is_not_it() {
        // Each of these has one name without "s" and numbers of one digit,
        // so that no character of it can be left out.
        let whole = [
            MENU.to_owned(),
            count_line("Meteor", "4"),
            count_line("DragonBall", "4"),
            holds("Meteor", "4"),
            withdrew("2", "DragonBall", "4"),
            deposited("2", "Meteor", "4"),
        ];
        for sentence in &whole {
            assert_eq!(said(sentence).len(), 1, "{sentence}");
            for at in 0..=sentence.len() {
                // One character more: before it, inside it or after it.
                for extra in ["x", " ", "#", "\n", "."] {
                    let longer = format!("{}{extra}{}", &sentence[..at], &sentence[at..]);
                    assert_eq!(said(&longer), [], "{longer:?}");
                }
            }
            for at in 0..sentence.len() {
                // One character less, and one character that is another.
                let shorter = format!("{}{}", &sentence[..at], &sentence[at + 1..]);
                assert_eq!(said(&shorter), [], "{shorter:?}");
                let other = format!("{}#{}", &sentence[..at], &sentence[at + 1..]);
                assert_eq!(said(&other), [], "{other:?}");
            }
        }
    }

    #[test]
    fn nearly_a_bank_sentence_is_nothing() {
        // The beginning of one sentence with the end of another.
        let beginnings = [
            "You have 4 Meteors",
            "You have withdrawn 2 Meteors",
            "You have deposited 2 Meteors",
        ];
        let ends = [
            ". How many would you like to withdraw?",
            ". You have 4 left.",
            ". You now have 4 in total.",
        ];
        for (first, beginning) in beginnings.iter().enumerate() {
            for (second, end) in ends.iter().enumerate() {
                let words = format!("{beginning}{end}");
                if first == second {
                    assert_eq!(said(&words), [total(Treasure::Meteors, 4)], "{words}");
                } else {
                    assert_eq!(said(&words), [], "{words}");
                }
            }
        }
        // Other letters, other names, and what other NPCs may say.
        let near = [
            "meteors: 4",
            "METEORS: 4",
            "Meteorss: 4",
            "MeteorDust: 4",
            "Dragonballs: 4",
            "Dragon Balls: 4",
            "DragonEggs: 4",
            "Gems: 4",
            "Meteors",
            "Meteors: ",
            ": 4",
            "4",
            "",
            "you have 4 Meteors. How many would you like to withdraw?",
            "You have 4 Gems. How many would you like to withdraw?",
            "You have 4 Meteors and 2 DragonBalls. How many would you like to withdraw?",
            "You may deposit an unlimited amount of meteors and dragonballs.",
            "You may deposit an unlimited amount of Meteors.",
            "I can turn 3 Meteors into a DragonBall.",
            "Alpha left 3 Meteors and 2 DragonBalls with me.",
        ];
        for words in near {
            assert_eq!(said(words), [], "{words:?}");
        }
    }

    #[test]
    fn a_text_ends_at_its_first_zero_byte() {
        // As the text reader of `pb` ends it. What follows is not looked at.
        let mut words = b"Meteors: 46".to_vec();
        words.extend([0x00, b'x', 0xFF]);
        let payload = message(&[(6, Number(1)), (7, Bytes(words))]);
        assert_eq!(event(2032, &payload, None), [count(Treasure::Meteors, 46)]);
        // A zero byte inside a sentence ends it too early.
        let payload = message(&[(6, Number(1)), (7, Bytes(b"Meteors:\0 46".to_vec()))]);
        assert_eq!(event(2032, &payload, None), []);
        let payload = message(&[(6, Number(1)), (7, Bytes(b"\0Meteors: 46".to_vec()))]);
        assert_eq!(event(2032, &payload, None), []);
    }

    #[test]
    fn bytes_that_are_not_plain_letters() {
        for extra in [
            &[0xFF_u8][..],
            &[0x80],
            &[0xC3, 0xA9],
            &[0x81, 0x40],
            &[0x7F],
        ] {
            let mut after = b"DragonBalls: 46".to_vec();
            after.extend(extra);
            let payload = message(&[(6, Number(1)), (7, Bytes(after))]);
            assert_eq!(event(2032, &payload, None), [], "{extra:?}");
            let mut before = extra.to_vec();
            before.extend(b"DragonBalls: 46");
            let payload = message(&[(6, Number(1)), (7, Bytes(before))]);
            assert_eq!(event(2032, &payload, None), [], "{extra:?}");
        }
    }

    #[test]
    fn only_a_line_of_text_is_compared() {
        let sentence = withdrew("9", "Meteors", "46");
        let lines = [sentence.as_str(), MENU, "Meteors: 46"];
        for words in lines {
            assert_eq!(said(words).len(), 1, "{words}");
        }
        // Another kind of message, such as an option to click, is no line.
        for kind in [0, 2, 3, 4, 100, 200, 257, (1 << 32) + 1] {
            for words in lines {
                let payload = message(&[(6, Number(kind)), (7, text(words))]);
                assert_eq!(event(2032, &payload, None), [], "kind {kind}");
            }
        }
        // No kind, a kind that is no number, the text in another field, a
        // text that is a number.
        for parts in [
            vec![(7, text(&sentence))],
            vec![(6, text("1")), (7, text(&sentence))],
            vec![(6, Number(1)), (8, text(&sentence))],
            vec![(6, Number(1)), (7, Number(46))],
            vec![(6, Number(1))],
            vec![(6, Number(1)), (7, Bytes(Vec::new()))],
        ] {
            assert_eq!(event(2032, &message(&parts), None), [], "{parts:?}");
        }
    }

    #[test]
    fn the_last_text_of_a_message_counts() {
        let payload = message(&[
            (6, Number(1)),
            (7, text("Meteors: 46")),
            (7, text("DragonBalls: 12")),
        ]);
        assert_eq!(
            event(2032, &payload, None),
            [count(Treasure::DragonBalls, 12)]
        );
        let payload = message(&[(6, Number(1)), (7, text("Meteors: 46")), (7, Number(12))]);
        assert_eq!(event(2032, &payload, None), []);
        // The last kind counts as well: a message that first says "line of
        // text" and then says "option" is no line.
        let payload = message(&[(6, Number(1)), (7, text("Meteors: 46")), (6, Number(2))]);
        assert_eq!(event(2032, &payload, None), []);
    }

    #[test]
    fn a_line_gives_numbers_and_no_text() {
        // Whatever an NPC says, an event has no place to keep it in.
        let lines = [
            MENU.to_owned(),
            count_line("Meteors", "46"),
            holds("DragonBalls", "46"),
            withdrew("9", "Meteors", "46"),
            deposited("9", "DragonBalls", "46"),
        ];
        for words in &lines {
            let events = said(words);
            assert_eq!(events.len(), 1, "{words}");
            let shown = format!("{events:?}");
            for part in ["You", "have", "deposit", "left", "unlimited", "withdraw"] {
                assert!(!shown.contains(part), "{shown}");
            }
        }
    }

    // ---- 7015, the Compose Bank ----

    #[test]
    fn the_compose_bank() {
        let payload = message(&[
            (1, Number(1)),
            (2, pair(444, 640)),
            (2, pair(111, 37)),
            (2, pair(900, 5)),
        ]);
        let expected = Event::ComposeBank {
            amounts: vec![
                (111, 37),
                (113, 0),
                (114, 0),
                (117, 0),
                (118, 0),
                (120, 0),
                (121, 0),
                (130, 0),
                (131, 0),
                (132, 0),
                (133, 0),
                (134, 0),
                (150, 0),
                (151, 0),
                (152, 0),
                (160, 0),
                (421, 0),
                (444, 640),
                (500, 0),
                (555, 0),
                (900, 5),
            ],
        };
        assert_eq!(event(7015, &payload, None), [expected]);
    }

    #[test]
    fn the_21_categories() {
        assert_eq!(COMPOSE_CATEGORIES.len(), 21);
        assert!(COMPOSE_CATEGORIES.windows(2).all(|two| two[0] < two[1]));
        assert_eq!(COMPOSE_CATEGORIES.iter().sum::<u32>(), 4_907);
        // Each one is read from its pair, with an amount of its own.
        let parts: Vec<(u32, Wire)> = COMPOSE_CATEGORIES
            .iter()
            .map(|&category| (2, pair(u64::from(category), u64::from(category) * 3 + 1)))
            .collect();
        let named: Vec<(u32, u64)> = COMPOSE_CATEGORIES
            .iter()
            .map(|&category| (category, u64::from(category) * 3 + 1))
            .collect();
        assert_eq!(event(7015, &message(&parts), None), [bank(&named)]);
    }

    #[test]
    fn a_bank_message_without_pairs_is_empty() {
        // Any message with a field in it is the bank's list.
        for parts in [
            vec![(1, Number(1))],
            vec![(1, Number(0))],
            vec![(3, Number(9))],
            vec![(2, Number(444))],
            vec![(2, Bytes(Vec::new()))],
            vec![(1, pair(444, 640))],
        ] {
            assert_eq!(
                event(7015, &message(&parts), None),
                [bank(&[])],
                "{parts:?}"
            );
        }
    }

    #[test]
    fn a_pair_without_an_amount_is_0() {
        // The game leaves the amount of an empty category out.
        let empty = [
            nested(&[(1, Number(151))]),
            nested(&[(1, Number(151)), (2, Number(0))]),
            nested(&[(1, Number(151)), (2, text("9"))]),
        ];
        for one in empty {
            let payload = message(&[(1, Number(1)), (2, pair(150, 19)), (2, one.clone())]);
            assert_eq!(
                event(7015, &payload, None),
                [bank(&[(150, 19), (151, 0)])],
                "{one:?}"
            );
        }
    }

    #[test]
    fn what_is_no_pair_is_left_out() {
        let not_pairs = [
            // A category that is none of the 21.
            pair(999, 5),
            pair(0, 5),
            pair(112, 5),
            pair(445, 5),
            pair((1 << 32) + 444, 5),
            pair(u64::MAX, 5),
            // No category, or one that is no number.
            nested(&[(2, Number(5))]),
            nested(&[(1, text("444")), (2, Number(5))]),
            Bytes(Vec::new()),
            Bytes(vec![0xFF, 0xFF]),
            Number(444),
            Wire::Fixed32(444),
        ];
        for not_a_pair in not_pairs {
            let payload = message(&[
                (1, Number(1)),
                (2, pair(160, 6)),
                (2, not_a_pair.clone()),
                (2, pair(500, 73)),
            ]);
            assert_eq!(
                event(7015, &payload, None),
                [bank(&[(160, 6), (500, 73)])],
                "{not_a_pair:?}"
            );
        }
    }

    #[test]
    fn the_last_pair_of_a_category_counts() {
        let payload = message(&[
            (2, pair(444, 1)),
            (2, pair(555, 2)),
            (2, pair(444, 3)),
            (2, nested(&[(1, Number(555))])),
        ]);
        assert_eq!(event(7015, &payload, None), [bank(&[(444, 3), (555, 0)])]);
        // And in a pair, the last category and the last amount.
        let one = nested(&[
            (1, Number(444)),
            (2, Number(1)),
            (1, Number(500)),
            (2, Number(2)),
        ]);
        assert_eq!(
            event(7015, &message(&[(2, one)]), None),
            [bank(&[(500, 2)])]
        );
    }

    #[test]
    fn an_amount_keeps_all_its_64_bits() {
        let payload = message(&[(2, pair(444, u64::MAX)), (2, pair(900, 1 << 40))]);
        assert_eq!(
            event(7015, &payload, None),
            [bank(&[(444, u64::MAX), (900, 1 << 40)])]
        );
    }

    #[test]
    fn of_65_pairs_the_21_categories() {
        // 65 pairs: each category three times, and two pairs that are none.
        // The event still has the 21 categories and no more, and a pair
        // counts wherever it stands: here the last of each category.
        let mut parts = Vec::new();
        for round in 1..=3_u64 {
            for &category in &COMPOSE_CATEGORIES {
                parts.push((
                    2,
                    pair(u64::from(category), round * 1_000 + u64::from(category)),
                ));
            }
        }
        parts.push((2, pair(999, 1)));
        parts.push((2, pair(900, 123)));
        assert_eq!(parts.len(), 65);
        let named: Vec<(u32, u64)> = COMPOSE_CATEGORIES
            .iter()
            .map(|&category| {
                let amount = if category == 900 {
                    123
                } else {
                    3_000 + u64::from(category)
                };
                (category, amount)
            })
            .collect();
        let events = event(7015, &message(&parts), None);
        assert_eq!(events, [bank(&named)]);
        let Some(Event::ComposeBank { amounts }) = events.first() else {
            panic!("no bank event");
        };
        assert_eq!(amounts.len(), 21);
    }

    // ---- What is not a message ----

    #[test]
    fn an_empty_payload_gives_nothing() {
        for number in KINDS {
            assert_eq!(event(number, &[], Some(ALPHA)), [], "message {number}");
        }
    }

    #[test]
    fn what_is_not_protobuf_gives_nothing() {
        // Each of these is a good message with one byte too many or too few.
        let good = [
            (
                1102,
                message(&[(2, Number(1)), (5, record(full_item())), (6, Number(80))]),
            ),
            (1009, message(&[(2, Number(12)), (5, Number(9))])),
            (1017, message(&[(1, attribute(ALPHA, 5, 9))])),
            (2032, line("Meteors: 46")),
            (7015, message(&[(1, Number(1)), (2, pair(444, 640))])),
        ];
        for (number, payload) in good {
            assert_eq!(event(number, &payload, Some(ALPHA)).len(), 1, "{number}");
            let cut = &payload[..payload.len() - 1];
            assert_eq!(event(number, cut, Some(ALPHA)), [], "message {number}");
            let mut longer = payload.clone();
            longer.push(0x80);
            assert_eq!(event(number, &longer, Some(ALPHA)), [], "message {number}");
            let mut wrong = payload.clone();
            // Wire type 3 is none that the reader takes.
            wrong.extend([0x0B, 0x00]);
            assert_eq!(event(number, &wrong, Some(ALPHA)), [], "message {number}");
        }
    }

    // ---- Other kinds of messages ----

    #[test]
    fn other_numbers_give_nothing() {
        // Each payload is an event under one of the five numbers.
        let payloads = [
            message(&[(2, Number(1)), (5, record(full_item())), (6, Number(80))]),
            message(&[(2, Number(12)), (5, Number(9))]),
            message(&[(1, Number(77)), (5, Number(3))]),
            message(&[(1, attribute(ALPHA, 5, 9))]),
            line("Meteors: 46"),
            line(MENU),
            message(&[(5, Number(255)), (6, Number(200))]),
            message(&[(1, Number(1)), (2, pair(444, 640))]),
        ];
        let others = [
            0,
            1,
            // Numbers next to the five, and some between them.
            1004,
            1008,
            1010,
            1014,
            1016,
            1018,
            1101,
            1103,
            2031,
            2033,
            7001,
            7014,
            7016,
            65_535,
            // Each of the five with 65,536 added: the same low 16 bits.
            66_638,
            66_545,
            66_553,
            67_568,
            72_551,
            u32::MAX,
        ];
        for number in others {
            for payload in &payloads {
                assert_eq!(event(number, payload, Some(ALPHA)), [], "message {number}");
            }
        }
    }

    #[test]
    fn other_numbers_never_touch_the_payload() {
        // The payload is asked for through a function. For a number that is
        // not one of the five, that function must never run.
        let others = (0..=70_000_u32)
            .chain((0..32).map(|bit| 1 << bit))
            .chain((0..32).map(|bit| (1 << bit) + 1102))
            .chain([u32::MAX, u32::MAX - 1]);
        let mut seen = 0_u32;
        for number in others {
            if KINDS.contains(&number) {
                continue;
            }
            for own_uid in [None, Some(0), Some(ALPHA)] {
                let events = read(number, own_uid, || {
                    panic!("the payload of message {number} was asked for")
                });
                assert_eq!(events, [], "message {number}");
            }
            seen += 1;
        }
        assert!(seen > 70_000);
    }

    #[test]
    fn the_five_kinds_ask_for_the_payload_once() {
        let payload = message(&[(5, Number(255)), (6, Number(200))]);
        let mut asked = 0_u32;
        for number in 0..=70_000_u32 {
            let before = asked;
            let _ = read(number, Some(ALPHA), || {
                asked += 1;
                &payload
            });
            assert_eq!(
                asked - before,
                u32::from(KINDS.contains(&number)),
                "message {number}"
            );
        }
        assert_eq!(asked, 5);
    }

    #[test]
    fn attributes_of_nobody_are_not_read() {
        // With no own character there is no record to look for, so the
        // message is not looked into at all.
        for own_uid in [None, Some(0)] {
            let events = read(1017, own_uid, || panic!("the payload was asked for"));
            assert_eq!(events, []);
        }
    }

    // ---- Any bytes at all ----

    /// A record that is often good and sometimes not.
    fn some_record(dice: &mut Dice) -> Wire {
        match dice.below(8) {
            0 => Bytes(dice.bytes(3)),
            1 => nested(&[(1, Number(dice.number()))]),
            2 => Number(dice.number()),
            _ => {
                let mut one = item(1 + dice.number() % 9_000, 1 + dice.number() % 9_000);
                one.plus = dice.number() % 13;
                one.dura = dice.number();
                one.socket1 = dice.pick(&[0, 22, 31]);
                record(one)
            }
        }
    }

    /// A line that is often one of the bank's and sometimes nearly one.
    fn some_line(dice: &mut Dice) -> String {
        let number = match dice.below(6) {
            0 => String::from("3,580"),
            1 => String::from("35a"),
            2 => String::from("3,58"),
            3 => "9".repeat(dice.below(20)),
            _ => (dice.number() % 100_000).to_string(),
        };
        let which = dice.pick(&["Meteors", "Meteor", "DragonBalls", "DragonBall", "Gems"]);
        match dice.below(7) {
            0 => String::from(MENU),
            1 => format!("{which}: {number}"),
            2 => format!("You have {number} {which}. How many would you like to withdraw?"),
            3 => format!("You have withdrawn 3 {which}. You have {number} left."),
            4 => format!("You have deposited 3 {which}. You now have {number} in total."),
            5 => format!("{which}: {number} "),
            _ => String::from("Come back when you have more."),
        }
    }

    /// A message that is often a good one of its kind.
    fn plausible(dice: &mut Dice, number: u32) -> Vec<u8> {
        let mut parts = Vec::new();
        match number {
            1102 => {
                parts.push((2, Number(dice.pick(&[0, 1, 1, 1, 2, 2, 3, 3, 4]))));
                if dice.below(3) > 0 {
                    parts.push((4, Number(dice.number())));
                }
                for _ in 0..dice.below(5) {
                    parts.push((5, some_record(dice)));
                }
                if dice.below(2) == 0 {
                    parts.push((6, Number(dice.number())));
                }
            }
            1009 => {
                if dice.below(4) > 0 {
                    parts.push((1, Number(dice.number())));
                }
                if dice.below(4) > 0 {
                    parts.push((2, Number(dice.number())));
                }
                parts.push((5, Number(dice.pick(&[3, 3, 9, 9, 0, 5, 18, 25]))));
            }
            1017 => {
                for _ in 0..dice.below(12) {
                    let who = dice.pick(&[ALPHA, ALPHA, BRAVO, 0]);
                    let which = dice.pick(&[5, 5, 1, 27]);
                    parts.push((1, attribute(who, which, dice.number())));
                }
            }
            2032 => {
                match dice.below(4) {
                    0 => {
                        parts.push((5, Number(dice.pick(&[255, 255, 4]))));
                        parts.push((6, Number(dice.pick(&[200, 100, 4]))));
                    }
                    _ => {
                        parts.push((6, Number(dice.pick(&[1, 1, 1, 2]))));
                        parts.push((7, text(&some_line(dice))));
                    }
                };
            }
            _ => {
                parts.push((1, Number(1)));
                for _ in 0..dice.below(25) {
                    let category = match dice.below(5) {
                        0 => dice.number(),
                        _ => u64::from(dice.pick(&COMPOSE_CATEGORIES)),
                    };
                    parts.push((2, pair(category, dice.number())));
                }
            }
        }
        message(&parts)
    }

    /// The same bytes with a few of them changed, added, taken out or cut
    /// off.
    fn damaged(dice: &mut Dice, mut bytes: Vec<u8>) -> Vec<u8> {
        for _ in 0..1 + dice.below(3) {
            let at = dice.below(bytes.len() + 1);
            match dice.below(6) {
                0 if at < bytes.len() => bytes[at] = dice.byte(),
                1 if at < bytes.len() => bytes[at] ^= 1 << dice.below(8),
                2 => bytes.insert(at, dice.byte()),
                3 if at < bytes.len() => {
                    bytes.remove(at);
                }
                4 => bytes.truncate(at),
                _ => {
                    let more = dice.below(4);
                    bytes.extend(dice.bytes(more));
                }
            }
        }
        bytes
    }

    /// Checks what every event must keep to, whatever the message was.
    fn check(number: u32, payload: &[u8], events: &[Event]) {
        assert!(events.len() <= MAX_EVENTS);
        if number != 1017 {
            assert!(events.len() <= 1, "message {number}");
        }
        if pb::try_decode(payload).is_none_or(|fields| fields.is_empty()) {
            assert_eq!(events, [], "message {number}");
        }
        for one in events {
            match (number, one) {
                (1102, Event::WarehouseListed { items, .. }) => {
                    assert!(items.len() <= MAX_ITEMS);
                    assert!(items.iter().all(|item| item.uid != 0 && item.kind != 0));
                }
                (1102, Event::WarehouseDeposit { uid, item }) => {
                    assert!(*uid != 0 || item.is_some());
                    assert!(item.is_none_or(|item| item.uid != 0 && item.kind != 0));
                }
                (1102, Event::WarehouseWithdraw { uid }) => assert_ne!(*uid, 0),
                (1009, Event::WarehouseGold { .. }) => {}
                (1009, Event::BagItemGone { uid }) => assert_ne!(*uid, 0),
                (1017, Event::Silver { .. }) => {}
                (2032, Event::DialogBegins | Event::DialogEnds | Event::BankMenu) => {}
                (2032, Event::BankCount { total, .. } | Event::BankSaid { total, .. }) => {
                    assert!(*total < 1_000_000_000_000_000);
                }
                (7015, Event::ComposeBank { amounts }) => {
                    let categories: Vec<u32> = amounts.iter().map(|pair| pair.0).collect();
                    assert_eq!(categories, COMPOSE_CATEGORIES);
                }
                _ => panic!("message {number} gave {one:?}"),
            }
        }
    }

    /// 10,000 payloads for one of the five numbers: bytes with no plan, bytes
    /// from the corners of the format, good messages, and good messages with
    /// a few bytes changed. Gives how many of them gave an event.
    fn storm(number: u32, seed: u64) -> u32 {
        let corners: [u8; 16] = [
            0x00, 0x01, 0x02, 0x05, 0x08, 0x09, 0x0A, 0x10, 0x12, 0x28, 0x30, 0x3A, 0x7F, 0x80,
            0xC8, 0xFF,
        ];
        let mut dice = Dice(seed);
        let mut with_events = 0_u32;
        for round in 0..10_000_u32 {
            let payload = match round % 5 {
                0 => {
                    let length = dice.below(60);
                    dice.bytes(length)
                }
                1 => {
                    let length = dice.below(24);
                    (0..length).map(|_| dice.pick(&corners)).collect()
                }
                2 => plausible(&mut dice, number),
                _ => {
                    let good = plausible(&mut dice, number);
                    damaged(&mut dice, good)
                }
            };
            let own_uid = dice.pick(&[Some(ALPHA), Some(ALPHA), Some(BRAVO), Some(0), None]);
            let events = event(number, &payload, own_uid);
            check(number, &payload, &events);
            // The same message gives the same events again.
            assert_eq!(event(number, &payload, own_uid), events);
            with_events += u32::from(!events.is_empty());
        }
        with_events
    }

    #[test]
    fn any_warehouse_payload_never_panics() {
        let with_events = storm(1102, 1_102);
        assert!((500..9_500).contains(&with_events), "{with_events}");
    }

    #[test]
    fn arbitrary_item_payloads_never_panic() {
        let with_events = storm(1009, 1_009);
        assert!((500..9_500).contains(&with_events), "{with_events}");
    }

    #[test]
    fn any_attribute_payload_never_panics() {
        let with_events = storm(1017, 1_017);
        assert!((500..9_500).contains(&with_events), "{with_events}");
    }

    #[test]
    fn arbitrary_dialog_payloads_never_panic() {
        let with_events = storm(2032, 2_032);
        assert!((500..9_500).contains(&with_events), "{with_events}");
    }

    #[test]
    fn arbitrary_bank_payloads_never_panic() {
        let with_events = storm(7015, 7_015);
        assert!((500..9_500).contains(&with_events), "{with_events}");
    }

    #[test]
    fn arbitrary_numbers_never_panic() {
        // Any number with any bytes: only the five numbers give events.
        let mut dice = Dice(65_537);
        for _ in 0..10_000 {
            let number = match dice.below(4) {
                0 => dice.pick(&KINDS),
                1 => (dice.roll() % 10_000) as u32,
                _ => (dice.roll() >> 32) as u32,
            };
            let payload = match dice.below(3) {
                0 => {
                    let length = dice.below(40);
                    dice.bytes(length)
                }
                1 => plausible(&mut dice, dice_kind(number)),
                _ => {
                    let good = plausible(&mut dice, dice_kind(number));
                    damaged(&mut dice, good)
                }
            };
            let events = event(number, &payload, Some(ALPHA));
            if KINDS.contains(&number) {
                check(number, &payload, &events);
            } else {
                assert_eq!(events, [], "message {number}");
            }
        }
    }

    /// One of the five numbers for any number: the number itself when it is
    /// one of them.
    fn dice_kind(number: u32) -> u32 {
        if KINDS.contains(&number) {
            number
        } else {
            KINDS[number as usize % KINDS.len()]
        }
    }
}
