//! What a character carries: the worn pieces, the bag and the silver. It
//! comes from looks at the game client's memory.
//!
//! Memory can be wrong for a moment. While the game loads or closes, a
//! record is there with zeros in it, a bag is empty, or the silver is 0. So
//! a look is not simply put down. [`Book::look`] says what is believed.

use std::collections::BTreeMap;

use super::{
    possible_name, record_fits, time, Amount, Bag, Book, Character, Item, Piece, Worn, MAX_BAG,
    MAX_NUMBER, MAX_SKIPPED, WORN_PLACES,
};
use crate::kinds::{Event, ItemRec};

/// How long, in seconds, every look must show the same before an odd state is
/// believed: a bag of which some items are unknown, or worn pieces that are
/// gone and nowhere to be seen. A break of this length between two looks
/// starts the wait again.
const HOLD: u64 = 10;

/// The game's message can come a moment before memory shows what it says. So
/// a message counts this many seconds longer than the look after it.
const LAG: u64 = 2;

/// The most ids that are remembered as taken out of one character's bag.
/// Those that the kept bag holds always have room.
const MAX_GONE: usize = 256;

/// The most game clients whose last look is remembered.
const MAX_LAST_LOOKS: usize = 64;

/// One look at the memory of a game client, as the caller hands it over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The id of the character.
    pub uid: u64,
    /// The name of the character.
    pub name: String,
    /// The level of the character. 0 while no character is loaded.
    pub level: u32,
    /// The silver that the character carries. `None` when it was not read.
    pub silver: Option<u64>,
    /// The map that the character stands on. `None` when it was not read.
    pub map_id: Option<u32>,
    /// The items of the bag that could be read, in the bag's order. `None`
    /// when the bag could not be read at all.
    pub bag: Option<Vec<ItemRec>>,
    /// How many places of the bag hold an item that could not be read.
    pub bag_holes: usize,
    /// The worn pieces: head, necklace, armor, right hand, left hand, ring,
    /// bottle, boots. `None` when they could not be read at all.
    pub worn: Option<[Option<ItemRec>; WORN_PLACES]>,
    /// The worn places whose piece could not be read, in the same order.
    pub worn_holes: [bool; WORN_PLACES],
}

/// What the last look at a game client showed. The next look at the same
/// client is compared with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LastLook {
    uid: u64,
    name: String,
    level: u32,
    at: u64,
    /// The look showed a new character or a new name, and waits for a second
    /// one that agrees with it.
    waits: bool,
    /// The silver and the map, when they were read and are not 0.
    silver: Option<u64>,
    map: Option<u32>,
    /// The bag, when it holds something and every place of it was read.
    bag: Option<Vec<ItemRec>>,
}

impl LastLook {
    fn new(seen: &Seen, now: u64) -> LastLook {
        let whole =
            |bag: &&Vec<ItemRec>| seen.bag_holes == 0 && !bag.is_empty() && bag.iter().all(is_item);
        let bag = seen.bag.as_ref().filter(whole);
        LastLook {
            uid: seen.uid,
            name: seen.name.clone(),
            level: seen.level,
            at: now,
            waits: false,
            silver: seen.silver.filter(|&amount| amount != 0),
            map: seen.map_id.filter(|&map| map != 0),
            bag: bag.map(|bag| bag.iter().take(MAX_BAG).copied().collect()),
        }
    }

    /// Whether this look is the second in a row after `before`: both show
    /// the same new character or the same new name.
    fn confirms(&self, before: &LastLook) -> bool {
        before.waits
            && in_a_row(before.at, self.at)
            && (self.uid, &self.name, self.level) == (before.uid, &before.name, before.level)
    }

    /// Whether the character does something on this client: its silver, its
    /// map or its bag is another one than in the look before.
    fn moved_on(&self, before: &LastLook) -> bool {
        fn differ<V: PartialEq>(one: &Option<V>, other: &Option<V>) -> bool {
            one.is_some() && other.is_some() && one != other
        }
        differ(&self.silver, &before.silver)
            || differ(&self.map, &before.map)
            || differ(&self.bag, &before.bag)
    }
}

