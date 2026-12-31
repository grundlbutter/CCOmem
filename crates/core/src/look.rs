//! One whole look at a game client.
//!
//! [`look`] does everything the other files do, once and in order: it finds
//! the own character's record, reads the character, the bag and the worn
//! pieces, and at the end checks that the record still holds the same
//! character. The reader makes such a look every two seconds.
//!
//! **An unknown build.** Where no build of the table has its record in the
//! client, the look is not `known` and nothing is read from any record. That
//! alone does not say that the build is unknown: a client of a known build
//! has no record either until the game has set it up, and a read can fail.
//! Only where every build of the table was ruled out is the look `unknown`.
//! Say "unknown build" of such a look, and of no other.
//!
//! **A look that is not steady.** The game goes on while the look is made.
//! When the record was given up, or its player changed to another character,
//! what was read may be a mix of two characters. When an item came, went or
//! moved, for example from the bag to a worn place, it may have been seen
//! twice or not at all. Then `steady` is false: throw the whole look away.
//!
//! **What is missing.** The parts stand on their own. A bag that cannot be
//! read is `None` and the character and the worn pieces are still there.
//! Without a character nothing says whose the items are, so then neither the
//! bag nor the worn pieces are read.
//!
//! **What it costs.** One look asks a source for no more than [`LOOK_MOST`],
//! whatever the memory holds. Nothing here can panic.

use crate::hero::{read_hero, same_hero, search, still_there, Hero, Search};
use crate::hero::{LOCATE_MOST, READ_HERO_MOST, SAME_HERO_MOST};
use crate::items::{read_bag_and_way, read_worn_and_way, same_bag, same_worn, Item};
use crate::items::{READ_BAG_MOST, READ_WORN_MOST, SAME_PLACES_MOST};
use crate::json::Json;
use crate::source::{Cost, Source};

/// The most one [`look`] asks of a source, whatever the memory holds: 2072
/// reads and 8496 bytes.
pub const LOOK_MOST: Cost = LOCATE_MOST
    .plus(READ_HERO_MOST)
    .plus(READ_BAG_MOST)
    .plus(READ_WORN_MOST)
    .plus(SAME_PLACES_MOST)
    .plus(SAME_HERO_MOST);

/// What one look at a game client found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    /// The name of the client's build in the table. `None` when no build of
    /// the table has its record there.
    pub build: Option<&'static str>,
    /// Whether the client's build is one of the table, and its record was
    /// found.
    pub known: bool,
    /// Whether the client's build is certainly none of the table. When
    /// neither this nor `known` is true, it could not be told yet: see
    /// [`Search::NotYet`].
    pub unknown: bool,
    /// The own character. `None` when it could not be read.
    pub hero: Option<Hero>,
    /// The items in the bag that could be read, each with its `slot`. `None`
    /// when the bag as a whole could not be read.
    pub bag: Option<Vec<Item>>,
    /// The pieces worn, in the order of [`crate::builds::WORN_PLACES`].
    /// `None` when the eight places as a whole could not be read.
    pub worn: Option<[Option<Item>; 8]>,
    /// The places whose item is there and could not be read.
    pub unreadable: Unreadable,
    /// Whether the record held one and the same character from the first read
    /// to the last, and what led to the items of `bag` and `worn` stayed the
    /// same. If not, keep nothing of this look.
    pub steady: bool,
}

/// The places whose item could not be read. Nothing new is known of them:
/// whoever keeps the items keeps what they knew of each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unreadable {
    /// The slots of the bag, lowest first.
    pub bag: Vec<u64>,
    /// For each of the eight worn places, whether it is one of them.
    pub worn: [bool; 8],
}

impl Look {
    /// The look that found nothing.
    fn nothing() -> Look {
        Look {
            build: None,
            known: false,
            unknown: false,
            hero: None,
            bag: None,
            worn: None,
            unreadable: Unreadable::default(),
            steady: false,
        }
    }

