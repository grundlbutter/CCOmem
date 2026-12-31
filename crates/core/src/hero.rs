//! Finding and reading the own character's record.
//!
//! A game client keeps one record for the character its player is playing:
//! the own character. This file finds that record in a client's memory and
//! reads four things from it: the character's id, name, level and silver. The
//! id of the map the character stands on is read from the program image.
//!
//! **How the record is found.** No name is needed, only the client's memory
//! and the table of builds ([`crate::builds`]). For each build of the table,
//! newest first:
//!
//! 1. The table says where the program image keeps the way to the record:
//!    the root. At the root lie eight bytes, the address of a place.
//! 2. At that place lie two addresses side by side: the record's, and one
//!    that is 16 bytes lower, where the game keeps its own count of who uses
//!    the record.
//! 3. The record starts with the address that tells this build, and it holds
//!    its own address at every place the table lists for this build.
//!
//! A block of memory is read as the record only when it passes every one of
//! these checks. Where no block passes them for any build of the table,
//! nothing is found, nothing is read from any record, and nothing is guessed.
//! That is what happens on a build the table does not know. It also happens
//! on a known build before the game has set the record up, and when a read
//! fails. [`search`] tells the cases apart as far as the memory allows.
//!
//! **What is read.** Each read asks for one exact range: the bytes of one
//! number, one address or one name, and no byte around them. A place the
//! table grades as a guess is never read.
//!
//! **How a look ends.** A look is one round of reads from one client: the
//! record is found, the character is read, and then whatever else that round
//! reads. The game goes on writing all the while. It may give the record up.
//! It may also keep the same record when its player changes to another
//! character: then the record passes every check as before, and only what it
//! holds is new. So the last call of a look is [`same_hero`]. It checks the
//! record again and reads the id and the name again. What the look read is
//! kept only when both are still what the look read first. [`still_there`]
//! alone cannot tell one character from another.
//!
//! **What it costs.** The most each function here can ask of a source is
//! written down next to it ([`LOCATE_MOST`], [`READ_HERO_MOST`],
//! [`STILL_THERE_MOST`], [`SAME_HERO_MOST`]). It does not depend on what the
//! memory holds.
//!
//! Nothing here can panic, whatever the memory holds.

use crate::builds::{self, Build, CharacterFields, Field, MapFields, Way, RECORD_SPAN};
use crate::source::{number_at, u64_at, Cost, Source};

/// Where the own character's record lies in one game client, and of which
/// build that client is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Located {
    /// The build's entry in the table.
    pub build: &'static Build,
    /// The address of the record's first byte.
    pub base: u64,
}

/// The own character, as read from its record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hero {
    /// The character's id.
    pub uid: u64,
    /// The character's name: plain ASCII, at least one character and, on
    /// every build of the table, at most 31.
    pub name: String,
    /// The character's level, as it is read. The game sets it to 0 when the
    /// character leaves the game world.
    pub level: u64,
    /// The silver the character carries. `None` on a build whose place for
    /// it is only a guess: it was not read.
    pub silver: Option<u64>,
    /// The id of the map the character stands on. `None` when no map is
    /// loaded and when the id could not be read.
    pub map_id: Option<u32>,
}

/// The least number that is the id of a player's character.
pub const ID_LEAST: u64 = 1_000_000;

/// A level is less than this.
pub const LEVEL_BELOW: u64 = 256;

/// The most characters a name has.
pub const NAME_MOST: usize = 31;

impl Hero {
    /// Whether the id and the level are ones that a player's character can
    /// have. A record that says anything else is not to be believed at all.
    /// What a name can be was checked when it was read.
    pub fn possible(&self) -> bool {
        self.uid >= ID_LEAST && self.level < LEVEL_BELOW
    }
}

/// The most [`locate`] asks of a source, whatever the memory holds. It asks
/// this much when every build's root leads to a block that passes every
/// check but the last.
pub const LOCATE_MOST: Cost = Cost {
    reads: 42,
    bytes: 400,
};

/// The most [`find`] asks of a source: what [`locate`] asks, and the first
/// eight bytes of the map object.
pub const FIND_MOST: Cost = LOCATE_MOST.plus(Cost { reads: 1, bytes: 8 });

/// The most [`read_hero`] asks of a source on a build of the table: the id,
/// the name, the level and the silver, 4 + 32 + 4 + 4 bytes, and for the map
/// 8 + 4 bytes.
pub const READ_HERO_MOST: Cost = Cost {
    reads: 6,
    bytes: 56,
};

/// The most [`still_there`] asks of a source on a build of the table: what
/// tells the build, and the record's own address at up to three places,
/// eight bytes each.
pub const STILL_THERE_MOST: Cost = Cost {
    reads: 4,
    bytes: 32,
};

/// The most [`same_hero`] asks of a source on a build of the table: the
/// check of [`still_there`], then the id and the name again, 4 + 32 bytes.
pub const SAME_HERO_MOST: Cost = Cost {
    reads: 6,
    bytes: 68,
};

/// What the search for the own character's record came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Search {
    /// The record is there.
    Found(Located),
    /// No record was found, and for at least one build of the table nothing
    /// speaks against it: a part of the way could not be read or still held
    /// 0, or the record was only half set up. The client may be of that
    /// build, before the game has set its record up, or of an unknown build.
    /// Look again later, and do not call the build unknown.
    NotYet,
    /// For every build of the table, the way was read and leads to something
    /// that is not that build's record. The client's build is unknown.
    Unknown,
}

/// Finds the own character's record in a game client, or says how sure it is
/// that the client's build is not in the table. It asks as much as
/// [`locate`].
pub fn search(source: &dyn Source) -> Search {
    let mut nothing = Search::Unknown;
    for build in builds::all() {
        match try_build(source, build) {
            Try::Record(base) => return Search::Found(Located { build, base }),
            Try::Open => nothing = Search::NotYet,
            Try::OtherRecord | Try::RuledOut => {}
        }
    }
    nothing
}

/// What [`find`] came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The build is known, and the record is there.
    Record(Located),
    /// There is no record yet, or it could not be read. With the build, if
    /// that is known already. Look again later.
    NotYet(Option<&'static Build>),
    /// The build is not known. Read nothing more.
    Unknown,
}

/// Finds the own character's record, but only in a client whose build is
/// known ([`builds::known`]). `header` is what [`builds::image_header`] read:
/// `None` says that it could not be read.
///
/// In the ordinary way the header is judged first. When it is not in the
/// table nothing is read at all. When it is, the way to the record of that one
/// build is followed. A record that starts with other bytes than that build's
/// does makes the build unknown, and nothing more of it is read.
///
/// In the stand-in way there is no header to go by, and every build of the
/// table is tried. Here too a way that leads to a record with other first
/// bytes makes the build unknown, unless another build's record is found.
///
/// In both ways the build is known only when its map object, too, lies where
/// the table says. That is read last. While its first bytes are 0 or cannot
/// be read, there is nothing to say yet.
///
/// It asks no more than [`FIND_MOST`].
pub fn find(source: &dyn Source, header: Option<(u32, u32)>, way: Way) -> Place {
    let build = match way {
        Way::StandIn => return find_in_stand_in(source),
        Way::Ordinary => match header.map(builds::by_image) {
            None => return Place::NotYet(None),
            Some(None) => return Place::Unknown,
            Some(Some(build)) => build,
        },
    };
    match try_build(source, build) {
        Try::Record(base) => {
            let located = Located { build, base };
            match builds::known(&located, header, way) {
                true => with_map(source, located),
                false => Place::Unknown,
            }
        }
        Try::Open | Try::RuledOut => Place::NotYet(Some(build)),
        Try::OtherRecord => Place::Unknown,
    }
}

/// What [`find`] says of a client whose record was found: that depends on the
/// first bytes of its map object.
fn with_map(source: &dyn Source, located: Located) -> Place {
    let build = located.build;
    let at = |offset: u32| source.image_base().checked_add(u64::from(offset));
    let told = at(build.map.object).and_then(|object| address_at(source, object));
    match told {
        None | Some(0) => Place::NotYet(Some(build)),
        _ if told == at(build.map.tell) => Place::Record(located),
        _ => Place::Unknown,
    }
}

/// [`find`] for a stand-in.
fn find_in_stand_in(source: &dyn Source) -> Place {
    let (mut open, mut other) = (false, false);
    for build in builds::all() {
        match try_build(source, build) {
            Try::Record(base) => return with_map(source, Located { build, base }),
            Try::Open => open = true,
            Try::OtherRecord => other = true,
            Try::RuledOut => {}
        }
    }
    if open && !other {
        Place::NotYet(None)
    } else {
        Place::Unknown
    }
}

/// Finds the own character's record in a game client.
///
/// `None` when no build of the table has its record there: the client is of
/// a build the table does not know, the game has not set the record up yet,
/// or part of the way could not be read. [`search`] says which, as far as it
/// can be told.
pub fn locate(source: &dyn Source) -> Option<Located> {
    match search(source) {
        Search::Found(located) => Some(located),
        Search::NotYet | Search::Unknown => None,
    }
}

/// Reads the own character from its record.
///
/// `None` when a part could not be read, when the name is no name, and on a
/// build whose place for the id, the name or the level is only a guess.
///
/// A name is the bytes of its field up to the first zero byte, each of them
/// plain ASCII from 32 to 126. There is no name when it would be empty, when
/// the field holds no zero byte, or when a byte before the zero byte is
/// anything else.
///
/// The level is given as it is read. Whether a level of 0 is believed is not
/// decided here.
pub fn read_hero(source: &dyn Source, located: &Located) -> Option<Hero> {
    let character = &located.build.character;
    if !gives_a_character(character) {
        return None;
    }
    let CharacterFields {
        uid,
        name,
        level,
        silver,
    } = character;
    let base = located.base;
    Some(Hero {
        uid: number(source, base, uid)?,
        name: text(source, base, name)?,
        level: number(source, base, level)?,
        silver: match silver.span() {
            Some(_) => Some(number(source, base, silver)?),
            None => None,
        },
        map_id: map_id(source, &located.build.map),
    })
}

/// The id of the map that is loaded in a client of this build. `None` when
/// none is, when the image does not hold the build's map object where the
/// table says, when a part could not be read, and for a number from 2^31 on:
/// that is no map's id.
fn map_id(source: &dyn Source, map: &MapFields) -> Option<u32> {
    let object = source.image_base().checked_add(u64::from(map.object))?;
    let tell = source.image_base().checked_add(u64::from(map.tell))?;
    if map.id.span().is_none() || address_at(source, object)? != tell {
        return None;
    }
    let id = u32::try_from(number(source, object, &map.id)?).ok()?;
    (1..1 << 31).contains(&id).then_some(id)
}

/// The id alone, as [`read_hero`] reads it.
pub fn read_id(source: &dyn Source, located: &Located) -> Option<u64> {
    number(source, located.base, &located.build.character.uid)
}

/// The level alone, as [`read_hero`] reads it. While no character is in the
/// game world the record holds level 0 and may hold no name, and then
/// [`read_hero`] gives nothing.
pub fn read_level(source: &dyn Source, located: &Located) -> Option<u64> {
    number(source, located.base, &located.build.character.level)
}

/// Whether the record is still where it was found: it still tells the same
/// build and still holds its own address at every place the table lists.
///
/// If it says no, the record was given up or replaced.
///
/// A yes does not say that a set of reads was of one character. This check
/// does not tell one character from another: the game may keep the same
/// record when its player changes to another character. To end a look, call
/// [`same_hero`]. It makes this check and then compares the id and the name.
pub fn still_there(source: &dyn Source, located: &Located) -> bool {
    is_record(source, located.build, located.base)
}

