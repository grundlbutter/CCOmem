//! One game client, looked at on a rhythm.
//!
//! [`ClientLooks::step`] is called again and again, ten times a second or less often, with the
//! time and the client's memory. It decides what is due:
//!
//! - the own character's record, once a second;
//! - the bag, when its list or its count is another one than before, or after 2 seconds;
//! - the worn pieces, when one of the eight addresses is another one, or after 10 seconds.
//!
//! Every look ends with a second read of what leads to the items, and of the id, the name and
//! the record's own address. If the first changed, those items count as not read. If the second
//! changed, another character came in between, and the whole look is dropped.
//!
//! What a look found is handed over as the book's own [`Seen`]. It has no clock of its own and
//! keeps nothing but the last items.

use ccomem_core::book::{Seen, MAX_BAG, WORN_PLACES};
use ccomem_core::builds::{image_header, Way, IMAGE_HEADER_MOST};
use ccomem_core::hero::{find, read_hero, read_id, read_level, same_hero, Hero, Located, Place};
use ccomem_core::hero::{FIND_MOST, ID_LEAST, READ_HERO_MOST, SAME_HERO_MOST};
use ccomem_core::items::{bag_head, read_bag, read_worn, worn_heads, Bag, Item, Worn};
use ccomem_core::items::{HEADS_MOST, READ_BAG_MOST, READ_WORN_MOST};
use ccomem_core::kinds::ItemRec;
use ccomem_core::source::{Cost, Source};

/// How often the own character's record is read, in milliseconds.
pub const RECORD_EVERY: u64 = 1_000;

/// After this long the bag is read again although nothing says that it changed.
pub const BAG_EVERY: u64 = 2_000;

/// The same for the worn pieces.
pub const WORN_EVERY: u64 = 10_000;

/// The most one [`ClientLooks::step`] asks of a source, whatever the memory holds.
pub const STEP_MOST: Cost = IMAGE_HEADER_MOST
    .plus(FIND_MOST)
    .plus(READ_HERO_MOST)
    .plus(HEADS_MOST)
    .plus(READ_BAG_MOST)
    .plus(READ_WORN_MOST)
    .plus(HEADS_MOST)
    .plus(SAME_HERO_MOST);

/// What a client came to at the last look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// A character is in the game world and is read.
    Reading,
    /// The client is of a build that the program has no numbers for. Nothing more is read.
    UnknownBuild,
    /// The build is known, and no character is in the game world.
    NoCharacter,
    /// Something could not be read, or what was read cannot be a character.
    Unreadable,
    /// It showed one character and received the messages of another. Nothing is read but the
    /// id, until the record shows another one.
    Stopped,
}

/// What one look gave. It holds a character's name, so it cannot be printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Learned {
    /// What the client came to.
    pub state: State,
    /// What was seen, for the book. Only in the state [`State::Reading`], and `None` there when
    /// the look was dropped.
    pub seen: Option<Seen>,
}

/// How often each part was read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// The own character's record.
    pub records: u64,
    /// The bag.
    pub bags: u64,
    /// The worn pieces.
    pub worn: u64,
}

/// Items as they were read last, and what led to them then.
struct Kept<H, T> {
    head: H,
    at: u64,
    items: T,
}

type KeptBag = Kept<[u64; 2], Bag>;
type KeptWorn = Kept<[u64; 8], Worn>;

/// The looks at one game client.
pub struct ClientLooks {
    way: Way,
    /// The numbers in the header of the program image. They never change.
    header: Option<(u32, u32)>,
    build: Option<&'static str>,
    /// Where the last look found the record.
    record: Option<u64>,
    state: State,
    next: Option<u64>,
    /// The character that the last look showed. The items are this one's.
    uid: Option<u64>,
    map: Option<u32>,
    bag: Option<KeptBag>,
    worn: Option<KeptWorn>,
    /// The id that a stopped client's record holds.
    stopped: Option<u64>,
    counts: Counts,
}

impl ClientLooks {
    /// The looks at a client that was not looked at yet.
    pub fn new(way: Way) -> ClientLooks {
        ClientLooks {
            way,
            header: None,
            build: None,
            record: None,
            state: State::Unreadable,
            next: None,
            uid: None,
            map: None,
            bag: None,
            worn: None,
            stopped: None,
            counts: Counts::default(),
        }
    }

    /// What the client came to at the last look.
    pub fn state(&self) -> State {
        self.state
    }