/// Whether a record describes an item. Without an id or a type it does not:
/// a game that loads or closes leaves such records behind, and nobody knows
/// what belongs there.
fn is_item(record: &ItemRec) -> bool {
    record.uid != 0 && record.kind != 0
}

/// Whether a look at `now` still follows the one at `last`. After a longer
/// break, or when the clock was set back, a new row begins.
fn in_a_row(last: u64, now: u64) -> bool {
    last <= now && now - last < HOLD
}

/// A bag with holes, and since when every look has shown it so.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BagWait {
    items: Vec<Item>,
    holes: usize,
    since: u64,
}

/// What the guards remember of one character. None of it is content. Only
/// `client` outlasts the game client.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Notes {
    /// The game client whose looks at this character are believed.
    client: Option<u32>,
    /// The map of the last good look that knew one.
    pub(super) map: Option<u32>,
    /// The items that the game itself took out of the bag, each with the
    /// time of the message.
    gone: BTreeMap<u64, u64>,
    /// The last thing the game itself said of the silver, and when. A look
    /// that shows silver ends it, unless it was said just before.
    silver_said: Option<Amount>,
    /// When the last good look was.
    looked: Option<u64>,
    bag_wait: Option<BagWait>,
    /// The ids of the worn pieces that are gone, and since when.
    worn_wait: Option<(Vec<u64>, u64)>,
}

impl Notes {
    /// The row of like looks is broken. What waited begins again.
    fn end_waits(&mut self) {
        self.bag_wait = None;
        self.worn_wait = None;
    }

    /// Forgets what holds only while the game client runs.
    pub(super) fn end_client(&mut self) {
        *self = Notes {
            client: self.client,
            ..Notes::default()
        };
    }
}

/// Whether something that was said at `at` still counts for a look at `now`
/// although a look came in between.
fn just_said(at: u64, now: u64) -> bool {
    at <= now && now - at <= LAG
}

impl Character {
    /// Remembers what a live message says about the bag and the silver. The
    /// next looks are judged by it.
    pub(super) fn note(&mut self, event: &Event, now: u64) {
        let gone = match event {
            Event::Silver { amount } => {
                self.notes.silver_said = Some(Amount {
                    amount: *amount,
                    ts: now,
                });
                return;
            }
            Event::WarehouseWithdraw { uid } => {
                // It is in the bag again.
                self.notes.gone.remove(uid);
                return;
            }
            Event::BagItemGone { uid } => *uid,
            Event::WarehouseDeposit { uid, item } => match item {
                Some(record) if *uid == 0 => record.uid,
                _ => *uid,
            },
            _ => return,
        };
        if gone == 0 {
            return;
        }
        self.notes.gone.insert(gone, now);
        self.forget_gone(now);
        if self.notes.gone.len() > MAX_GONE {
            // The oldest leaves that the kept bag does not hold. There is
            // one: a bag is smaller than this list.
            let in_bag = |uid: u64| self.bag_holds(uid);
            let others = self.notes.gone.iter().filter(|(&uid, _)| !in_bag(uid));
            let oldest = others.min_by_key(|(_, &at)| at).map(|(&uid, _)| uid);
            if let Some(oldest) = oldest {
                self.notes.gone.remove(&oldest);
            }
        }
    }

    fn bag_holds(&self, uid: u64) -> bool {
        let mut items = self.bag.iter().flat_map(|bag| &bag.items);
        items.any(|item| item.uid == uid)
    }

    /// Drops the ids that explain nothing any more: those that are not in the
    /// kept bag, unless a message named them within the last [`LAG`] seconds.
    fn forget_gone(&mut self, now: u64) {
        let mut gone = std::mem::take(&mut self.notes.gone);
        gone.retain(|&uid, &mut at| just_said(at, now) || self.bag_holds(uid));
        self.notes.gone = gone;
    }