/// Whether the record still holds the character that a look read from it
/// first.
///
/// Call it at the end of a look, after the last read, with the character the
/// look began with. It makes the check of [`still_there`], then reads the id
/// and the name again and compares both with `first`. If it says no, the
/// record was given up or replaced, or the player changed to another
/// character, while the look was made. What the look read may then be a mix
/// of two characters: keep none of it.
///
/// The level and the silver are not read again. They change while a
/// character plays, and the character stays the same.
///
/// The answer is also no when a part could not be read, when the record
/// holds no name, and on a build that gives no character to read. On such a
/// build nothing is read. Where the check of the record fails, neither the
/// id nor the name is read.
///
/// One thing it cannot see: a change to another character and back again
/// between the first read and this one.
pub fn same_hero(source: &dyn Source, located: &Located, first: &Hero) -> bool {
    let character = &located.build.character;
    if !gives_a_character(character) {
        return false;
    }
    let base = located.base;
    still_there(source, located)
        && number(source, base, &character.uid) == Some(first.uid)
        && text(source, base, &character.name).as_deref() == Some(first.name.as_str())
}

/// Whether a build gives a character to read. A character is its id, its
/// name and its level. Where the place of one of them is only a guess, there
/// is none.
fn gives_a_character(character: &CharacterFields) -> bool {
    let CharacterFields {
        uid,
        name,
        level,
        silver: _,
    } = character;
    [uid, name, level]
        .iter()
        .all(|field| field.span().is_some())
}

/// No address below this is a place in a program's memory: Windows keeps the
/// first 64 KiB unused.
pub(crate) const LOWEST: u64 = 0x1_0000;

/// No address from this one on is a place in a program's own memory: Windows
/// keeps the 64 KiB from here on unused, and what lies above them is its own.
pub(crate) const END: u64 = 0x7FFF_FFFF_0000;

/// The address that the eight bytes at `addr` hold.
pub(crate) fn address_at(source: &dyn Source, addr: u64) -> Option<u64> {
    u64_at(&source.read(addr, 8)?, 0)
}

/// What one build's root came to.
enum Try {
    /// It leads to a record of that build, at this address.
    Record(u64),
    /// It leads to no record, and the client may be of that build all the
    /// same.
    Open,
    /// It leads to a record that starts with other bytes than that build's.
    OtherRecord,
    /// What was read is not what a client of that build holds.
    RuledOut,
}

/// Follows `build`'s root and checks whether a record of that build lies
/// where it leads.
fn try_build(source: &dyn Source, build: &Build) -> Try {
    // 0 is an address that is not set yet. Anything else that cannot be the
    // address looked for was put there by another build.
    let wrong = |held: u64| if held == 0 { Try::Open } else { Try::RuledOut };
    // A failed read says nothing, except at an address no program has.
    let failed = |addr: u64| if addr < END { Try::Open } else { Try::RuledOut };
    let Some(root) = source.image_base().checked_add(u64::from(build.root)) else {
        return Try::RuledOut;
    };
    let Some(holder) = address_at(source, root) else {
        return Try::Open;
    };
    if holder < LOWEST || holder % 8 != 0 {
        return wrong(holder);
    }
    // Two addresses side by side: the record's, and the one 16 bytes below.
    let pair = source.read(holder, 16);
    let pair = pair.and_then(|pair| Some((u64_at(&pair, 0)?, u64_at(&pair, 8)?)));
    let Some((base, below)) = pair else {
        return failed(holder);
    };
    if base < LOWEST || base % 16 != 0 || base.checked_sub(16) != Some(below) {
        return wrong(base);
    }
    let Some(tell) = address_at(source, base) else {
        return failed(base);
    };
    if source.image_base().checked_add(u64::from(build.tell)) != Some(tell) {
        return if tell == 0 {
            Try::Open
        } else {
            Try::OtherRecord
        };
    }
    // The record tells this build. Without its own address at every place it
    // is not whole yet, or no longer.
    match holds_itself(source, build, base) {
        true => Try::Record(base),
        false => Try::Open,
    }
}

/// Whether the block at `base` is the own character's record of `build`: it
/// starts with the address that tells the build, and it holds its own
/// address at every place the table lists.
fn is_record(source: &dyn Source, build: &Build, base: u64) -> bool {
    let Some(tell) = source.image_base().checked_add(u64::from(build.tell)) else {
        return false;
    };
    address_at(source, base) == Some(tell) && holds_itself(source, build, base)
}

/// Whether the block at `base` holds its own address at every place the
/// table lists for `build`. Without such a place, a build cannot be used.
fn holds_itself(source: &dyn Source, build: &Build, base: u64) -> bool {
    !build.self_ptrs.is_empty()
        && build.self_ptrs.iter().all(|offset| {
            let whole = offset.checked_add(8).is_some_and(|end| end <= RECORD_SPAN);
            let at = base.checked_add(u64::from(*offset));
            whole && at.and_then(|at| address_at(source, at)) == Some(base)
        })
}

/// The number that `field` of the record at `base` holds. `None` when the
/// field is a guess, cannot be read, or has no size that a number has.
pub(crate) fn number(source: &dyn Source, base: u64, field: &Field) -> Option<u64> {
    let (offset, size) = field.span()?;
    let bytes = source.read(base.checked_add(offset)?, size)?;
    number_at(&bytes, 0, size)
}