    /// This look as JSON: `build`, `known`, `steady`, `character` (`uid`,
    /// `name`, `level` and `silver`), `worn` (the eight places) and `bag`
    /// (the items), in this order. What is not there is `null`. `known` is
    /// `null` while it could not be told, and `false` only for an unknown
    /// build.
    ///
    /// The unreadable places are not in it. An unreadable worn place is
    /// `null` like an empty one, and an unreadable slot is left out.
    pub fn to_json(&self) -> Json {
        let character = |hero: &Hero| {
            Json::object([
                ("uid", Json::Number(hero.uid)),
                ("name", Json::Text(hero.name.clone())),
                ("level", Json::Number(hero.level)),
                ("silver", hero.silver.map_or(Json::Null, Json::Number)),
            ])
        };
        let place = |piece: &Option<Item>| piece.as_ref().map_or(Json::Null, Item::to_json);
        let worn = |worn: &[Option<Item>; 8]| Json::Array(worn.iter().map(place).collect());
        let bag = |bag: &Vec<Item>| Json::Array(bag.iter().map(Item::to_json).collect());
        let known = match self.known || self.unknown {
            true => Json::Bool(self.known),
            false => Json::Null,
        };
        let build = |name: &str| Json::Text(name.to_string());
        Json::object([
            ("build", self.build.map_or(Json::Null, build)),
            ("known", known),
            ("steady", Json::Bool(self.steady)),
            (
                "character",
                self.hero.as_ref().map_or(Json::Null, character),
            ),
            ("worn", self.worn.as_ref().map_or(Json::Null, worn)),
            ("bag", self.bag.as_ref().map_or(Json::Null, bag)),
        ])
    }
}

/// Makes one whole look at a game client.
///
/// The build is looked up first. Where no record is found, `known` is false
/// and nothing else is read. Otherwise the character is read, then the bag,
/// then the worn pieces. The last reads check that what led to the items of
/// both is still the same, and that the record still holds the same character
/// ([`same_hero`]).
///
/// When the character cannot be read, neither the bag nor the worn pieces
/// are, and `steady` says only whether the record is still there.
pub fn look(source: &dyn Source) -> Look {
    let located = match search(source) {
        Search::Found(located) => located,
        nothing => {
            return Look {
                unknown: nothing == Search::Unknown,
                ..Look::nothing()
            }
        }
    };
    let build = Some(located.build.name);
    let Some(hero) = read_hero(source, &located) else {
        return Look {
            build,
            known: true,
            steady: still_there(source, &located),
            ..Look::nothing()
        };
    };
    let (bag, bag_way) = read_bag_and_way(source, &located).unzip();
    let (worn, held) = read_worn_and_way(source, &located).unzip();
    // The last reads of the look. The bag was read before the worn pieces, so
    // only now is it sure that both were as read at one and the same moment.
    let steady = bag_way.is_none_or(|way| same_bag(source, &located, &way))
        && held.is_none_or(|held| same_worn(source, &located, &held))
        && same_hero(source, &located, &hero);
    let unreadable = Unreadable {
        bag: bag
            .as_ref()
            .map_or(Vec::new(), |bag| bag.unreadable.clone()),
        worn: worn.map_or([false; 8], |worn| worn.unreadable),
    };
    Look {
        build,
        known: true,
        unknown: false,
        hero: Some(hero),
        bag: bag.map(|bag| bag.items),
        worn: worn.map(|worn| worn.pieces),
        unreadable,
        steady,
    }
}