    /// Takes what a good look shows of the things that the character
    /// carries. The answer says whether the content changed.
    fn carry(&mut self, seen: &Seen, now: u64) -> bool {
        if !self.notes.looked.is_some_and(|last| in_a_row(last, now)) {
            // Nothing was seen "on every look" over a break.
            self.notes.end_waits();
        }
        self.notes.looked = Some(now);
        if let Some(map) = seen.map_id.filter(|&map| map != 0) {
            self.notes.map = Some(map);
        }
        let worn = self.carry_worn(seen, now);
        let bag = self.carry_bag(seen, now);
        let silver = self.carry_silver(seen.silver, now);
        worn || bag || silver
    }

    fn carry_bag(&mut self, seen: &Seen, now: u64) -> bool {
        let wait = self.notes.bag_wait.take();
        self.forget_gone(now);
        let Some(records) = seen.bag.as_ref() else {
            return false;
        };
        if !records.iter().all(record_fits) {
            return false;
        }
        let shown = records.iter().filter(|record| is_item(record));
        let items: Vec<Item> = shown.map(|&record| Item::from(record)).collect();
        let holes = seen
            .bag_holes
            .saturating_add(records.len().saturating_sub(items.len()));
        let items: Vec<Item> = items.into_iter().take(MAX_BAG).collect();
        if items.is_empty() && holes > 0 {
            // Something is in it, and none of it could be read.
            return false;
        }
        if let Some(kept) = &self.bag {
            let taken = |item: &Item| self.notes.gone.contains_key(&item.uid);
            if items.is_empty() && !kept.items.iter().all(taken) {
                // Nothing is in it, and the game never took it all out.
                return false;
            }
            if holes > 0 {
                let since = wait
                    .filter(|wait| wait.items == items && wait.holes == holes)
                    .map_or(now, |wait| wait.since);
                self.notes.bag_wait = Some(BagWait {
                    items: items.clone(),
                    holes,
                    since,
                });
                if now.saturating_sub(since) < HOLD {
                    return false;
                }
            }
        }
        let changed = self.bag.as_ref().map(|bag| &bag.items) != Some(&items);
        if changed {
            self.bag = Some(Bag { ts: now, items });
        }
        // This look settles what was said before it. Only what was said just
        // now can be ahead of memory.
        self.notes.gone.retain(|_, &mut at| just_said(at, now));
        changed
    }

    fn carry_worn(&mut self, seen: &Seen, now: u64) -> bool {
        let wait = self.notes.worn_wait.take();
        let Some(places) = seen.worn.as_ref() else {
            return false;
        };
        let kept = self.worn.map_or([None; WORN_PLACES], |worn| worn.pieces);
        let mut pieces = kept;
        for (place, piece) in pieces.iter_mut().enumerate() {
            let record = places[place];
            let readable = |record: &ItemRec| is_item(record) && record_fits(record);
            if !seen.worn_holes[place] && record.as_ref().is_none_or(readable) {
                *piece = record.map(Piece::from);
            } else if piece.is_none() {
                // Something is worn here, and nobody knows what. An empty
                // place would be a false answer, so there is none.
                return false;
            }
            // Otherwise the unread piece keeps what was known of it.
        }
        let is_worn = |uid: u64| pieces.iter().flatten().any(|piece| piece.item.uid == uid);
        let in_bag = |uid: u64| seen.bag.iter().flatten().any(|record| record.uid == uid);
        let gone: Vec<u64> = kept
            .iter()
            .flatten()
            .map(|piece| piece.item.uid)
            .filter(|&uid| !is_worn(uid) && !in_bag(uid))
            .collect();
        if !gone.is_empty() {
            if pieces.iter().all(Option::is_none) {
                // Nothing is worn at all, and it is not in the bag either:
                // that is how a closing game looks.
                return false;
            }
            let since = wait
                .filter(|(before, _)| *before == gone)
                .map_or(now, |(_, since)| since);
            self.notes.worn_wait = Some((gone, since));
            if now.saturating_sub(since) < HOLD {
                return false;
            }
        }
        let changed = self.worn.map(|worn| worn.pieces) != Some(pieces);
        if changed {
            self.worn = Some(Worn { ts: now, pieces });
        }
        changed
    }