/// The name that `field` of the record at `base` holds. `None` when the
/// field is a guess, cannot be read, or holds no name.
fn text(source: &dyn Source, base: u64, field: &Field) -> Option<String> {
    let (offset, size) = field.span()?;
    let bytes = source.read(base.checked_add(offset)?, size)?;
    let field = bytes.get(..size)?;
    // The name ends at the first zero byte. Without one, nothing says where
    // it ends.
    let end = field.iter().position(|byte| *byte == 0)?;
    let name = field.get(..end)?;
    let plain = name.iter().all(|byte| (0x20..=0x7E).contains(byte));
    if name.is_empty() || name.len() > NAME_MOST || !plain {
        return None;
    }
    String::from_utf8(name.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::{find, locate, read_hero, same_hero, still_there, Hero, Located, Place};
    use super::{FIND_MOST, LOCATE_MOST, READ_HERO_MOST, SAME_HERO_MOST, STILL_THERE_MOST};
    use crate::builds::{self, Build, Field, Grade, MapFields, Way, IMAGE_BASE};
    use crate::source::testkit::{FakeSource, World, WorldItem};
    use crate::source::{Cost, Source};
    use std::cell::Cell;

    /// Where a second made-up client lies, far from the first.
    const ELSEWHERE: u64 = 0x0000_0300_0000_0000;

    /// The table, which must hold something for any test to mean anything.
    fn table() -> &'static [Build] {
        let table = builds::all();
        assert!(!table.is_empty(), "the table holds no build");
        table
    }

    /// A client of `build` whose character is Alpha.
    fn alpha(build: &Build) -> World {
        World::new(build).character(1_000_101, "Alpha", 120, 54_321)
    }

    /// Alpha, as [`read_hero`] gives them.
    fn alpha_read() -> Hero {
        Hero {
            uid: 1_000_101,
            name: "Alpha".to_string(),
            level: 120,
            silver: Some(54_321),
            map_id: None,
        }
    }

    /// A client of `build` whose character is Bravo. It lies at the same
    /// addresses as Alpha's client.
    fn bravo(build: &Build) -> World {
        World::new(build).character(1_000_202, "Bravo", 60, 2)
    }

    /// Bravo, as [`read_hero`] gives them.
    fn bravo_read() -> Hero {
        Hero {
            uid: 1_000_202,
            name: "Bravo".to_string(),
            level: 60,
            silver: Some(2),
            map_id: None,
        }
    }

    /// A made-up build, kept for the rest of the test run so that a
    /// [`Located`] can name it.
    fn keep(build: Build) -> &'static Build {
        Box::leak(Box::new(build))
    }

    /// The same source with the eight bytes at `at` holding `value`.
    fn with_address(source: &FakeSource, at: u64, value: u64) -> FakeSource {
        let mut changed = source.clone();
        changed.put(at, &value.to_le_bytes());
        changed.count_anew();
        changed
    }

    /// The same source with one bit of the byte at `at` turned over.
    fn with_bit_turned(source: &FakeSource, at: u64) -> FakeSource {
        let mut changed = source.clone();
        let old = source.read(at, 1).expect("this byte can be read")[0];
        changed.put(at, &[old ^ 0x10]);
        changed.count_anew();
        changed
    }

    /// The same source with the byte at `at` unreadable.
    fn without_byte(source: &FakeSource, at: u64) -> FakeSource {
        let mut changed = source.clone();
        changed.cut(at, 1);
        changed.count_anew();
        changed
    }

    #[test]
    fn the_record_is_found_on_every_build() {
        for build in table() {
            let world = alpha(build);
            let source = world.source();
            let said = Located {
                build,
                base: world.record,
            };
            let located = locate(&source);
            assert_eq!(located, Some(said), "build {}", build.name);
            let located = located.expect("just compared");
            assert!(std::ptr::eq(located.build, build), "the table's own entry");
            assert_eq!(
                read_hero(&source, &located),
                Some(alpha_read()),
                "build {}",
                build.name
            );
            assert!(still_there(&source, &located), "build {}", build.name);
            assert!(
                same_hero(&source, &located, &alpha_read()),
                "build {}",
                build.name
            );
        }
    }

    #[test]
    fn of_two_records_the_newer_build_wins() {
        let table = table();
        let (newest, oldest) = (&table[0], &table[table.len() - 1]);
        assert_ne!(newest.name, oldest.name);
        let first = alpha(newest);
        let second = World::new(oldest)
            .based_at(ELSEWHERE)
            .character(1_000_202, "Bravo", 60, 2);
        let newer = Located {
            build: newest,
            base: first.record,
        };
        let older = Located {
            build: oldest,
            base: second.record,
        };
        // Whichever was laid first.
        for order in [[&first, &second], [&second, &first]] {
            let mut source = FakeSource::new(IMAGE_BASE);
            for world in order {
                world.lay_into(&mut source);
            }
            assert_eq!(locate(&source), Some(newer));
            // Without the newer build's root, the older record is found.
            source.cut(first.root_slot(), 8);
            assert_eq!(locate(&source), Some(older));
            let bravo = read_hero(&source, &older).expect("the second character");
            assert_eq!((bravo.uid, bravo.name.as_str()), (1_000_202, "Bravo"));
        }
    }

    #[test]
    fn one_wrong_self_pointer_is_no_record() {
        for build in table() {
            let world = alpha(build);
            let source = world.source();
            let base = world.record;
            let here = Located { build, base };
            assert_eq!(locate(&source), Some(here), "build {}", build.name);
            assert!(still_there(&source, &here));
            assert!(same_hero(&source, &here, &alpha_read()));
            for offset in build.self_ptrs {
                let at = base + u64::from(*offset);
                let wrong = [
                    0,
                    1,
                    base + 1,
                    base + 16,
                    base - 16,
                    base ^ (1 << 63),
                    world.holder,
                    at,
                    u64::MAX,
                ];
                for value in wrong {
                    let changed = with_address(&source, at, value);
                    let what = format!("build {} at {offset:#x}: {value:#x}", build.name);
                    assert_eq!(locate(&changed), None, "{what}");
                    assert!(!still_there(&changed, &here), "{what}");
                    assert!(!same_hero(&changed, &here, &alpha_read()), "{what}");
                }
                // Every byte of the address counts.
                for byte in 0..8 {
                    let changed = with_bit_turned(&source, at + byte);
                    let what = format!("build {} at {offset:#x}, byte {byte}", build.name);
                    assert_eq!(locate(&changed), None, "{what}");
                    assert!(!still_there(&changed, &here), "{what}");
                    assert!(!same_hero(&changed, &here, &alpha_read()), "{what}");
                }
            }
        }
    }

    #[test]
    fn another_builds_tell_is_no_record() {
        for build in table() {
            let world = alpha(build);
            let source = world.source();
            let here = Located {
                build,
                base: world.record,
            };
            assert_eq!(locate(&source), Some(here), "build {}", build.name);
            let own = IMAGE_BASE + u64::from(build.tell);
            // What tells every other build, what tells an item, and numbers
            // that are near the right one in some way.
            let mut wrong: Vec<u64> = table()
                .iter()
                .filter(|other| other.name != build.name)
                .map(|other| IMAGE_BASE + u64::from(other.tell))
                .collect();
            assert_eq!(wrong.len(), table().len() - 1);
            wrong.extend(build.item.map(|item| IMAGE_BASE + u64::from(item.tell)));
            wrong.extend([
                0,
                u64::from(build.tell),
                IMAGE_BASE,
                own + 8,
                own - 8,
                own ^ (1 << 40),
                world.record,
                u64::MAX,
            ]);
            for value in wrong {
                let changed = with_address(&source, world.record, value);
                let what = format!("build {}: {value:#x}", build.name);
                assert_eq!(locate(&changed), None, "{what}");
                assert!(!still_there(&changed, &here), "{what}");
                assert!(!same_hero(&changed, &here, &alpha_read()), "{what}");
            }
            for byte in 0..8 {
                let changed = with_bit_turned(&source, world.record + byte);
                let what = format!("build {}, byte {byte}", build.name);
                assert_eq!(locate(&changed), None, "{what}");
                assert!(!still_there(&changed, &here), "{what}");
                assert!(!same_hero(&changed, &here, &alpha_read()), "{what}");
            }
        }
    }

    #[test]
    fn a_root_finds_only_its_builds_record() {
        // A whole record of one build, reached only through the root of
        // another: the record tells the wrong build for that root.
        for build in table() {
            let world = alpha(build);
            for other in table().iter().filter(|other| other.name != build.name) {
                let mut source = world.source();
                assert!(locate(&source).is_some());
                source.cut(world.root_slot(), 8);
                let root = IMAGE_BASE + u64::from(other.root);
                source.put(root, &world.holder.to_le_bytes());
                let what = format!("build {} by the root of {}", build.name, other.name);
                assert_eq!(locate(&source), None, "{what}");
                // With its own root back, it is found again.
                source.put(world.root_slot(), &world.holder.to_le_bytes());
                assert_eq!(locate(&source).map(|found| found.build), Some(build));
            }
        }
    }

    #[test]
    fn the_way_from_the_root_must_hold() {
        for build in table() {
            let whole = alpha(build);
            let (holder, record) = (whole.holder, whole.record);
            let found = |world: &World| locate(&world.source()).map(|found| found.base);
            assert_eq!(found(&whole), Some(record), "build {}", build.name);
            // The root's eight bytes must hold an address: not below the
            // first 64 KiB, and a multiple of eight.
            for (place, fine) in [
                (0x1_0000, true),
                (0xFFF8, false),
                (0x8000, false),
                (8, false),
                (holder + 8, true),
                (holder + 4, false),
                (holder + 2, false),
                (holder + 1, false),
                (holder + 12, false),
            ] {
                let mut world = alpha(build);
                world.holder = place;
                let said = fine.then_some(record);
                assert_eq!(found(&world), said, "build {}: {place:#x}", build.name);
            }
            // The record's address: not below the first 64 KiB, and a
            // multiple of 16.
            for (place, fine) in [
                (0x1_0000, true),
                (0xFFF0, false),
                (0x8000, false),
                (16, false),
                (record + 16, true),
                (record + 8, false),
                (record + 4, false),
                (record + 1, false),
                (record + 24, false),
            ] {
                let mut world = alpha(build);
                world.record = place;
                let said = fine.then_some(place);
                assert_eq!(found(&world), said, "build {}: {place:#x}", build.name);
            }
            // Next to the record's address lies the address 16 bytes below
            // it, and no other.
            let source = whole.source();
            let wrong = [
                0,
                record,
                record - 8,
                record - 32,
                record + 16,
                (record - 16) ^ (1 << 50),
                u64::MAX,
            ];
            for value in wrong {
                let changed = with_address(&source, holder + 8, value);
                assert_eq!(locate(&changed), None, "build {}: {value:#x}", build.name);
            }
            // A root that holds nothing.
            let changed = with_address(&source, whole.root_slot(), 0);
            assert_eq!(locate(&changed), None, "build {}", build.name);
        }
    }

    #[test]
    fn what_cannot_be_read_is_no_record() {
        for build in table() {
            let world = alpha(build);
            let source = world.source();
            let here = Located {
                build,
                base: world.record,
            };
            assert_eq!(locate(&source), Some(here), "build {}", build.name);
            // Every byte on the way, one at a time.
            let mut way: Vec<u64> = (0..8).map(|byte| world.root_slot() + byte).collect();
            way.extend((0..16).map(|byte| world.holder + byte));
            let mut check: Vec<u64> = (0..8).map(|byte| world.record + byte).collect();
            for offset in build.self_ptrs {
                check.extend((0..8).map(|byte| world.record + u64::from(*offset) + byte));
            }
            for at in &way {
                let changed = without_byte(&source, *at);
                assert_eq!(locate(&changed), None, "build {}: {at:#x}", build.name);
                // The way is not gone over again by the check of the record.
                assert!(still_there(&changed, &here));
                assert!(same_hero(&changed, &here, &alpha_read()));
            }
            for at in &check {
                let changed = without_byte(&source, *at);
                assert_eq!(locate(&changed), None, "build {}: {at:#x}", build.name);
                assert!(!still_there(&changed, &here));
                assert!(!same_hero(&changed, &here, &alpha_read()));
            }
            // Every byte of the four things read, one at a time. With each
            // field: whether the end of a look reads it again.
            assert_eq!(read_hero(&source, &here), Some(alpha_read()));
            let character = build.character;
            let fields = [
                (character.uid, true),
                (character.name, true),
                (character.level, false),
                (character.silver, false),
            ];
            for (field, again) in fields {
                for byte in 0..u64::from(field.size) {
                    let at = world.record + u64::from(field.offset) + byte;
                    let changed = without_byte(&source, at);
                    assert_eq!(read_hero(&changed, &here), None, "{at:#x}");
                    assert!(still_there(&changed, &here));
                    let same = same_hero(&changed, &here, &alpha_read());
                    assert_eq!(same, !again, "build {}: {at:#x}", build.name);
                }
            }
            // A record that is not there at all.
            let nowhere = Located {
                build,
                base: ELSEWHERE,
            };
            assert_eq!(read_hero(&source, &nowhere), None);
            assert!(!still_there(&source, &nowhere));
            assert!(!same_hero(&source, &nowhere, &alpha_read()));
        }
    }

    /// The name [`read_hero`] gives for a record whose name field holds
    /// `bytes` and then zero bytes. `None` when it gives no character.
    fn name_read(build: &Build, bytes: &[u8]) -> Option<String> {
        let mut world = alpha(build);
        world.name = bytes.to_vec();
        let source = world.source();
        let located = locate(&source).expect("a record is found without its name");
        let hero = read_hero(&source, &located)?;
        // Whatever the name, the other three are read as they lie there.
        assert_eq!(
            (hero.uid, hero.level, hero.silver),
            (1_000_101, 120, Some(54_321))
        );
        Some(hero.name)
    }

    #[test]
    fn a_name_ends_at_its_first_zero_byte() {
        for build in table() {
            assert_eq!(name_read(build, b"Alpha"), Some("Alpha".to_string()));
            assert_eq!(name_read(build, b"A"), Some("A".to_string()));
            assert_eq!(name_read(build, b"Alpha\0Bravo"), Some("Alpha".to_string()));
            // What lies after the end is not looked at.
            assert_eq!(
                name_read(build, b"Alpha\0\x07\xFF"),
                Some("Alpha".to_string())
            );
            assert_eq!(
                name_read(build, b"Al pha_9~!"),
                Some("Al pha_9~!".to_string())
            );
        }
    }

    #[test]
    fn the_longest_name_is_the_field_less_one() {
        for build in table() {
            assert_eq!(build.character.name.size, 32, "build {}", build.name);
            // 31 letters and the zero byte fill the field.
            assert_eq!(name_read(build, &[b'n'; 31]), Some("n".repeat(31)));
            assert_eq!(name_read(build, &[b'n'; 30]), Some("n".repeat(30)));
            // One letter more, and no zero byte says where the name ends.
            assert_eq!(name_read(build, &[b'n'; 32]), None);
            assert_eq!(name_read(build, &[b'n'; 33]), None);
            // The byte after the field is not the name's end: it is not
            // read at all.
            let mut world = alpha(build);
            world.name = vec![b'n'; 32];
            let mut source = world.source();
            let after = world.record + u64::from(build.character.name.offset) + 32;
            source.put(after, &[0]);
            let located = locate(&source).expect("a whole record");
            assert_eq!(read_hero(&source, &located), None, "build {}", build.name);
            assert!(source.asked().iter().all(|(addr, len)| {
                let end = addr + *len as u64;
                !(*addr <= after && after < end)
            }));
        }
    }

    #[test]
    fn an_empty_name_is_no_name() {
        for build in table() {
            assert_eq!(name_read(build, b"Alpha"), Some("Alpha".to_string()));
            assert_eq!(name_read(build, b""), None, "build {}", build.name);
            assert_eq!(name_read(build, b"\0Alpha"), None, "build {}", build.name);
        }
    }

    #[test]
    fn a_name_holds_plain_ascii_only() {
        let newest = &table()[0];
        // Every byte there is, as the second of three letters.
        let mut plain = 0;
        for byte in 0..=255u8 {
            let said = match byte {
                0 => Some("A".to_string()),
                0x20..=0x7E => Some(format!("A{}z", char::from(byte))),
                _ => None,
            };
            plain += usize::from(said.is_some());
            assert_eq!(name_read(newest, &[b'A', byte, b'z']), said, "{byte:#04x}");
        }
        assert_eq!(plain, 96);
        for build in table() {
            assert_eq!(name_read(build, b"Alpha"), Some("Alpha".to_string()));
            // A control byte: in the middle, first, last.
            assert_eq!(name_read(build, b"Al\x07pha"), None);
            assert_eq!(name_read(build, b"\x1FAlpha"), None);
            assert_eq!(name_read(build, b"Alpha\x7F"), None);
            assert_eq!(name_read(build, b"Alpha\n"), None);
            // Bytes that are not UTF-8, and bytes that are UTF-8 but not
            // plain ASCII.
            assert_eq!(name_read(build, &[b'A', 0xC3, 0x28]), None);
            assert_eq!(name_read(build, &[0xFF, 0xFE]), None);
            assert_eq!(name_read(build, &[b'A', 0x80]), None);
            assert_eq!(name_read(build, "Alph\u{e4}".as_bytes()), None);
            // In the last place of the longest name.
            let mut longest = vec![b'n'; 31];
            longest[30] = 0x80;
            assert_eq!(name_read(build, &longest), None);
        }
    }

    #[test]
    fn level_zero_is_read_as_zero() {
        for build in table() {
            let world = World::new(build).character(1_000_101, "Alpha", 0, 54_321);
            let source = world.source();
            let located = locate(&source).expect("a whole record");
            let said = Hero {
                level: 0,
                ..alpha_read()
            };
            assert_eq!(read_hero(&source, &located), Some(said));
        }
    }

    #[test]
    fn numbers_are_read_at_their_extremes() {
        // Every number of the table's character is four bytes long.
        let ends: [u64; 6] = [0, 1, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFE, 0xFFFF_FFFF];
        let mut read = 0;
        for build in table() {
            let character = build.character;
            for field in [character.uid, character.level, character.silver] {
                assert_eq!(field.size, 4, "build {}", build.name);
            }
            for uid in ends {
                for level in ends {
                    for silver in ends {
                        let world = World::new(build).character(uid, "Alpha", level, silver);
                        let source = world.source();
                        let located = locate(&source).expect("a whole record");
                        let said = Hero {
                            uid,
                            name: "Alpha".to_string(),
                            level,
                            silver: Some(silver),
                            map_id: None,
                        };
                        assert_eq!(read_hero(&source, &located), Some(said));
                        read += 1;
                    }
                }
            }
        }
        assert_eq!(read, 216 * table().len());
    }

    #[test]
    fn only_exact_ranges_are_read() {
        for (index, build) in table().iter().enumerate() {
            let world = alpha(build);
            let source = world.source();
            let base = world.record;
            let located = locate(&source).expect("a whole record");
            assert!(read_hero(&source, &located).is_some());
            assert!(still_there(&source, &located));
            assert!(same_hero(&source, &located, &alpha_read()));
            // First the roots of the newer builds, where nothing lies in
            // this client. Then this build's root and the two addresses it
            // leads to.
            let mut said: Vec<(u64, usize)> = table()[..index]
                .iter()
                .map(|newer| (IMAGE_BASE + u64::from(newer.root), 8))
                .collect();
            said.push((IMAGE_BASE + u64::from(build.root), 8));
            said.push((world.holder, 16));
            // The check of the record: what tells the build, then the
            // record's own address at each place.
            let mut check = vec![(base, 8)];
            for offset in build.self_ptrs {
                check.push((base + u64::from(*offset), 8));
            }
            said.extend(check.iter().copied());
            // The character: id, name, level, silver.
            let character = build.character;
            said.push((base + u64::from(character.uid.offset), 4));
            said.push((base + u64::from(character.name.offset), 32));
            said.push((base + u64::from(character.level.offset), 4));
            said.push((base + u64::from(character.silver.offset), 4));
            // The map: what tells its object, then the id.
            let object = IMAGE_BASE + u64::from(build.map.object);
            said.push((object, 8));
            said.push((object + u64::from(build.map.id.offset), 4));
            // The check again.
            said.extend(check.iter().copied());
            // The end of a look: the check once more, then the id and the
            // name again, and nothing else.
            said.extend(check);
            said.push((base + u64::from(character.uid.offset), 4));
            said.push((base + u64::from(character.name.offset), 32));
            assert_eq!(source.asked(), said, "build {}", build.name);
        }
    }

    #[test]
    fn one_look_at_the_character_costs_this() {
        // For each build, what two parts of a look cost in a client of that
        // build, each in reads, then bytes. First to find the record: the
        // root of every newer build is asked for first, and in this made-up
        // client nothing lies there. Then to end the look.
        let said = [
            ("1108", (5, 48), (5, 60)),
            ("1106", (6, 56), (5, 60)),
            ("1105", (7, 64), (5, 60)),
            ("1103", (8, 72), (5, 60)),
            ("1101", (9, 80), (5, 60)),
            ("1098", (10, 88), (5, 60)),
            ("1086", (12, 104), (6, 68)),
            ("1083", (13, 112), (6, 68)),
        ];
        assert_eq!(said.len(), table().len());
        let mut dearest_end = Cost::default();
        for ((name, find, end), build) in said.into_iter().zip(table()) {
            assert_eq!(name, build.name);
            let source = alpha(build).source();
            let located = locate(&source).expect("a whole record");
            let (reads, bytes) = find;
            assert_eq!(source.cost(), Cost { reads, bytes }, "build {name}");
            assert!(source.cost().within(LOCATE_MOST), "build {name}");
            // The id, the name, the level and the silver: 4 + 32 + 4 + 4.
            // Then the map: 8 + 4.
            source.count_anew();
            assert!(read_hero(&source, &located).is_some());
            let hero = Cost {
                reads: 6,
                bytes: 56,
            };
            assert_eq!(source.cost(), hero, "build {name}");
            assert!(source.cost().within(READ_HERO_MOST), "build {name}");
            // What tells the build, and each self pointer: 8 bytes each.
            source.count_anew();
            assert!(still_there(&source, &located));
            let pointers = build.self_ptrs.len();
            let check = Cost {
                reads: 1 + pointers,
                bytes: 8 + 8 * pointers,
            };
            assert_eq!(source.cost(), check, "build {name}");
            assert!(source.cost().within(STILL_THERE_MOST), "build {name}");
            // The end of a look: that check, then the id and the name
            // again, 4 + 32 bytes.
            source.count_anew();
            assert!(same_hero(&source, &located, &alpha_read()));
            let (reads, bytes) = end;
            assert_eq!(source.cost(), Cost { reads, bytes }, "build {name}");
            let again = Cost {
                reads: 2,
                bytes: 36,
            };
            assert_eq!(source.cost(), check.plus(again), "build {name}");
            assert!(source.cost().within(SAME_HERO_MOST), "build {name}");
            if dearest_end.within(source.cost()) {
                dearest_end = source.cost();
            }
        }
        // On some build the end of a look costs all its bound allows.
        assert_eq!(dearest_end, SAME_HERO_MOST);
    }

    #[test]
    fn the_bounds_add_up_from_the_table() {
        let mut locate_most = Cost::default();
        let mut hero_most = Cost::default();
        let mut check_most = Cost::default();
        let mut same_most = Cost::default();
        for build in table() {
            // The check of a record: what tells the build, and each self
            // pointer, eight bytes each.
            let pointers = build.self_ptrs.len();
            let check = Cost {
                reads: 1 + pointers,
                bytes: 8 + 8 * pointers,
            };
            check_most.reads = check_most.reads.max(check.reads);
            check_most.bytes = check_most.bytes.max(check.bytes);
            // To find a record: the root's eight bytes, the two addresses
            // it leads to, then the check.
            let way = Cost {
                reads: 2,
                bytes: 24,
            };
            locate_most = locate_most.plus(way).plus(check);
            // The character: one read for each of its four fields.
            let character = build.character;
            let fields = [
                character.uid,
                character.name,
                character.level,
                character.silver,
            ];
            let fields = fields.iter().map(|field| field.size as usize);
            // And two for the map: what tells its object, and the id.
            let hero = Cost {
                reads: fields.len() + 2,
                bytes: fields.sum::<usize>() + 8 + build.map.id.size as usize,
            };
            hero_most.reads = hero_most.reads.max(hero.reads);
            hero_most.bytes = hero_most.bytes.max(hero.bytes);
            // The end of a look: the check, then one read each for the id
            // and the name.
            let again = Cost {
                reads: 2,
                bytes: (character.uid.size + character.name.size) as usize,
            };
            let same = check.plus(again);
            same_most.reads = same_most.reads.max(same.reads);
            same_most.bytes = same_most.bytes.max(same.bytes);
        }
        assert_eq!(LOCATE_MOST, locate_most);
        assert_eq!(READ_HERO_MOST, hero_most);
        assert_eq!(STILL_THERE_MOST, check_most);
        assert_eq!(SAME_HERO_MOST, same_most);
    }

    #[test]
    fn the_worst_case_reaches_the_bound() {
        // Every build's root leads to a block that passes every check but
        // the last one.
        let mut source = FakeSource::new(IMAGE_BASE);
        let mut last_places = Vec::new();
        for (index, build) in table().iter().enumerate() {
            let start = ELSEWHERE + 0x1000_0000 * index as u64;
            let world = alpha(build).based_at(start);
            world.lay_into(&mut source);
            let last = build.self_ptrs[build.self_ptrs.len() - 1];
            let at = world.record + u64::from(last);
            source.put(at, &[0; 8]);
            last_places.push((at, world.record));
        }
        assert_eq!(locate(&source), None);
        assert_eq!(source.cost(), LOCATE_MOST);
        // The oldest build's record made whole: found, at the same cost.
        let (at, record) = last_places[last_places.len() - 1];
        let whole = with_address(&source, at, record);
        let oldest = &table()[table().len() - 1];
        let said = Located {
            build: oldest,
            base: record,
        };
        assert_eq!(locate(&whole), Some(said));
        assert_eq!(whole.cost(), LOCATE_MOST);
    }

    #[test]
    fn still_there_notices_a_changed_record() {
        for build in table() {
            let world = alpha(build);
            let source = world.source();
            let base = world.record;
            let located = locate(&source).expect("a whole record");
            let first = alpha_read();
            assert!(still_there(&source, &located), "build {}", build.name);
            assert!(same_hero(&source, &located, &first), "build {}", build.name);
            // The game writes other things into the record all the time.
            let level = base + u64::from(build.character.level.offset);
            let mut busy = source.clone();
            busy.put(level, &[121, 0, 0, 0]);
            assert!(still_there(&busy, &located), "build {}", build.name);
            assert!(same_hero(&busy, &located, &first), "build {}", build.name);
            // The record's memory now holds something else.
            let mut reused = source.clone();
            reused.put(base, &[0; 16]);
            assert!(!still_there(&reused, &located), "build {}", build.name);
            assert!(
                !same_hero(&reused, &located, &first),
                "build {}",
                build.name
            );
            // It holds a record of another build.
            let other = table().iter().find(|other| other.name != build.name);
            let other = other.expect("the table has two builds");
            let mut swapped = source.clone();
            World::new(other).lay_into(&mut swapped);
            assert!(!still_there(&swapped, &located), "build {}", build.name);
            assert!(
                !same_hero(&swapped, &located, &first),
                "build {}",
                build.name
            );
            // It can no longer be read.
            let mut gone = source.clone();
            gone.cut(base, 0x4000);
            assert!(!still_there(&gone, &located), "build {}", build.name);
            assert!(!same_hero(&gone, &located, &first), "build {}", build.name);
            // It was moved: the root leads to a new one, the old one is
            // wiped.
            let moved = alpha(build).based_at(ELSEWHERE);
            let mut after = source.clone();
            moved.lay_into(&mut after);
            after.put(base, &[0xDD; 0x40]);
            assert!(!still_there(&after, &located), "build {}", build.name);
            assert!(!same_hero(&after, &located, &first), "build {}", build.name);
            let again = locate(&after).expect("the record at its new place");
            assert_eq!(again.base, moved.record);
            assert!(still_there(&after, &again));
            assert!(same_hero(&after, &again, &first));
        }
    }

    #[test]
    fn a_switch_in_place_is_noticed() {
        // The game may keep the same record for the next character. Then
        // the record is still there, and only its id and its name show the
        // change.
        for build in table() {
            let mut source = alpha(build).source();
            let located = locate(&source).expect("a whole record");
            let first = read_hero(&source, &located).expect("the first character");
            assert_eq!(first, alpha_read());
            assert!(same_hero(&source, &located, &first), "build {}", build.name);
            bravo(build).lay_into(&mut source);
            // The check of the record alone cannot tell the two apart.
            assert!(still_there(&source, &located), "build {}", build.name);
            assert!(
                !same_hero(&source, &located, &first),
                "build {}",
                build.name
            );
            let second = read_hero(&source, &located).expect("the second character");
            assert_eq!(second, bravo_read());
            assert!(
                same_hero(&source, &located, &second),
                "build {}",
                build.name
            );
            // And back to the first. That the record held another character
            // in between is the one thing the end of a look cannot see.
            alpha(build).lay_into(&mut source);
            assert!(still_there(&source, &located), "build {}", build.name);
            assert!(same_hero(&source, &located, &first), "build {}", build.name);
            assert!(
                !same_hero(&source, &located, &second),
                "build {}",
                build.name
            );
        }
    }

    /// A client whose memory changes while it is read: the first `before`
    /// reads are answered from one client, every later read from another.
    struct Switching<'a> {
        first: &'a FakeSource,
        then: &'a FakeSource,
        before: usize,
        asked: Cell<usize>,
    }

    impl Source for Switching<'_> {
        fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
            let index = self.asked.get();
            self.asked.set(index + 1);
            if index < self.before {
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
    fn a_switch_at_any_read_is_noticed() {
        for build in table() {
            // Alpha's client, and the same client after the player changed
            // to Bravo: the record lies where it lay.
            let (first, then) = (alpha(build).source(), bravo(build).source());
            let found = locate(&first).expect("a whole record");
            // This many reads find the record. With the next one a look
            // starts to read the character.
            let finding = first.cost().reads;
            // One look, with the change before its read number `before`.
            // Where a real look reads the bag and the worn pieces, this one
            // reads the character a second time. It ends with both checks.
            let look = |before: usize| {
                let source = Switching {
                    first: &first,
                    then: &then,
                    before,
                    asked: Cell::new(0),
                };
                let located = locate(&source).expect("the record is the same in both");
                assert_eq!(located, found);
                let hero = read_hero(&source, &located).expect("a character");
                let later = read_hero(&source, &located).expect("a character");
                let there = still_there(&source, &located);
                let same = same_hero(&source, &located, &hero);
                (hero, later, there, same, source.asked.get())
            };
            // Without a change, the look reads Alpha and is kept.
            let (hero, later, there, same, reads) = look(usize::MAX);
            assert_eq!((&hero, &later), (&alpha_read(), &alpha_read()));
            assert!(there && same, "build {}", build.name);
            // The change before each read of the look in turn, and after
            // the last one.
            let mut mixed = 0;
            for before in 0..=reads {
                let (hero, later, there, same, _) = look(before);
                let what = format!("build {}, a change before read {before}", build.name);
                // The record itself is the same all along, so its check
                // alone keeps every one of these looks.
                assert!(there, "{what}");
                // A look is kept when it read Bravo from its first read of
                // the character on, or Alpha up to its last read.
                assert_eq!(same, before <= finding || before == reads, "{what}");
                let whole = hero == later && (hero == alpha_read() || hero == bravo_read());
                if same {
                    assert!(whole, "{what}: {hero:?}, then {later:?}");
                }
                mixed += usize::from(!whole);
            }
            // The character is read twice, four reads each, and two for the
            // map, which is the same for both. A change after the first of
            // these reads and before the last of the second character's
            // makes a mix. None of those looks was kept.
            assert_eq!(mixed, 9, "build {}", build.name);
        }
    }

    #[test]
    fn a_failed_check_reads_no_field() {
        // The end of a look checks the record first. Where that check
        // fails, the block is not the record, and neither the id nor the
        // name is read from it.
        for build in table() {
            let world = alpha(build);
            let source = world.source();
            let located = locate(&source).expect("a whole record");
            let base = world.record;
            // The parts of the check in the order they are read: what tells
            // the build, then each self pointer.
            let mut parts = vec![base];
            for offset in build.self_ptrs {
                parts.push(base + u64::from(*offset));
            }
            for (index, at) in parts.iter().enumerate() {
                let what = format!("build {}, part {index}", build.name);
                // With this part wrong, the check stops at it.
                let said: Vec<(u64, usize)> = parts[..=index].iter().map(|at| (*at, 8)).collect();
                let changed = with_bit_turned(&source, *at);
                assert!(!same_hero(&changed, &located, &alpha_read()), "{what}");
                assert_eq!(changed.asked(), said, "{what}");
                // The same when this part cannot be read.
                let changed = without_byte(&source, *at);
                assert!(!same_hero(&changed, &located, &alpha_read()), "{what}");
                assert_eq!(changed.asked(), said, "{what}");
            }
            // With every part right, the id and the name follow.
            source.count_anew();
            assert!(same_hero(&source, &located, &alpha_read()));
            assert_eq!(source.asked().len(), parts.len() + 2);
        }
    }

    #[test]
    fn the_same_hero_is_its_id_and_its_name() {
        for build in table() {
            let world = alpha(build);
            let source = world.source();
            let located = locate(&source).expect("a whole record");
            let first = read_hero(&source, &located).expect("the first character");
            let same = |source: &FakeSource, hero: &Hero| same_hero(source, &located, hero);
            assert!(same(&source, &first), "build {}", build.name);
            // The level and the silver of the first read do not count.
            let other = Hero {
                level: 0,
                silver: None,
                ..first.clone()
            };
            assert!(same(&source, &other), "build {}", build.name);
            // Another id under the same name. A number too large for the
            // id's four bytes is not cut to fit them.
            let ids = [
                0,
                1,
                1_000_100,
                1_000_102,
                1_000_101 ^ (1 << 31),
                0xFFFF_FFFF,
                1_000_101 | (1 << 32),
                u64::MAX,
            ];
            for uid in ids {
                let other = Hero {
                    uid,
                    ..first.clone()
                };
                assert!(!same(&source, &other), "build {}: id {uid}", build.name);
            }
            // Another name under the same id.
            let names = [
                "Bravo",
                "Alph",
                "Alphaa",
                "alpha",
                "Alpha ",
                " Alpha",
                "",
                "Alpha\0",
                "Alpha\0Bravo",
                "Alph\u{e4}",
            ];
            for name in names {
                let other = Hero {
                    name: name.to_string(),
                    ..first.clone()
                };
                let what = format!("build {}: name {name:?}", build.name);
                assert!(!same(&source, &other), "{what}");
            }
            // In the record, every byte of the id counts, and every byte of
            // the name up to and with the zero byte that ends it.
            let uid_at = world.record + u64::from(build.character.uid.offset);
            for byte in 0..4 {
                let changed = with_bit_turned(&source, uid_at + byte);
                assert!(!same(&changed, &first), "build {}: {byte}", build.name);
            }
            let name_at = world.record + u64::from(build.character.name.offset);
            for byte in 0..=5 {
                let changed = with_bit_turned(&source, name_at + byte);
                assert!(!same(&changed, &first), "build {}: {byte}", build.name);
            }
            // What lies after the name's end is not looked at.
            for byte in 6..32 {
                let changed = with_bit_turned(&source, name_at + byte);
                assert!(same(&changed, &first), "build {}: {byte}", build.name);
            }
            // The longest name there is.
            let mut longest = alpha(build);
            longest.name = vec![b'n'; 31];
            let source = longest.source();
            let hero = read_hero(&source, &located).expect("the longest name");
            assert_eq!(hero.name, "n".repeat(31));
            assert!(same(&source, &hero), "build {}", build.name);
            let shorter = Hero {
                name: "n".repeat(30),
                ..hero.clone()
            };
            assert!(!same(&source, &shorter), "build {}", build.name);
            // A field with no zero byte holds no name. Nobody is the same
            // as the character of such a record.
            let mut endless = alpha(build);
            endless.name = vec![b'n'; 32];
            let source = endless.source();
            for len in [31, 32, 33] {
                let other = Hero {
                    name: "n".repeat(len),
                    ..first.clone()
                };
                assert!(!same(&source, &other), "build {}: {len}", build.name);
            }
            // The same for an empty field, and for one with a control byte.
            let mut nameless = alpha(build);
            nameless.name = Vec::new();
            let other = Hero {
                name: String::new(),
                ..first.clone()
            };
            assert!(!same(&nameless.source(), &other), "build {}", build.name);
            let mut odd = alpha(build);
            odd.name = b"Al\x07pha".to_vec();
            let other = Hero {
                name: "Al\u{7}pha".to_string(),
                ..first.clone()
            };
            assert!(!same(&odd.source(), &other), "build {}", build.name);
        }
    }

    #[test]
    fn level_and_silver_may_change() {
        // A character's level and silver change while they play. They are
        // still the same character. Whether a level of 0 is believed is not
        // decided here.
        let most = u64::from(u32::MAX);
        for build in table() {
            let mut source = alpha(build).source();
            let located = locate(&source).expect("a whole record");
            let first = read_hero(&source, &located).expect("the first character");
            for (level, silver) in [
                (121, 54_321),
                (120, 54_322),
                (0, 54_321),
                (120, 0),
                (0, 0),
                (most, most),
            ] {
                World::new(build)
                    .character(1_000_101, "Alpha", level, silver)
                    .lay_into(&mut source);
                let now = read_hero(&source, &located).expect("the same character");
                assert_ne!(now, first);
                assert_eq!((now.level, now.silver), (level, Some(silver)));
                let what = format!("build {}: level {level}, silver {silver}", build.name);
                assert!(same_hero(&source, &located, &first), "{what}");
            }
        }
    }

    #[test]
    fn a_guessed_place_is_never_read() {
        let newest = table()[0];
        let known = |source: &FakeSource, odd: Build, base: u64| {
            let located = Located {
                build: keep(odd),
                base,
            };
            read_hero(source, &located)
        };
        // Silver only guessed: the character is read without it, and no
        // read touches the place.
        let mut odd = newest;
        odd.character.silver.grade = Grade::Guess;
        let world = alpha(&odd);
        let source = world.source();
        let said = Hero {
            silver: None,
            ..alpha_read()
        };
        assert_eq!(known(&source, odd, world.record), Some(said.clone()));
        assert_eq!(
            source.cost(),
            Cost {
                reads: 5,
                bytes: 52
            }
        );
        // The end of a look does not need the silver either.
        let located = Located {
            build: keep(odd),
            base: world.record,
        };
        assert!(same_hero(&source, &located, &said));
        let silver = world.record + u64::from(odd.character.silver.offset);
        assert_eq!(source.asked().len(), 3 + 2 + 5);
        for (addr, len) in source.asked() {
            assert!(addr + len as u64 <= silver || silver + 4 <= addr);
        }
        // The same client, its silver graded as on the real build: read.
        source.count_anew();
        assert_eq!(known(&source, newest, world.record), Some(alpha_read()));
        assert_eq!(source.cost().reads, 6);
        // The id, the name or the level only guessed: no character, and
        // nothing is read at all. With no character to read, there is none
        // to be the same as.
        for which in 0..3 {
            let mut odd = newest;
            let field = match which {
                0 => &mut odd.character.uid,
                1 => &mut odd.character.name,
                _ => &mut odd.character.level,
            };
            field.grade = Grade::Guess;
            source.count_anew();
            assert_eq!(known(&source, odd, world.record), None, "field {which}");
            assert_eq!(source.cost(), Cost::default(), "field {which}");
            let located = Located {
                build: keep(odd),
                base: world.record,
            };
            assert!(still_there(&source, &located), "field {which}");
            source.count_anew();
            assert!(
                !same_hero(&source, &located, &alpha_read()),
                "field {which}"
            );
            assert_eq!(source.cost(), Cost::default(), "field {which}");
        }
    }

    #[test]
    fn no_self_pointers_no_record() {
        let newest = table()[0];
        let mut odd = newest;
        odd.self_ptrs = &[];
        let world = alpha(&odd);
        let source = world.source();
        let located = |build: Build| Located {
            build: keep(build),
            base: world.record,
        };
        // Nothing but what tells the build would be checked.
        assert!(!still_there(&source, &located(odd)));
        assert!(!same_hero(&source, &located(odd), &alpha_read()));
        // With one self pointer, and that one laid, it is a record.
        odd.self_ptrs = &[0x08];
        let source = alpha(&odd).source();
        assert!(still_there(&source, &located(odd)));
        assert!(same_hero(&source, &located(odd), &alpha_read()));
        assert!(still_there(&alpha(&newest).source(), &located(newest)));
    }

    #[test]
    fn field_sizes_come_from_the_table() {
        // A made-up build: an id of eight bytes, a level of one, silver of
        // two, a name of sixteen.
        let mut odd = table()[0];
        odd.character.uid = Field {
            offset: 0x1000,
            size: 8,
            grade: Grade::Checked,
        };
        odd.character.level.size = 1;
        odd.character.silver.size = 2;
        odd.character.name.size = 16;
        let read = |build: Build, world: &World| {
            let source = world.source();
            let located = Located {
                build: keep(build),
                base: world.record,
            };
            let hero = read_hero(&source, &located);
            (hero, source.asked())
        };
        let world = World::new(&odd).character(u64::MAX, "Alpha", 255, 65_535);
        let (hero, asked) = read(odd, &world);
        let said = Hero {
            uid: u64::MAX,
            name: "Alpha".to_string(),
            level: 255,
            silver: Some(65_535),
            map_id: None,
        };
        assert_eq!(hero, Some(said.clone()));
        let lengths: Vec<usize> = asked.iter().map(|(_, len)| *len).collect();
        assert_eq!(lengths, vec![8, 16, 1, 2, 8, 4]);
        // The end of a look: the three addresses of the record's check,
        // then the id and the name at their sizes on this build.
        let again = |build: Build, world: &World, first: &Hero| {
            let source = world.source();
            let located = Located {
                build: keep(build),
                base: world.record,
            };
            let same = same_hero(&source, &located, first);
            let lengths: Vec<usize> = source.asked().iter().map(|(_, len)| *len).collect();
            (same, lengths)
        };
        assert_eq!(again(odd, &world, &said), (true, vec![8, 8, 8, 8, 16]));
        // All eight bytes of the id are compared.
        let near = Hero {
            uid: u64::MAX ^ (1 << 40),
            ..said.clone()
        };
        assert_eq!(again(odd, &world, &near), (false, vec![8, 8, 8, 8]));
        // An id of a size that no number has cannot be the same as any.
        for size in [0, 3, 5, 16] {
            let mut odder = odd;
            odder.character.uid.size = size;
            assert!(!again(odder, &world, &said).0, "an id of {size} bytes");
        }
        // A name's field of no bytes holds no name.
        let mut odder = odd;
        odder.character.name.size = 0;
        assert!(!again(odder, &world, &said).0);
        // The longest name is one short of this field too.
        let mut world = World::new(&odd);
        world.name = vec![b'n'; 15];
        assert_eq!(
            read(odd, &world).0.map(|hero| hero.name),
            Some("n".repeat(15))
        );
        world.name = vec![b'n'; 16];
        assert_eq!(read(odd, &world).0, None);
        // A size that no number has.
        let world = World::new(&odd);
        assert!(read(odd, &world).0.is_some());
        for size in [0, 3, 5, 6, 7, 9, 16, 32] {
            let mut odder = odd;
            odder.character.level.size = size;
            assert_eq!(read(odder, &world).0, None, "a level of {size} bytes");
        }
        // A name's field of no bytes holds no name.
        let mut odder = odd;
        odder.character.name.size = 0;
        assert_eq!(read(odder, &world).0, None);
    }

    #[test]
    fn the_image_may_start_anywhere() {
        for build in table() {
            let mut world = alpha(build);
            world.image_base = 0x7FF6_1234_0000;
            let source = world.source();
            let said = Located {
                build,
                base: world.record,
            };
            assert_eq!(locate(&source), Some(said), "build {}", build.name);
            assert!(still_there(&source, &said));
            assert!(same_hero(&source, &said, &alpha_read()));
            // The same memory behind a source that says the image starts
            // elsewhere: nothing is found there.
            let mut moved = FakeSource::new(IMAGE_BASE);
            world.lay_into(&mut moved);
            assert_eq!(locate(&moved), None, "build {}", build.name);
            // Not even with a root where that source's image has it: the
            // record tells no build of an image that starts there.
            let root = IMAGE_BASE + u64::from(build.root);
            moved.put(root, &world.holder.to_le_bytes());
            assert_eq!(locate(&moved), None, "build {}", build.name);
            assert!(!still_there(&moved, &said));
            assert!(!same_hero(&moved, &said, &alpha_read()));
        }
    }

    #[test]
    fn addresses_near_the_top_do_not_wrap() {
        let newest = &table()[0];
        // An image so high that its root would end past the end of memory.
        // Where the root's address wraps, the made-up client lays the root
        // at the low address it wraps to. No reader may follow it there.
        let highest = u64::MAX - u64::from(newest.root);
        for image in [u64::MAX, u64::MAX - 7, highest + 1, highest - 6] {
            let mut world = alpha(newest);
            world.image_base = image;
            assert_eq!(locate(&world.source()), None, "{image:#x}");
        }
        // The highest image whose root can still be read.
        let mut world = alpha(newest);
        world.image_base = highest - 8;
        assert!(locate(&world.source()).is_some());
        // What tells a build would lie past the end of memory.
        let mut odd = *newest;
        odd.tell = 0xFFFF_FFF0;
        let mut world = alpha(&odd);
        world.image_base = u64::MAX - 0x1000;
        let located = Located {
            build: keep(odd),
            base: world.record,
        };
        assert!(!still_there(&world.source(), &located));
        assert!(!same_hero(&world.source(), &located, &alpha_read()));
        world.image_base = IMAGE_BASE;
        assert!(still_there(&world.source(), &located));
        assert!(same_hero(&world.source(), &located, &alpha_read()));
        // A record so high that its fields would lie past the end.
        let top = Located {
            build: newest,
            base: u64::MAX - 15,
        };
        let mut source = alpha(newest).source();
        let tell = IMAGE_BASE + u64::from(newest.tell);
        source.put(top.base, &tell.to_le_bytes());
        assert_eq!(source.read(top.base, 8), Some(tell.to_le_bytes().to_vec()));
        assert_eq!(read_hero(&source, &top), None);
        assert!(!still_there(&source, &top));
        assert!(!same_hero(&source, &top, &alpha_read()));
        // A way that leads there.
        let world = alpha(newest);
        let mut source = world.source();
        source.put(world.holder, &top.base.to_le_bytes());
        source.put(world.holder + 8, &(top.base - 16).to_le_bytes());
        source.put(top.base, &tell.to_le_bytes());
        assert_eq!(locate(&source), None);
    }

    /// A client of `build` whose record has only its first `fits` bytes
    /// below the end of memory. The rest lies from address 0 on, where the
    /// record would go on if addresses wrapped around. With the source comes
    /// the record's address.
    fn at_the_end(build: &Build, fits: usize) -> (FakeSource, u64) {
        let mut world = alpha(build);
        world.record = 0u64.wrapping_sub(fits as u64);
        let blocks = world.blocks();
        let (_, record) = blocks
            .iter()
            .find(|(addr, _)| *addr == world.record)
            .expect("the record is one of the blocks");
        assert!(record.len() > fits, "build {}", build.name);
        let mut source = world.source();
        source.put(0, &record[fits..]);
        (source, world.record)
    }

    #[test]
    fn a_record_does_not_go_on_at_zero() {
        for build in table() {
            // The record's first 256 bytes lie right below the end.
            let (source, base) = at_the_end(build, 0x100);
            let here = Located { build, base };
            // They can be read. Among them are what tells the build,
            // and the record's own address in its second eight bytes.
            let tell = IMAGE_BASE + u64::from(build.tell);
            assert_eq!(word(&source, base), Some(tell), "build {}", build.name);
            assert_eq!(word(&source, base + 8), Some(base), "build {}", build.name);
            // The rest is past the end, and nothing is made of it.
            assert!(!still_there(&source, &here), "build {}", build.name);
            assert_eq!(read_hero(&source, &here), None, "build {}", build.name);
            assert_eq!(locate(&source), None, "build {}", build.name);
            let same = same_hero(&source, &here, &alpha_read());
            assert!(!same, "build {}", build.name);
        }
        // The same for each of the character's four fields alone. A made-up
        // build keeps that one field at the end of the 8 KiB that are looked
        // at, less the 32 bytes of a name.
        let newest = table()[0];
        for which in 0..4 {
            let mut odd = newest;
            let field = match which {
                0 => &mut odd.character.uid,
                1 => &mut odd.character.name,
                2 => &mut odd.character.level,
                _ => &mut odd.character.silver,
            };
            field.offset = 0x1FE0;
            let build = keep(odd);
            // At an everyday address the character is read.
            let world = alpha(build);
            let located = Located {
                build,
                base: world.record,
            };
            let hero = read_hero(&world.source(), &located);
            assert_eq!(hero, Some(alpha_read()), "field {which}");
            // With the record below the end up to there, only that field is
            // past it.
            let (source, base) = at_the_end(build, 0x1FE0);
            let here = Located { build, base };
            assert!(still_there(&source, &here), "field {which}");
            assert_eq!(read_hero(&source, &here), None, "field {which}");
            // The end of a look reads the id and the name again, and not
            // the level or the silver.
            let same = same_hero(&source, &here, &alpha_read());
            assert_eq!(same, which >= 2, "field {which}");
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
        for build in table() {
            let mut world = alpha(build);
            let inner = world.source();
            let here = Located {
                build,
                base: world.record,
            };
            // A read is of 8 bytes (an address), of 16 (two addresses), of
            // 4 (a number) or of 32 (the name). For each: what still works
            // when the answers to such reads are one byte short. The last
            // of the four is the end of a look.
            for (len, found, there, read, same) in [
                (8, false, false, true, false),
                (16, false, true, true, true),
                (4, true, true, false, false),
                (32, true, true, false, false),
            ] {
                let what = format!("build {}, reads of {len}", build.name);
                let short = Miscounting {
                    inner: &inner,
                    len,
                    longer: false,
                };
                assert_eq!(locate(&short), found.then_some(here), "{what}");
                assert_eq!(still_there(&short, &here), there, "{what}");
                assert_eq!(read_hero(&short, &here), read.then(alpha_read), "{what}");
                assert_eq!(same_hero(&short, &here, &alpha_read()), same, "{what}");
                // One byte too many: only the bytes asked for count.
                let long = Miscounting {
                    inner: &inner,
                    len,
                    longer: true,
                };
                assert_eq!(locate(&long), Some(here), "{what}");
                assert!(still_there(&long, &here), "{what}");
                assert_eq!(read_hero(&long, &here), Some(alpha_read()), "{what}");
                assert!(same_hero(&long, &here, &alpha_read()), "{what}");
            }
            // A zero byte after the name's field does not end the name.
            world.name = vec![b'n'; 32];
            let inner = world.source();
            let long = Miscounting {
                inner: &inner,
                len: 32,
                longer: true,
            };
            assert_eq!(read_hero(&long, &here), None, "build {}", build.name);
            let endless = Hero {
                name: "n".repeat(32),
                ..alpha_read()
            };
            assert!(!same_hero(&long, &here, &endless), "build {}", build.name);
            world.name = vec![b'n'; 31];
            let inner = world.source();
            let long = Miscounting {
                inner: &inner,
                len: 32,
                longer: true,
            };
            let hero = read_hero(&long, &here).expect("the longest name");
            assert_eq!(hero.name, "n".repeat(31), "build {}", build.name);
            assert!(same_hero(&long, &here, &hero), "build {}", build.name);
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

    /// An address of a kind that a pointer gone wrong may hold: nothing,
    /// the top of memory, anything, nowhere, or a place in or near a world.
    fn arbitrary_address(arbitrary: &mut Arbitrary, worlds: &[World]) -> u64 {
        let world = &worlds[arbitrary.below(worlds.len() as u64) as usize];
        match arbitrary.below(12) {
            0 => 0,
            1 => u64::MAX - arbitrary.below(64),
            2 => arbitrary.next(),
            3 => arbitrary.below(0x2_0000),
            4 => world.record,
            5 => world.record.wrapping_add(8 * arbitrary.below(0x200)),
            6 => world.holder,
            7 => world.root_slot(),
            8 => 0x0000_7000_0000_0000 + 16 * arbitrary.below(0x1000),
            9 => world.record.wrapping_sub(16),
            10 => world.image_base.wrapping_add(u64::from(world.build.tell)),
            _ => world.record ^ (1 << arbitrary.below(64)),
        }
    }

    /// A name of some kind: plain, too long, empty, or any bytes.
    fn arbitrary_name(arbitrary: &mut Arbitrary) -> Vec<u8> {
        let plain = |arbitrary: &mut Arbitrary, len: u64| -> Vec<u8> {
            (0..len).map(|_| 0x20 + arbitrary.below(95) as u8).collect()
        };
        match arbitrary.below(10) {
            0 => Vec::new(),
            1 => {
                let len = 32 + arbitrary.below(9);
                plain(arbitrary, len)
            }
            2 | 3 => {
                let len = arbitrary.below(41);
                arbitrary.bytes(len)
            }
            _ => {
                let len = 1 + arbitrary.below(31);
                plain(arbitrary, len)
            }
        }
    }

    /// A made-up client of some kind: one valid world or several, most of
    /// them with a few changes: bytes replaced, addresses that lead nowhere
    /// or back into a record, stretches that cannot be read.
    fn arbitrary_image(arbitrary: &mut Arbitrary) -> (FakeSource, Vec<World>) {
        let table = table();
        let image = match arbitrary.below(10) {
            0 => arbitrary.next(),
            1 => u64::MAX - arbitrary.below(0x200_0000),
            _ => IMAGE_BASE,
        };
        let count = match arbitrary.below(10) {
            0 => table.len(),
            1 | 2 => 2 + arbitrary.below(2) as usize,
            _ => 1,
        };
        let mut source = FakeSource::new(image);
        let mut worlds = Vec::new();
        for index in 0..count {
            let build = if count == table.len() {
                &table[index]
            } else {
                &table[arbitrary.below(table.len() as u64) as usize]
            };
            let start = 0x0000_0200_0000_0000 + 0x1_0000_0000 * index as u64;
            let mut world = World::new(build).based_at(start);
            world.image_base = image;
            world.uid = arbitrary.next();
            world.level = arbitrary.next() >> arbitrary.below(64);
            world.silver = arbitrary.next() >> arbitrary.below(64);
            world.name = arbitrary_name(arbitrary);
            for seed in 0..arbitrary.below(3) {
                world.bag.push(WorldItem {
                    uid: 70_000 + seed,
                    type_id: 80_000 + seed,
                    ..WorldItem::default()
                });
            }
            world.lay_into(&mut source);
            worlds.push(world);
        }
        for _ in 0..arbitrary.below(5) {
            let world = &worlds[arbitrary.below(worlds.len() as u64) as usize];
            let build = &world.build;
            match arbitrary.below(6) {
                // One byte, anywhere in what was laid.
                0 | 1 => {
                    let spans = source.spans();
                    if !spans.is_empty() {
                        let (addr, len) = arbitrary.pick(&spans);
                        let at = addr + arbitrary.below(len as u64);
                        source.put(at, &arbitrary.bytes(1));
                    }
                }
                // An address on the way to a record, or in it.
                2 | 3 => {
                    let mut places = vec![
                        world.root_slot(),
                        world.holder,
                        world.holder.wrapping_add(8),
                        world.record,
                        world.record.wrapping_add(8 * arbitrary.below(0x200)),
                    ];
                    for offset in build.self_ptrs {
                        places.push(world.record.wrapping_add(u64::from(*offset)));
                    }
                    let at = arbitrary.pick(&places);
                    let value = arbitrary_address(arbitrary, &worlds);
                    source.put(at, &value.to_le_bytes());
                }
                // A stretch that can no longer be read.
                4 => {
                    let spans = source.spans();
                    if !spans.is_empty() {
                        let (addr, len) = arbitrary.pick(&spans);
                        let at = addr + arbitrary.below(len as u64);
                        source.cut(at, 1 + arbitrary.below(64) as usize);
                    }
                }
                // One of the character's four fields, with any bytes.
                _ => {
                    let character = build.character;
                    let field = arbitrary.pick(&[
                        character.uid,
                        character.name,
                        character.level,
                        character.silver,
                    ]);
                    let at = world.record.wrapping_add(u64::from(field.offset));
                    source.put(at, &arbitrary.bytes(u64::from(field.size)));
                }
            }
        }
        source.count_anew();
        (source, worlds)
    }

    /// The eight-byte number a source holds at `addr`.
    fn word(source: &FakeSource, addr: u64) -> Option<u64> {
        let bytes: [u8; 8] = source.read(addr, 8)?.try_into().ok()?;
        Some(u64::from_le_bytes(bytes))
    }

    /// The same check as [`still_there`], in plain steps of its own.
    fn plain_check(source: &FakeSource, located: &Located) -> bool {
        let Located { build, base } = *located;
        let image = source.image_base();
        let Some(tell) = image.checked_add(u64::from(build.tell)) else {
            return false;
        };
        if build.self_ptrs.is_empty() || word(source, base) != Some(tell) {
            return false;
        }
        for offset in build.self_ptrs {
            let Some(at) = base.checked_add(u64::from(*offset)) else {
                return false;
            };
            if word(source, at) != Some(base) {
                return false;
            }
        }
        true
    }

    /// The same search as [`locate`], in plain steps of its own.
    fn plain_search(source: &FakeSource) -> Option<Located> {
        let image = source.image_base();
        for build in table() {
            let Some(root) = image.checked_add(u64::from(build.root)) else {
                continue;
            };
            let Some(holder) = word(source, root) else {
                continue;
            };
            if holder < 65_536 || holder & 7 != 0 {
                continue;
            }
            let Some(base) = word(source, holder) else {
                continue;
            };
            if base < 65_536 || base & 15 != 0 {
                continue;
            }
            let Some(next) = holder.checked_add(8) else {
                continue;
            };
            if word(source, next) != Some(base - 16) {
                continue;
            }
            let located = Located { build, base };
            if plain_check(source, &located) {
                return Some(located);
            }
        }
        None
    }

    /// The bytes of `field` in the record at `located`.
    fn plain_field(source: &FakeSource, located: &Located, field: Field) -> Option<Vec<u8>> {
        let at = located.base.checked_add(u64::from(field.offset))?;
        source.read(at, field.size as usize)
    }

    /// The number that four bytes hold, low byte first.
    fn plain_number(bytes: Vec<u8>) -> Option<u64> {
        let bytes: [u8; 4] = bytes.try_into().ok()?;
        Some(u64::from(u32::from_le_bytes(bytes)))
    }

    /// The id and the name that the record at `located` holds, for a build
    /// of the table, in plain steps of their own.
    fn plain_id_and_name(source: &FakeSource, located: &Located) -> Option<(u64, String)> {
        let character = located.build.character;
        let uid = plain_number(plain_field(source, located, character.uid)?)?;
        let mut name = String::new();
        let mut ended = false;
        for byte in plain_field(source, located, character.name)? {
            if byte == 0 {
                ended = true;
                break;
            }
            if byte != b' ' && !byte.is_ascii_graphic() {
                return None;
            }
            name.push(char::from(byte));
        }
        if !ended || name.is_empty() {
            return None;
        }
        Some((uid, name))
    }

    /// The same reading as [`read_hero`] for a build of the table, in plain
    /// steps of its own.
    fn plain_read(source: &FakeSource, located: &Located) -> Option<Hero> {
        let character = located.build.character;
        let (uid, name) = plain_id_and_name(source, located)?;
        let level = plain_number(plain_field(source, located, character.level)?)?;
        let silver = plain_number(plain_field(source, located, character.silver)?)?;
        Some(Hero {
            uid,
            name,
            level,
            silver: Some(silver),
            map_id: plain_map(source, &located.build.map),
        })
    }

    /// The map that is loaded, in plain steps of their own.
    fn plain_map(source: &FakeSource, map: &MapFields) -> Option<u32> {
        let object = source.image_base().checked_add(u64::from(map.object))?;
        let told =
            source.read(object, 8)? == (source.image_base() + u64::from(map.tell)).to_le_bytes();
        let id = plain_number(source.read(object + u64::from(map.id.offset), 4)?)?;
        (told && id != 0 && id <= 0x7FFF_FFFF).then_some(id as u32)
    }

    #[test]
    fn the_map_is_read_from_its_object() {
        for build in table() {
            let mut world = alpha(build);
            let map = |world: &World, change: &dyn Fn(&mut FakeSource)| {
                let mut source = world.source();
                change(&mut source);
                let located = locate(&source).unwrap();
                read_hero(&source, &located).expect("a character").map_id
            };
            assert_eq!(map(&world, &|_| {}), None, "no map is loaded");
            world.map_id = 1002;
            assert_eq!(map(&world, &|_| {}), Some(1002), "build {}", build.name);
            world.map_id = 0x7FFF_FFFF;
            assert_eq!(map(&world, &|_| {}), Some(0x7FFF_FFFF));
            world.map_id = 0x8000_0000;
            assert_eq!(map(&world, &|_| {}), None);
            // Another thing lies where the object should be, or nothing.
            world.map_id = 1002;
            let object = IMAGE_BASE + u64::from(build.map.object);
            assert_eq!(map(&world, &|source| source.put(object, &[1])), None);
            assert_eq!(map(&world, &|source| source.cut(object, 8)), None);
            let id = object + u64::from(build.map.id.offset);
            assert_eq!(map(&world, &|source| source.cut(id, 1)), None);
        }
    }

    #[test]
    fn the_limits_of_a_character() {
        let hero = |uid, level| Hero {
            uid,
            level,
            ..alpha_read()
        };
        assert!(hero(1_000_000, 0).possible());
        assert!(!hero(999_999, 0).possible());
        assert!(hero(1_000_000, 255).possible());
        assert!(!hero(1_000_000, 256).possible());
    }

    #[test]
    fn no_name_is_longer_than_31() {
        // A made-up build with room for 40 characters.
        let mut odd = table()[0];
        odd.character.name.size = 40;
        let build = keep(odd);
        for (len, read) in [(31, true), (32, false), (39, false)] {
            let mut world = World::new(build);
            world.name = vec![b'n'; len];
            let base = world.record;
            let hero = read_hero(&world.source(), &Located { build, base });
            assert_eq!(hero.is_some(), read, "{len}");
        }
    }

    #[test]
    fn nothing_is_read_past_the_span() {
        // The last place in the first 0x2000 bytes, and one byte further.
        for (offset, read) in [(0x1FFC, true), (0x1FFD, false), (u32::MAX, false)] {
            let mut odd = table()[0];
            odd.character.level.offset = offset;
            let build = keep(odd);
            let mut world = World::new(build);
            world.build.character.level.offset = offset.min(0x3000);
            let base = world.record;
            let source = world.source();
            let hero = read_hero(&source, &Located { build, base });
            assert_eq!(hero.is_some(), read, "{offset:#x}");
            let inside =
                |(addr, len): &(u64, usize)| *addr < base || addr + *len as u64 <= base + 0x2000;
            assert!(source.asked().iter().all(inside), "{offset:#x}");
        }
        // The same for the places where the record holds its own address.
        for (offset, there) in [(0x1FF8, true), (0x2000, false)] {
            let mut odd = table()[0];
            odd.self_ptrs = Box::leak(vec![0x08, offset].into_boxed_slice());
            let build = keep(odd);
            let world = World::new(build);
            let base = world.record;
            assert_eq!(
                still_there(&world.source(), &Located { build, base }),
                there
            );
        }
    }

    /// What [`find`] makes of a client whose header is read first, and every
    /// range that was read for it.
    fn found(source: &FakeSource, way: Way) -> (Place, Vec<(u64, usize)>) {
        source.count_anew();
        let header = builds::image_header(source);
        (find(source, header, way), source.asked())
    }

    #[test]
    fn a_known_build_matches_in_three_things() {
        let newest = &table()[0];
        let world = alpha(newest);
        let base = world.record;
        let record = Place::Record(Located {
            build: newest,
            base,
        });
        assert_eq!(found(&world.source(), Way::Ordinary).0, record);
        // Another stamp or another size: nothing but the header is read.
        let (stamp, size) = newest.image.unwrap();
        for image in [(stamp ^ 1, size), (stamp, size + 0x1000), (0, 0)] {
            let mut other = world.clone();
            other.image = Some(image);
            let (place, asked) = found(&other.source(), Way::Ordinary);
            assert_eq!(place, Place::Unknown);
            assert_eq!(asked.len(), 4);
            assert!(asked.iter().all(|(addr, _)| *addr < IMAGE_BASE + 0x1000));
            // A stand-in is not asked for either.
            assert_eq!(found(&other.source(), Way::StandIn).0, record);
        }
        // Other first bytes: they are read, and nothing after them.
        let mut source = world.source();
        source.put(base, &[0x10]);
        let (place, asked) = found(&source, Way::Ordinary);
        assert_eq!(place, Place::Unknown);
        assert_eq!(asked.len(), 4 + 3);
        assert_eq!(asked.last(), Some(&(base, 8)));
        // In a stand-in too. While they are 0 the record is not set up yet.
        assert_eq!(found(&source, Way::StandIn).0, Place::Unknown);
        source.put(base, &[0; 8]);
        assert_eq!(found(&source, Way::StandIn).0, Place::NotYet(None));
    }

    #[test]
    fn the_map_object_must_match_too() {
        for build in table() {
            let world = alpha(build);
            let object = IMAGE_BASE + u64::from(build.map.object);
            let ways = [Way::Ordinary, Way::StandIn];
            for way in ways
                .into_iter()
                .filter(|way| build.image.is_some() || *way == Way::StandIn)
            {
                let place = |change: &dyn Fn(&mut FakeSource)| {
                    let mut source = world.source();
                    change(&mut source);
                    let (place, asked) = found(&source, way);
                    assert_eq!(asked.last(), Some(&(object, 8)));
                    assert!(source
                        .cost()
                        .within(FIND_MOST.plus(builds::IMAGE_HEADER_MOST)));
                    place
                };
                let other = place(&|source| source.put(object, &[0x11; 8]));
                assert_eq!(other, Place::Unknown, "build {}", build.name);
                // Not set up yet, or not to be read: nothing speaks against the build.
                let not_yet = Place::NotYet(Some(build));
                assert_eq!(place(&|source| source.put(object, &[0; 8])), not_yet);
                assert_eq!(place(&|source| source.cut(object, 1)), not_yet);
            }
        }
    }

    #[test]
    fn an_older_build_is_not_known() {
        for build in &table()[1..] {
            assert_eq!(build.image, None, "build {}", build.name);
            let world = alpha(build);
            let base = world.record;
            // Its header has other numbers than the table's one line.
            let mut other = world.clone();
            other.image = Some((0x1234_5678, 0x100_0000));
            assert_eq!(found(&other.source(), Way::Ordinary).0, Place::Unknown);
            // The header of the newest build does not make it known either.
            other.image = table()[0].image;
            let place = found(&other.source(), Way::Ordinary).0;
            assert_eq!(place, Place::NotYet(Some(&table()[0])));
            let located = Located { build, base };
            assert!(!builds::known(&located, table()[0].image, Way::Ordinary));
            assert!(!builds::known(&located, None, Way::Ordinary));
            let place = found(&world.source(), Way::StandIn).0;
            assert_eq!(place, Place::Record(located));
        }
    }

    #[test]
    fn a_known_build_may_have_no_record_yet() {
        let newest = &table()[0];
        let world = alpha(newest);
        let not_yet = Place::NotYet(Some(newest));
        for (at, bytes) in [
            (world.root_slot(), vec![0; 8]),
            (world.holder, vec![0; 16]),
            (world.record, vec![0; 8]),
            (world.record + 8, vec![0; 8]),
            (world.root_slot(), vec![1; 8]),
        ] {
            let mut source = world.source();
            source.put(at, &bytes);
            assert_eq!(found(&source, Way::Ordinary).0, not_yet, "{at:#x}");
        }
        // Without a header nothing can be told yet.
        let mut source = world.source();
        source.cut(IMAGE_BASE + 0x3C, 1);
        assert_eq!(found(&source, Way::Ordinary).0, Place::NotYet(None));
    }

    /// The same check as [`same_hero`] for a build of the table, in plain
    /// steps of its own: the record's check, the id, and then the name's
    /// field must start with the first name's letters and a zero byte.
    fn plain_same(source: &FakeSource, located: &Located, first: &Hero) -> bool {
        if !plain_check(source, located) {
            return false;
        }
        let character = located.build.character;
        let uid = plain_field(source, located, character.uid).and_then(plain_number);
        if uid != Some(first.uid) {
            return false;
        }
        let Some(held) = plain_field(source, located, character.name) else {
            return false;
        };
        let letters = first.name.as_bytes();
        let plain = letters
            .iter()
            .all(|byte| *byte == b' ' || byte.is_ascii_graphic());
        !letters.is_empty()
            && plain
            && held.len() > letters.len()
            && held[..letters.len()] == *letters
            && held[letters.len()] == 0
    }

    /// A character to ask [`same_hero`] about: the one `there`, one that
    /// differs from them in a small way, or any.
    fn arbitrary_first(arbitrary: &mut Arbitrary, there: Option<&Hero>) -> Hero {
        let any = Hero {
            uid: arbitrary.next() >> arbitrary.below(64),
            name: String::from_utf8_lossy(&arbitrary_name(arbitrary)).into_owned(),
            level: arbitrary.below(256),
            silver: Some(arbitrary.next()),
            map_id: None,
        };
        let Some(there) = there else { return any };
        let them = there.clone();
        match arbitrary.below(8) {
            0 => any,
            // Another id, by one bit or altogether.
            1 => Hero {
                uid: them.uid ^ (1 << arbitrary.below(32)),
                ..them
            },
            2 => Hero {
                uid: any.uid,
                ..them
            },
            // Another name: a letter more, a letter fewer, or any.
            3 => Hero {
                name: format!("{}x", them.name),
                ..them
            },
            4 => Hero {
                name: them.name.chars().skip(1).collect(),
                ..them
            },
            5 => Hero {
                name: any.name,
                ..them
            },
            // The same character at another level and with other silver.
            6 => Hero {
                level: any.level,
                silver: any.silver,
                ..them
            },
            _ => them,
        }
    }

    #[test]
    fn arbitrary_images_stay_within_the_bound() {
        let mut arbitrary = Arbitrary(0x243F_6A88_85A3_08D3);
        // The characters to end a look with come from a generator of their
        // own, so the images are the same with or without them.
        let mut firsts = Arbitrary(0x1319_8A2E_0370_7344);
        let (mut found, mut refused, mut read, mut unread) = (0, 0, 0, 0);
        let (mut kept, mut lost) = (0, 0);
        let (mut same, mut other) = (0, 0);
        // The end of a look at `located`, asked about `first`.
        let mut end = |source: &FakeSource, located: &Located, first: &Hero, round: i32| {
            source.count_anew();
            let said = same_hero(source, located, first);
            let (cost, asked) = (source.cost(), source.asked());
            assert!(cost.within(SAME_HERO_MOST), "image {round}: {cost:?}");
            assert_eq!(said, plain_same(source, located, first), "image {round}");
            // From a block that is not the record, neither the id nor the
            // name is read: every read was one of the check, of 8 bytes.
            if !plain_check(source, located) {
                assert!(asked.iter().all(|(_, len)| *len == 8), "image {round}");
                assert!(!said, "image {round}");
            }
            if said {
                same += 1;
            } else {
                other += 1;
            }
            said
        };
        for round in 0..5_000 {
            let (source, worlds) = arbitrary_image(&mut arbitrary);
            // What the plain steps make of this image.
            let plain = plain_search(&source);
            let plain_hero = plain.and_then(|located| plain_read(&source, &located));
            source.count_anew();
            let located = locate(&source);
            let cost = source.cost();
            assert!(cost.within(LOCATE_MOST), "image {round}: {cost:?}");
            assert_eq!(located, plain, "image {round}");
            if let Some(located) = located {
                found += 1;
                source.count_anew();
                let hero = read_hero(&source, &located);
                let cost = source.cost();
                assert!(cost.within(READ_HERO_MOST), "image {round}: {cost:?}");
                assert_eq!(hero, plain_hero, "image {round}");
                match hero {
                    Some(_) => read += 1,
                    None => unread += 1,
                }
                // Nothing changed since the record was found.
                source.count_anew();
                assert!(still_there(&source, &located), "image {round}");
                let cost = source.cost();
                assert!(cost.within(STILL_THERE_MOST), "image {round}: {cost:?}");
                // So the character just read is still the same one.
                if let Some(hero) = &hero {
                    assert!(end(&source, &located, hero, round), "image {round}");
                }
                // And others are who their id and name say.
                let there = plain_id_and_name(&source, &located).map(|(uid, name)| Hero {
                    uid,
                    name,
                    level: 0,
                    silver: None,
                    map_id: None,
                });
                for _ in 0..3 {
                    let first = arbitrary_first(&mut firsts, there.as_ref());
                    end(&source, &located, &first, round);
                }
            } else {
                refused += 1;
            }
            // The same two calls for a record that is said to lie at some
            // arbitrary place, of the first world's build or of any build.
            let first = worlds[0].build.name;
            let build = match arbitrary.below(2) {
                0 => table().iter().find(|build| build.name == first),
                _ => table().get(arbitrary.below(table().len() as u64) as usize),
            };
            let anywhere = Located {
                build: build.expect("a build of the table"),
                base: arbitrary_address(&mut arbitrary, &worlds),
            };
            let plain_hero = plain_read(&source, &anywhere);
            let plain_there = plain_check(&source, &anywhere);
            source.count_anew();
            let hero = read_hero(&source, &anywhere);
            let cost = source.cost();
            assert!(cost.within(READ_HERO_MOST), "image {round}: {cost:?}");
            assert_eq!(hero, plain_hero, "image {round}");
            source.count_anew();
            let there = still_there(&source, &anywhere);
            let cost = source.cost();
            assert!(cost.within(STILL_THERE_MOST), "image {round}: {cost:?}");
            assert_eq!(there, plain_there, "image {round}");
            if there {
                kept += 1;
            } else {
                lost += 1;
            }
            // The end of a look at that arbitrary place.
            let held = plain_id_and_name(&source, &anywhere).map(|(uid, name)| Hero {
                uid,
                name,
                level: 0,
                silver: None,
                map_id: None,
            });
            for _ in 0..2 {
                let first = arbitrary_first(&mut firsts, held.as_ref());
                let said = end(&source, &anywhere, &first, round);
                assert!(there || !said, "image {round}");
            }
        }
        // The images were of every kind.
        let kinds = (found, refused, read, unread, kept, lost, same, other);
        assert!(found > 1_000 && refused > 1_000, "{kinds:?}");
        assert!(read > 500 && unread > 100, "{kinds:?}");
        assert!(kept > 50 && lost > 1_000, "{kinds:?}");
        assert!(same > 500 && other > 1_000, "{kinds:?}");
    }
}
