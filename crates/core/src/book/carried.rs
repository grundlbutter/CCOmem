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
/// believed: a bag with a place that could not be read, or worn pieces that
/// are gone and nowhere to be seen. A break of this length between two looks
/// starts the wait again.
const HOLD: u64 = 10;

/// The game's message can come a moment before memory shows what it says. So
/// a message counts this many seconds longer than the look after it.
const LAG: u64 = 2;

/// The most ids that are remembered as taken out of one character's bag.
/// Those that the kept bag holds always have room.
const MAX_GONE: usize = 256;

/// The most game clients with a first look that waits for its second.
const MAX_FIRST_LOOKS: usize = 64;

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

/// Who a client's first look showed. It waits for a second one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FirstLook {
    uid: u64,
    name: String,
    level: u32,
    at: u64,
}

/// A bag with holes, and since when every look has shown it so.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BagWait {
    items: Vec<Item>,
    holes: usize,
    since: u64,
}

/// What the guards remember of one character. None of it is content, and
/// none of it outlasts the game client.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Notes {
    /// The map of the last good look that knew one.
    pub(super) map: Option<u32>,
    /// The items that the game itself took out of the bag, each with the
    /// time of the message.
    gone: BTreeMap<u64, u64>,
    /// The last thing the game itself said of the silver, and when.
    silver_said: Option<Amount>,
    /// When a look last showed silver above 0.
    had_silver: Option<u64>,
    /// The other name that the last look showed.
    other_name: Option<String>,
    /// When the last good look was.
    looked: Option<u64>,
    bag_wait: Option<BagWait>,
    /// The ids of the worn pieces that are gone, and since when.
    worn_wait: Option<(Vec<u64>, u64)>,
}

impl Notes {
    /// The row of like looks is broken. What waited begins again.
    fn end_waits(&mut self) {
        self.other_name = None;
        self.bag_wait = None;
        self.worn_wait = None;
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
        let steady = |last: u64| last <= now && now - last < HOLD;
        if !self.notes.looked.is_some_and(steady) {
            // Nothing was seen "on every look" over a break.
            self.notes.end_waits();
        }
        self.notes.looked = Some(now);
        self.notes.other_name = None;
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
        let items: Vec<Item> = records
            .iter()
            .take(MAX_BAG)
            .map(|&record| Item::from(record))
            .collect();
        if let Some(kept) = &self.bag {
            let taken = |item: &Item| self.notes.gone.contains_key(&item.uid);
            if items.is_empty() && !kept.items.iter().all(taken) {
                // Nothing is in it, and the game never took it all out.
                return false;
            }
            if seen.bag_holes > 0 {
                let holes = seen.bag_holes;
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
            // A piece that could not be read keeps what was known of it.
            if !seen.worn_holes[place] && record.as_ref().is_none_or(record_fits) {
                *piece = record.map(Piece::from);
            }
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
            self.notes.had_silver = Some(now);
        } else if kept.is_some_and(|kept| kept > 0) {
            let had = self.notes.had_silver.unwrap_or(0).min(now);
            let said = |said: Amount| said.amount == 0 && said.ts.saturating_add(LAG) >= had;
            if !self.notes.silver_said.is_some_and(said) {
                // The game's own last word is not 0.
                return false;
            }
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
    /// - **A character that the book does not hold** is let in by the second
    ///   of two looks in a row that agree in id, name and level. In a row
    ///   means that no other look at the same client came between them. When
    ///   the book is full, another character leaves: first one with no
    ///   warehouse and nothing in the two banks, and of such the one that
    ///   was not seen for the longest time.
    /// - **Another name** of a character is taken from the second look in a
    ///   row that shows it. Nothing else of the first one is taken.
    /// - **An empty bag** takes the place of a bag with items only when the
    ///   game's messages took out every one of them since the last look that
    ///   had some.
    /// - **Silver 0** takes the place of an amount only when 0 is also the
    ///   last thing that the game's messages said of the silver, since the
    ///   last look that had some.
    /// - **A bag with a place that could not be read** is taken after every
    ///   look for 10 seconds showed the same, or at once while no bag is
    ///   kept.
    /// - **A worn place that could not be read** keeps its piece.
    /// - **A worn piece that is gone** was taken off when it is in the bag.
    ///   Otherwise the look at the worn pieces is taken only after the same
    ///   pieces were gone for 10 seconds, and never while nothing at all is
    ///   worn.
    /// - A bag or a silver with a number above [`MAX_NUMBER`] is taken as
    ///   not read, and so is such a worn piece.
    ///
    /// What is not believed leaves the kept things as they are, with their
    /// old time, until a look that is believed changes them. The `ts` of the worn pieces, the
    /// bag and the silver moves only when their content changes.
    /// [`Character::seen`] moves with every look that is believed. That is no
    /// change of content.
    pub fn look_from(&mut self, client: u32, seen: &Seen, now: u64) -> bool {
        let first = self.first_looks.remove(&client);
        if self.skipped.contains(&seen.uid) {
            return false;
        }
        let good =
            seen.level != 0 && (1..=MAX_NUMBER).contains(&seen.uid) && possible_name(&seen.name);
        let now = time(now);
        match self.characters.get_mut(&seen.uid) {
            Some(character) if !good => {
                character.notes.end_waits();
                return false;
            }
            Some(character) => {
                let notes = &mut character.notes;
                if character.name != seen.name && notes.other_name.as_ref() != Some(&seen.name) {
                    notes.end_waits();
                    notes.other_name = Some(seen.name.clone());
                    return false;
                }
            }
            None if !good => return false,
            None => {
                let agrees = |first: FirstLook| {
                    (first.uid, first.name.as_str(), first.level)
                        == (seen.uid, seen.name.as_str(), seen.level)
                };
                if !first.is_some_and(agrees) {
                    self.remember_first(client, seen, now);
                    return false;
                }
            }
        }
        let admitted = self.admit(seen.uid, &seen.name, seen.level, now);
        let Some(character) = self.characters.get_mut(&seen.uid) else {
            return false;
        };
        let carried = character.carry(seen, now);
        if carried && !admitted {
            self.rev = self.rev.saturating_add(1);
        }
        admitted || carried
    }

    fn remember_first(&mut self, client: u32, seen: &Seen, now: u64) {
        if self.first_looks.len() >= MAX_FIRST_LOOKS {
            let oldest = self.first_looks.iter().min_by_key(|(_, first)| first.at);
            if let Some(oldest) = oldest.map(|(&client, _)| client) {
                self.first_looks.remove(&oldest);
            }
        }
        let first = FirstLook {
            uid: seen.uid,
            name: seen.name.clone(),
            level: seen.level,
            at: now,
        };
        self.first_looks.insert(client, first);
    }

    /// Forgets the first looks at this character.
    pub(super) fn forget_first(&mut self, uid: u64) {
        self.first_looks.retain(|_, first| first.uid != uid);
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
        self.forget_first(uid);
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