    fn carry_silver(&mut self, silver: Option<u64>, now: u64) -> bool {
        let Some(amount) = silver.filter(|&amount| amount <= MAX_NUMBER) else {
            return false;
        };
        let kept = self.silver.map(|silver| silver.amount);
        if amount > 0 {
            // Only what was said just now can be ahead of memory.
            let said = self.notes.silver_said;
            self.notes.silver_said = said.filter(|said| just_said(said.ts, now));
        } else if kept.is_some_and(|kept| kept > 0)
            && self.notes.silver_said.is_none_or(|said| said.amount != 0)
        {
            // The game's own last word is not 0.
            return false;
        }
        let changed = kept != Some(amount);
        if changed {
            self.silver = Some(Amount { amount, ts: now });
        }
        changed
    }
}

impl Book {
    /// Takes one look at the memory of a game client. With more than one
    /// client running, call [`Book::look_from`] instead: this one takes all
    /// looks as looks at the same client.
    pub fn look(&mut self, seen: &Seen, now: u64) -> bool {
        self.look_from(0, seen, now)
    }

    /// Takes one look at the memory of the game client `client`. That is any
    /// number that tells the running clients apart. `now` is the time of the
    /// look.
    ///
    /// Gives `true` when the content of the book changed. Then
    /// [`Book::rev`] rose by one, however much the look changed.
    ///
    /// What is believed:
    ///
    /// - **Nothing of a look** with level 0, with the id 0 or one above
    ///   [`MAX_NUMBER`], or with a name that cannot be one: empty, blank,
    ///   longer than [`MAX_NAME`](super::MAX_NAME), or with a control
    ///   character in it.
    /// - **A new character** needs two looks in a row that agree in id, name
    ///   and level. In a row means: at the same client, less than 10 seconds
    ///   apart, and with no other look at that client between them.
    /// - **A new name** of a known character needs two such looks too. The
    ///   first one changes nothing.
    /// - **A full book** makes room for a new character only by dropping one
    ///   with no warehouse and nothing in the two banks: of these, the one
    ///   that was not seen for the longest time. When there is none, the new
    ///   one stays out.
    /// - **Two clients with the same character.** The game keeps only one of
    ///   them connected, and the other one shows old things for as long as
    ///   its window is open. The client that began to show the character
    ///   last is believed. Another one is believed again when it showed
    ///   something else in between, or when the silver, the map or the bag
    ///   changes on it.
    /// - **No items at all**, where the book has some: only when the game
    ///   said of each of them that it went out of the bag.
    /// - **Silver 0**, where the book has more: only when the game's own
    ///   last word on the silver was 0, and no later look showed silver.
    /// - **Unread places of the bag.** A record without an id or a type
    ///   counts as one. The other items replace a known bag once all looks
    ///   of 10 seconds agree. A first bag needs no such time. When not one
    ///   item could be read, the look says nothing about the bag.
    /// - **Unread worn pieces.** The piece that the book has for that place
    ///   stays. When it has none, the look says nothing about any of the
    ///   worn pieces.
    /// - **Pieces no longer worn.** One that lies in the bag now is believed
    ///   at once. If it is in neither place, all looks of 10 seconds must
    ///   miss the same pieces. A character that wears nothing, with the
    ///   pieces not in the bag, is never believed.
    /// - A bag or a silver with a number above [`MAX_NUMBER`] is taken as
    ///   not read, and so is such a worn piece.
    ///
    /// What is not believed leaves the kept things as they are, with their
    /// old time, until a look that is believed changes them. The `ts` of the
    /// worn pieces, the bag and the silver moves only when their content
    /// changes. [`Character::seen`] moves with every look that is believed.
    /// That is no change of content.
    pub fn look_from(&mut self, client: u32, seen: &Seen, now: u64) -> bool {
        let before = self.last_looks.remove(&client);
        if self.skipped.contains(&seen.uid) {
            return false;
        }
        let good =
            seen.level != 0 && (1..=MAX_NUMBER).contains(&seen.uid) && possible_name(&seen.name);
        let now = time(now);
        let known = self.characters.get_mut(&seen.uid);
        if !good {
            if let Some(character) = known.filter(|known| known.notes.client == Some(client)) {
                character.notes.end_waits();
            }
            return false;
        }
        let mut look = LastLook::new(seen, now);
        let confirmed = before.as_ref().is_some_and(|before| look.confirms(before));
        let believed = match known {
            None => confirmed,
            Some(character) => {
                let same_client = character.notes.client.is_none_or(|one| one == client);
                // This client showed the character before, another one began
                // to show it later, and nothing happens on this one.
                let left_open = |before: &LastLook| {
                    before.uid == look.uid && !before.waits && !look.moved_on(before)
                };
                if !same_client && before.as_ref().is_some_and(left_open) {
                    self.remember(client, look);
                    return false;
                }
                let believed = confirmed || character.name == seen.name;
                if !believed || !same_client {
                    character.notes.end_waits();
                }
                believed
            }
        };
        look.waits = !believed;
        self.remember(client, look);
        if !believed {
            return false;
        }
        let admitted = self.admit(seen.uid, &seen.name, seen.level, now);
        let Some(character) = self.characters.get_mut(&seen.uid) else {
            return false;
        };
        character.notes.client = Some(client);
        let carried = character.carry(seen, now);
        if carried && !admitted {
            self.rev = self.rev.saturating_add(1);
        }
        admitted || carried
    }