    /// The name of its build, when that is known.
    pub fn build(&self) -> Option<&'static str> {
        self.build
    }

    /// Where the own character's record lies, if the last look found it.
    pub fn record(&self) -> Option<u64> {
        self.record
    }

    /// The id of the character in it, while one is read.
    pub fn character(&self) -> Option<u64> {
        self.uid
    }

    /// The map that the character stands on, as the last good look showed it.
    pub fn map(&self) -> Option<u32> {
        self.map
    }

    /// How often each part was read so far.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// Stops the client: from now on nothing is read but the id of its record, until that is
    /// another one than now.
    pub fn stop(&mut self) {
        if let Some(uid) = self.uid {
            self.forget();
            self.stopped = Some(uid);
            self.state = State::Stopped;
        }
    }

    /// The time stamp and the size in the header of the client's program image, once they were
    /// read. They say which build it is, also when that one is not known.
    pub fn header(&self) -> Option<(u32, u32)> {
        self.header
    }

    /// Whether the character of the last look is still in the game world, by a new read of the
    /// record. What came before this read, and after that look, was this character's then.
    ///
    /// The way to the record is followed anew: the game may have given the old one up.
    pub fn still_there(&self, source: &dyn Source) -> bool {
        let Place::Record(located) = find(source, self.header, self.way) else {
            return false;
        };
        self.uid.is_some()
            && read_id(source, &located) == self.uid
            && read_level(source, &located).is_some_and(|level| level != 0)
    }

    /// Forgets what the last look showed. The next step makes a look at once, with everything
    /// read anew.
    pub fn rest(&mut self) {
        self.forget();
        self.record = None;
        self.next = None;
        self.state = State::Unreadable;
    }

    /// Makes a look, when one is due at `now`. `None` when none is. `now` counts milliseconds
    /// and never goes back.
    pub fn step(&mut self, now: u64, source: &dyn Source) -> Option<Learned> {
        if self.next.is_some_and(|next| now < next) {
            return None;
        }
        self.next = Some(now.saturating_add(RECORD_EVERY));
        let (state, seen) = self.look(now, source);
        self.state = state;
        if state != State::Reading {
            self.forget();
        }
        Some(Learned { state, seen })
    }

    /// Nothing is known of who plays here, or what they carry.
    fn forget(&mut self) {
        self.uid = None;
        self.map = None;
        self.bag = None;
        self.worn = None;
    }

    fn look(&mut self, now: u64, source: &dyn Source) -> (State, Option<Seen>) {
        if self.way == Way::Ordinary && self.header.is_none() {
            self.header = image_header(source);
        }
        self.record = None;
        let located = match find(source, self.header, self.way) {
            Place::Record(located) => located,
            Place::NotYet(build) => {
                self.build = build.map(|build| build.name).or(self.build);
                let state = match self.build {
                    Some(_) => State::NoCharacter,
                    None => State::Unreadable,
                };
                return (state, None);
            }
            Place::Unknown => {
                self.build = None;
                return (State::UnknownBuild, None);
            }
        };
        self.build = Some(located.build.name);
        self.record = Some(located.base);
        if let Some(stopped) = self.stopped {
            match read_id(source, &located) {
                Some(uid) if uid != stopped && uid >= ID_LEAST => self.stopped = None,
                _ => return (State::Stopped, None),
            }
        }
        self.counts.records += 1;
        let hero = read_hero(source, &located);
        let level = match &hero {
            Some(hero) => Some(hero.level),
            // A record without a character may hold no name.
            None => read_level(source, &located),
        };
        if level == Some(0) {
            return (State::NoCharacter, None);
        }
        let Some(hero) = hero.filter(Hero::possible) else {
            return (State::Unreadable, None);
        };
        if self.uid != Some(hero.uid) {
            self.forget();
        }
        let seen = self.items(now, source, &located, &hero);
        if seen.is_none() {
            self.forget();
        }
        (State::Reading, seen)
    }

    /// Reads the items that are due, and then the id once more. `None` when the record is
    /// another one than before.
    fn items(
        &mut self,
        now: u64,
        source: &dyn Source,
        located: &Located,
        hero: &Hero,
    ) -> Option<Seen> {
        let heads = || (bag_head(source, located), worn_heads(source, located));
        let (bag, worn) = heads();
        if due(&self.bag, bag, now, BAG_EVERY) {
            self.counts.bags += u64::from(bag.is_some());
            let read = |head| Some((head, read_bag(source, located)?));
            self.bag = bag.and_then(read).map(|(head, items)| Kept {
                head,
                at: now,
                items,
            });
        }
        if due(&self.worn, worn, now, WORN_EVERY) {
            self.counts.worn += u64::from(worn.is_some());
            let read = |head| Some((head, read_worn(source, located)?));
            self.worn = worn.and_then(read).map(|(head, items)| Kept {
                head,
                at: now,
                items,
            });
        }
        // What was moved while it was read may be there twice, or not at all. So it counts as
        // not read, and the next look reads it.
        let (bag_after, worn_after) = heads();
        self.bag.take_if(|_| bag_after != bag);
        self.worn.take_if(|_| worn_after != worn);
        if !same_hero(source, located, hero) {
            return None;
        }
        self.uid = Some(hero.uid);
        self.map = hero.map_id;
        let bag = self.bag.as_ref().map(|kept| &kept.items);
        let worn = self.worn.as_ref().map(|kept| &kept.items);
        Some(seen(hero, bag, worn))
    }
}

/// Whether items have to be read: what leads to them is another thing than it was, or `every`
/// milliseconds have passed.
fn due<H: PartialEq, T>(kept: &Option<Kept<H, T>>, head: Option<H>, now: u64, every: u64) -> bool {
    kept.as_ref().is_none_or(|kept| {
        head.as_ref() != Some(&kept.head) || now.saturating_sub(kept.at) >= every
    })
}

/// A look as the book takes it. This is the one place where what was read from memory becomes
/// what the book keeps.
pub fn seen(hero: &Hero, bag: Option<&Bag>, worn: Option<&Worn>) -> Seen {
    Seen {
        uid: hero.uid,
        name: hero.name.clone(),
        // A level that does not fit is none, and a look with level 0 is not believed.
        level: u32::try_from(hero.level).unwrap_or(0),
        silver: hero.silver,
        map_id: hero.map_id,
        bag: bag.map(|bag| bag.items.iter().take(MAX_BAG).map(record).collect()),
        bag_holes: bag.map_or(0, |bag| bag.unreadable.len()),
        worn: worn.map(|worn| worn.pieces.map(|piece| piece.as_ref().map(record))),
        worn_holes: worn.map_or([false; WORN_PLACES], |worn| worn.unreadable),
    }
}

/// An item as the book takes it.
fn record(item: &Item) -> ItemRec {
    ItemRec {
        uid: item.uid,
        kind: item.type_id,
        plus: item.plus,
        dura: item.dura,
        max_dura: item.max_dura,
        socket1: item.socket1,
        socket2: item.socket2,
        enchant: item.enchant,
        legendary: item.legendary,
        effect: item.effect.unwrap_or(0),
    }
}