#[cfg(test)]
mod tests {
    use super::{look, Look, LOOK_MOST};
    use crate::builds::{self, Build, IMAGE_BASE};
    use crate::source::testkit::{FakeSource, World, WorldItem};
    use crate::source::{Cost, Source};
    use std::cell::Cell;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, Command, Stdio};

    /// A made-up item. The type decides what kind of thing it is.
    fn item(seed: u64, type_id: u64) -> WorldItem {
        WorldItem {
            uid: 60_000 + seed,
            type_id,
            plus: seed % 10,
            dura: 1_000 + seed,
            max_dura: 2_000 + seed,
            socket1: 255,
            socket2: seed,
            enchant: 40 + seed,
            legendary_mark: 1,
            legendary: 300 + seed,
            effect: 7,
        }
    }

    /// A made-up client of `build` whose character has a bag of three and
    /// five worn pieces.
    fn alpha(build: &Build) -> World {
        let mut world = World::new(build).character(5_001, "Alpha", 77, 123_456);
        world.bag = (1..=3).map(|seed| item(seed, 1_050_000 + seed)).collect();
        for place in [0, 2, 3, 6, 7] {
            world.worn[place] = Some(item(10 + place as u64, 130_000 + place as u64));
        }
        world
    }

    /// Another character in the very same record.
    fn bravo(build: &Build) -> World {
        let mut world = World::new(build).character(5_002, "Bravo", 88, 654_321);
        world.bag = (1..=3).map(|seed| item(20 + seed, 1_060_000)).collect();
        for place in [0, 2, 3, 6, 7] {
            world.worn[place] = Some(item(30 + place as u64, 410_000));
        }
        world
    }

    fn newest() -> &'static Build {
        &builds::all()[0]
    }

    fn text_of(look: &Look) -> String {
        look.to_json().to_text().expect("a look can be written")
    }

    /// A client that turns into another one after a number of reads.
    struct Turning {
        first: FakeSource,
        then: FakeSource,
        left: Cell<usize>,
    }

    impl Source for Turning {
        fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
            match self.left.get() {
                0 => self.then.read(addr, len),
                left => {
                    self.left.set(left - 1);
                    self.first.read(addr, len)
                }
            }
        }

        fn image_base(&self) -> u64 {
            self.first.image_base()
        }
    }

    #[test]
    fn a_client_of_every_build_is_looked_at() {
        for build in builds::all() {
            let world = alpha(build);
            let source = world.source();
            let found = look(&source);
            assert_eq!(found.build, Some(build.name));
            assert!(found.known && found.steady, "{}", build.name);
            let hero = found.hero.as_ref().expect("a character");
            assert_eq!((hero.uid, hero.name.as_str()), (5_001, "Alpha"));
            assert_eq!((hero.level, hero.silver), (77, Some(123_456)));
            assert_eq!(found.unreadable, Default::default());
            // The bag and the worn pieces are there where the table has
            // numbers for them.
            assert_eq!(found.bag.is_some(), build.bag.is_some());
            if let Some(bag) = &found.bag {
                let read: Vec<_> = bag.iter().map(|i| (i.slot, i.uid)).collect();
                let slots = [(0, 60_001), (1, 60_002), (2, 60_003)];
                assert_eq!(read, slots.map(|(slot, uid)| (Some(slot), uid)));
            }
            let places = build.worn.iter().flatten();
            let known = build.worn.is_some() && places.into_iter().all(|p| p.span().is_some());
            assert_eq!(found.worn.is_some(), known, "{}", build.name);
            if let Some(worn) = &found.worn {
                let read = worn.map(|piece| piece.map(|piece| piece.uid));
                let laid = world.worn.map(|piece| piece.map(|piece| piece.uid));
                assert_eq!(read, laid);
            }
        }
        // The newest build has everything.
        let found = look(&alpha(newest()).source());
        assert!(found.bag.is_some() && found.worn.is_some());
    }

    #[test]
    fn an_unknown_build_reads_no_record() {
        let mut build = *newest();
        build.tell += 8;
        let world = alpha(&build);
        let source = world.source();
        let found = look(&source);
        assert_eq!(found, Look::nothing());
        // Of the record only the bytes that tell the build were asked for.
        for (addr, len) in source.asked() {
            let inside = addr > world.record && addr < world.record + 0x4000;
            assert!(!inside, "{len} bytes at {addr:#x} are the record's");
        }
        assert_eq!(
            text_of(&found),
            "{\"build\":null,\"known\":null,\"steady\":false,\
             \"character\":null,\"worn\":null,\"bag\":null}"
        );
        // The same for a client with no memory to read at all.
        assert_eq!(look(&FakeSource::new(IMAGE_BASE)), Look::nothing());
    }

    /// A client with something at the root of every build of the table: what
    /// `held` says.
    fn with_roots(held: u64) -> FakeSource {
        let mut source = FakeSource::new(IMAGE_BASE);
        for build in builds::all() {
            source.put(IMAGE_BASE + u64::from(build.root), &held.to_le_bytes());
        }
        source
    }

    #[test]
    fn unknown_only_when_all_are_ruled_out() {
        let known_in_json = |look: &Look| {
            let text = text_of(look);
            let (_, rest) = text.split_once("\"known\":").expect("the key");
            rest.split(',').next().expect("a value").to_string()
        };
        // Something that is no address lies at every root.
        let strange = with_roots(0x4141_4141_4141_4141);
        let found = look(&strange);
        assert!(found.unknown && !found.known);
        assert_eq!(known_in_json(&found), "false");
        // An aligned number that no program has memory at, too.
        assert!(look(&with_roots(0x4141_4141_4141_4140)).unknown);
        for build in builds::all() {
            // The same client, but one root is empty or cannot be read. It
            // may be a client of that build before its record is set up.
            let root = IMAGE_BASE + u64::from(build.root);
            let (mut empty, mut torn) = (strange.clone(), strange.clone());
            empty.put(root, &[0; 8]);
            torn.cut(root + 3, 1);
            for source in [empty, torn] {
                let found = look(&source);
                assert_eq!(found, Look::nothing(), "{}", build.name);
                assert_eq!(known_in_json(&found), "null");
            }
            // A whole client of the build, then what may be missing on the
            // way to its record.
            let world = alpha(build);
            let mut whole = strange.clone();
            world.lay_into(&mut whole);
            assert!(look(&whole).known);
            let own = build.self_ptrs.iter().map(|at| u64::from(*at));
            let record = own.chain([0]).map(|at| world.record + at);
            for at in record.chain([world.holder]) {
                let (mut empty, mut torn) = (whole.clone(), whole.clone());
                empty.put(at, &[0; 8]);
                torn.cut(at, 8);
                assert_eq!(look(&empty), Look::nothing(), "{}", build.name);
                assert_eq!(look(&torn), Look::nothing(), "{}", build.name);
            }
            // A record that tells a build the table does not have.
            let tell = IMAGE_BASE + u64::from(build.tell) + 8;
            whole.put(world.record, &tell.to_le_bytes());
            assert!(look(&whole).unknown, "{}", build.name);
        }
    }

    #[test]
    fn a_swapped_piece_is_seen_once_if_steady() {
        // As many items in the bag before as after: the four numbers of the
        // bag stay the same, only the way to the item is new.
        let world = alpha(newest());
        let first = world.source();
        let worn = newest().worn.expect("worn places")[2];
        let mut then = first.clone();
        then.put(world.bag_place(1), &world.worn_item(2).to_le_bytes());
        let place = world.record + u64::from(worn.offset);
        then.put(place, &world.bag_item(1).to_le_bytes());
        first.count_anew();
        look(&first);
        for left in 0..=first.cost().reads {
            let found = look(&Turning {
                first: first.clone(),
                then: then.clone(),
                left: Cell::new(left),
            });
            if let (true, Some(bag), Some(worn)) = (found.steady, found.bag, found.worn) {
                let bag = bag.iter().map(|item| item.uid);
                let mut all: Vec<_> = bag.chain(worn.iter().flatten().map(|i| i.uid)).collect();
                all.sort_unstable();
                all.dedup();
                assert_eq!(all.len(), 8, "after {left}");
            }
        }
    }

    #[test]
    fn a_change_during_the_look_is_seen() {
        let (first, then) = (alpha(newest()).source(), bravo(newest()).source());
        let (all_first, all_then) = (look(&first), look(&then));
        assert_ne!(all_first, all_then);
        first.count_anew();
        look(&first);
        let reads = first.cost().reads;
        let (mut kept, mut thrown) = (0, 0);
        for left in 0..=reads {
            let found = look(&Turning {
                first: first.clone(),
                then: then.clone(),
                left: Cell::new(left),
            });
            if found.steady {
                // Never a mix of the two.
                assert!(found == all_first || found == all_then, "after {left}");
                kept += 1;
            } else {
                thrown += 1;
            }
        }
        assert!(kept > 1 && thrown > 50, "{kept} kept, {thrown} thrown");
    }

    #[test]
    fn a_record_given_up_is_not_steady() {
        let world = alpha(newest());
        let first = world.source();
        look(&first);
        let reads = first.cost().reads;
        let mut then = first.clone();
        then.cut(world.record, 8);
        let found = look(&Turning {
            first,
            then,
            left: Cell::new(reads - 6),
        });
        assert!(found.known && found.hero.is_some() && !found.steady);
    }

    #[test]
    fn an_unreadable_bag_leaves_the_rest() {
        let world = alpha(newest());
        let whole = look(&world.source());
        let mut source = world.source();
        let list = newest().bag.as_ref().expect("a bag").list;
        source.cut(world.record + u64::from(list.offset), 1);
        let found = look(&source);
        assert!(whole.bag.is_some() && whole.worn.is_some() && found.steady);
        assert_eq!(found, Look { bag: None, ..whole });
    }

    #[test]
    fn unreadable_items_are_named() {
        let world = alpha(newest());
        let mut source = world.source();
        source.cut(world.bag_item(1), 1);
        source.cut(world.worn_item(2), 1);
        let found = look(&source);
        assert!(found.steady);
        assert_eq!(found.unreadable.bag, [1]);
        let marked = [false, false, true, false, false, false, false, false];
        assert_eq!(found.unreadable.worn, marked);
        assert_eq!(found.bag.expect("a bag").len(), 2);
        assert_eq!(found.worn.expect("worn pieces")[2], None);
    }

    #[test]
    fn without_a_character_no_items_are_read() {
        let world = alpha(newest());
        let mut source = world.source();
        let name = newest().character.name;
        source.cut(world.record + u64::from(name.offset), 1);
        let found = look(&source);
        assert!(found.known && found.steady);
        assert_eq!((found.hero, found.bag, found.worn), (None, None, None));
    }

    #[test]
    fn a_look_is_written_in_its_shape() {
        let mut world = World::new(newest()).character(5_003, "Charlie", 9, 0);
        world.bag = vec![item(4, 1_050_004)];
        world.worn[7] = Some(item(5, 160_005));
        assert_eq!(
            text_of(&look(&world.source())),
            format!(
                "{{\"build\":\"{}\",\"known\":true,\"steady\":true,\
                 \"character\":{{\"uid\":5003,\"name\":\"Charlie\",\"level\":9,\"silver\":0}},\
                 \"worn\":[null,null,null,null,null,null,null,\
                 {{\"uid\":60005,\"type\":160005,\"plus\":5,\"dura\":1005,\"max_dura\":2005,\
                 \"socket1\":255,\"socket2\":5,\"enchant\":45,\"legendary\":305,\"effect\":7}}],\
                 \"bag\":[{{\"uid\":60004,\"type\":1050004,\"plus\":4,\"dura\":1004,\
                 \"max_dura\":2004,\"socket1\":255,\"socket2\":4,\"enchant\":44,\
                 \"legendary\":0,\"slot\":0}}]}}",
                newest().name
            )
        );
    }

    /// A small generator of arbitrary numbers. The same start gives the same
    /// numbers in every run.
    struct Arbitrary(u64);

    impl Arbitrary {
        fn below(&mut self, limit: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) % limit
        }
    }

    #[test]
    fn arbitrary_clients_stay_within_the_bound() {
        assert_eq!(
            LOOK_MOST,
            Cost {
                reads: 2072,
                bytes: 8496
            }
        );
        let mut arbitrary = Arbitrary(0x5EED_0001);
        let (mut known, mut heroes, mut unsteady) = (0, 0, 0);
        for round in 0..5_000 {
            let all = builds::all();
            let build = &all[arbitrary.below(all.len() as u64) as usize];
            let mut world = alpha(build);
            let most = if round % 20 == 0 { 65 } else { 9 };
            world.bag = (0..arbitrary.below(most))
                .map(|seed| item(seed, 130_000 + seed))
                .collect();
            let first = world.source();
            look(&first);
            // Damage at places that a look asks for: numbers of any kind, and
            // memory that is not there.
            let asked = first.asked();
            let mut then = first.clone();
            for _ in 0..arbitrary.below(5) {
                let (addr, len) = asked[arbitrary.below(asked.len() as u64) as usize];
                let word = match arbitrary.below(4) {
                    0 => 0,
                    1 => arbitrary.below(100),
                    2 => asked[arbitrary.below(asked.len() as u64) as usize].0,
                    _ => arbitrary.below(u64::MAX),
                };
                let bytes = word.to_le_bytes();
                match arbitrary.below(3) {
                    0 => then.cut(addr, 1),
                    _ => then.put(addr, &bytes[..len.min(8)]),
                }
            }
            then.count_anew();
            let found = look(&then);
            assert!(then.cost().within(LOOK_MOST), "image {round}");
            assert!(found.to_json().to_text().is_some(), "image {round}");
            let nothing = Look {
                unknown: found.unknown,
                ..Look::nothing()
            };
            assert!(found.known || found == nothing, "image {round}");
            assert!(!(found.known && found.unknown), "image {round}");
            known += usize::from(found.known);
            heroes += usize::from(found.hero.is_some());
            // The same damage done while the look is made.
            let turned = look(&Turning {
                first,
                then,
                left: Cell::new(arbitrary.below(asked.len() as u64 + 1) as usize),
            });
            unsteady += usize::from(turned.known && !turned.steady);
        }
        assert!(known > 2_500 && known < 5_000, "{known} known");
        assert!(heroes > 2_000 && unsteady > 50, "{heroes}, {unsteady}");
    }

    /// The running example `clientdump`, stopped when the test ends.
    struct Dump(Child);

    impl Drop for Dump {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    impl Dump {
        /// Starts the example. Cargo puts the examples into a folder above
        /// the one of the tests, and builds them when it runs all the tests of
        /// a package (not when it is given the name of a test).
        fn start() -> Dump {
            let test = std::env::current_exe().expect("the path of this test");
            let name = format!("clientdump{}", std::env::consts::EXE_SUFFIX);
            let path = test
                .ancestors()
                .map(|folder| folder.join("examples").join(&name))
                .find(|path| path.is_file())
                .expect("the example clientdump: run `cargo test` without a test's name");
            let child = Command::new(path)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("the example starts");
            Dump(child)
        }

        /// Writes `start` to the example, then the answer that `answer` gives
        /// to each read it asks for. Its input ends when it ends, and after an
        /// answer that has no line end. Gives the lines it printed and
        /// whether it ended with status 0.
        fn talk(
            mut self,
            start: &str,
            mut answer: impl FnMut(&str) -> String,
        ) -> (Vec<String>, bool) {
            let mut input = self.0.stdin.take().expect("its input");
            let output = BufReader::new(self.0.stdout.take().expect("its output"));
            input.write_all(start.as_bytes()).expect("it reads");
            let mut input = start.ends_with('\n').then_some(input);
            let mut lines = Vec::new();
            for line in output.lines() {
                let line = line.expect("a line of text");
                if line.starts_with("READ ") {
                    let text = answer(&line);
                    if let Some(input) = &mut input {
                        input.write_all(text.as_bytes()).expect("it reads");
                    }
                    input = input.filter(|_| text.ends_with('\n'));
                }
                lines.push(line);
            }
            drop(input);
            let ended = self.0.wait().expect("it ends");
            let mut said = String::new();
            let errors = self.0.stderr.take().expect("its other output");
            std::io::Read::read_to_string(&mut BufReader::new(errors), &mut said).expect("text");
            assert_eq!(said, "", "nothing is printed there");
            (lines, ended.success())
        }
    }

    /// What `source` answers to a line `READ <address> <length>`.
    fn answer_of(source: &FakeSource, line: &str) -> String {
        let mut parts = line.split(' ').skip(1);
        let addr = u64::from_str_radix(parts.next().expect("an address"), 16);
        let len = parts.next().expect("a length").parse();
        assert_eq!(parts.next(), None);
        match source.read(addr.expect("hexadecimal"), len.expect("a number")) {
            Some(bytes) => bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
            None => "FAIL".to_string(),
        }
    }

    #[test]
    fn the_example_makes_the_same_look() {
        let mut unknown = *newest();
        unknown.tell += 8;
        let mut torn = alpha(newest()).source();
        torn.cut(alpha(newest()).bag_item(0), 8);
        let worlds = builds::all().iter().map(|build| alpha(build).source());
        let sources = worlds.chain([torn, alpha(&unknown).source()]);
        for source in sources {
            let direct = look(&source);
            let asked = source.asked();
            let start = format!("image {:x}\n", source.image_base());
            let (lines, well) = Dump::start().talk(&start, |line| answer_of(&source, line) + "\n");
            assert!(well);
            let (last, reads) = lines.split_last().expect("a result");
            assert_eq!(*last, format!("RESULT {}", text_of(&direct)));
            let same = asked
                .iter()
                .map(|(addr, len)| format!("READ {addr:x} {len}"));
            assert_eq!(reads, same.collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_wrong_answer_ends_the_example() {
        let source = alpha(newest()).source();
        let start = format!("image {:x}\n", source.image_base());
        // One wrong answer to the third read. The last one has no line end.
        let wrong = [
            "\n",
            "fail\n",
            "0011\n",
            "zz00000000000000\n",
            "+100000000000000\n",
            "00000000000000000000\n",
            "000000000000000000000000000000000000\u{e9}\n",
            "0000",
        ];
        for text in wrong {
            let mut reads = 0;
            let (lines, well) = Dump::start().talk(&start, |line| {
                reads += 1;
                match reads {
                    3 => text.to_string(),
                    _ => answer_of(&source, line) + "\n",
                }
            });
            assert!(!well, "{text:?}");
            assert_eq!(lines.len(), 3, "{text:?}: nothing after the wrong answer");
        }
        // A first line that is not the image's address.
        for start in [
            "",
            "image\n",
            "image \n",
            "image xyz\n",
            "140000000\n",
            "image 1400",
        ] {
            let (lines, well) = Dump::start().talk(start, |_| String::new());
            assert!(!well && lines.is_empty(), "{start:?}");
        }
    }
}