    fn remember(&mut self, client: u32, look: LastLook) {
        if self.last_looks.len() >= MAX_LAST_LOOKS {
            let oldest = self.last_looks.iter().min_by_key(|(_, last)| last.at);
            if let Some(oldest) = oldest.map(|(&client, _)| client) {
                self.last_looks.remove(&oldest);
            }
        }
        self.last_looks.insert(client, look);
    }

    /// Forgets the last look at the client that shows this character. The
    /// looks at another client that was left open with it are remembered: it
    /// must not pass for one that shows the character anew.
    pub(super) fn forget_client(&mut self, uid: u64) {
        let client = self.character(uid).and_then(|known| known.notes.client);
        self.last_looks
            .retain(|&one, last| last.uid != uid || client.is_some_and(|client| client != one));
    }

    /// Puts the character `uid` on the list of those to skip. What the book
    /// holds of it is dropped, and nothing of it is taken from now on.
    ///
    /// Gives `true` when the character is on the list now. `false` means
    /// that it is not: the id is 0 or above [`MAX_NUMBER`], or the list has
    /// [`MAX_SKIPPED`] others.
    ///
    /// The list is not in the book's file. The caller saves it, and gives it
    /// to the book again after a start, before the first look.
    pub fn skip(&mut self, uid: u64) -> bool {
        if !(1..=MAX_NUMBER).contains(&uid) {
            return false;
        }
        if !self.skipped.contains(&uid) && self.skipped.len() >= MAX_SKIPPED {
            return false;
        }
        self.skipped.insert(uid);
        self.last_looks.retain(|_, last| last.uid != uid);
        if self.characters.remove(&uid).is_some() {
            self.rev = self.rev.saturating_add(1);
        }
        true
    }

    /// Takes the character `uid` off the list of those to skip. It comes in
    /// as a new one, from the next two looks. Gives `true` when it was on the
    /// list.
    pub fn unskip(&mut self, uid: u64) -> bool {
        self.skipped.remove(&uid)
    }

    /// The ids of the characters to skip, from the smallest up. At most
    /// [`MAX_SKIPPED`].
    pub fn skipped(&self) -> impl Iterator<Item = u64> + '_ {
        self.skipped.iter().copied()
    }
}

#[cfg(test)]
mod tests;
