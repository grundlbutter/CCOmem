//! The rhythm of the looks at one game client, over made-up memory and a scripted clock, and
//! once against a stand-in that runs.

#[path = "common/game.rs"]
mod game;

use ccomem_core::builds::{all, Build, Way, IMAGE_BASE};
use ccomem_core::hero::Hero;
use ccomem_core::items::{Bag, Item, Worn};
use ccomem_core::look::look;
use ccomem_core::source::testkit::{FakeSource, World, WorldItem};
use ccomem_core::source::{Cost, Source};
use ccomem_reader::client::{seen, ClientLooks, Counts, Learned, State, STEP_MOST};
use ccomem_reader::source::ProcessSource;
use std::cell::Cell;

fn newest() -> &'static Build {
    &all()[0]
}

fn item(uid: u64) -> WorldItem {
    WorldItem {
        uid,
        type_id: 1_088_000,
        ..WorldItem::default()
    }
}

/// Alpha, with two items in the bag and a ring on.
fn alpha() -> World {
    let mut world = World::new(newest());
    world.map_id = 1002;
    world.bag = vec![item(71), item(72)];
    world.worn[5] = Some(item(81));
    world
}

fn looks() -> ClientLooks {
    ClientLooks::new(Way::Ordinary)
}

/// One look, which must be due.
fn step(looks: &mut ClientLooks, now: u64, source: &dyn Source) -> Learned {
    looks.step(now, source).expect("a look is due")
}

fn bag_of(learned: &Learned) -> Vec<u64> {
    let seen = learned.seen.as_ref().expect("a look that was kept");
    let bag = seen.bag.as_ref().expect("a bag");
    bag.iter().map(|item| item.uid).collect()
}

/// How often this place was asked for.
fn asked(source: &FakeSource, at: u64) -> usize {
    source
        .asked()
        .iter()
        .filter(|(addr, _)| *addr == at)
        .count()
}

#[test]
fn ten_quiet_seconds_cost_this() {
    let world = alpha();
    let source = world.source();
    let mut looks = looks();
    let mut kept = 0;
    // Ten times a second, for ten seconds.
    for tick in 0..100 {
        if let Some(learned) = looks.step(tick * 100, &source) {
            assert_eq!(learned.state, State::Reading);
            assert_eq!(bag_of(&learned), [71, 72]);
            assert!(learned.seen.unwrap().worn.unwrap()[5].is_some());
            kept += 1;
        }
    }
    assert_eq!(kept, 10);
    let counts = Counts {
        records: 10,
        bags: 5,
        worn: 1,
    };
    assert_eq!(looks.counts(), counts);
    // The same, counted at the memory. The silver is read once with each record, and each item
    // twice with each reading of it.
    let silver = world.record + u64::from(world.build.character.silver.offset);
    assert_eq!(asked(&source, silver), 10);
    assert_eq!(asked(&source, world.bag_item(0)), 2 * 5);
    assert_eq!(asked(&source, world.worn_item(5)), 2);
    // The header is read once.
    assert_eq!(asked(&source, IMAGE_BASE + 0x3C), 1);
    // The worn pieces are due again after ten seconds.
    step(&mut looks, 10_000, &source);
    assert_eq!(looks.counts().worn, 2);
    assert_eq!(looks.character(), Some(world.uid));
    assert_eq!((looks.build(), looks.map()), (Some("1108"), Some(1002)));
}

#[test]
fn a_change_is_read_within_a_second() {
    let mut world = alpha();
    let mut looks = looks();
    step(&mut looks, 0, &world.source());
    world.bag.push(item(73));
    assert_eq!(
        bag_of(&step(&mut looks, 1_000, &world.source())),
        [71, 72, 73]
    );
    assert_eq!(looks.counts().bags, 2);
    // Two seconds after that reading, and not after the first.
    step(&mut looks, 2_000, &world.source());
    assert_eq!(looks.counts().bags, 2);
    step(&mut looks, 3_000, &world.source());
    assert_eq!(looks.counts().bags, 3);

    // A piece is put on.
    let before = looks.counts().worn;
    world.worn[0] = Some(item(82));
    let learned = step(&mut looks, 4_000, &world.source());
    let worn = learned.seen.unwrap().worn.unwrap();
    assert_eq!(worn[0].map(|piece| piece.uid), Some(82));
    assert_eq!(looks.counts().worn, before + 1);
}

/// A client that changes right before one read.
struct Switching<'a> {
    first: &'a FakeSource,
    then: &'a FakeSource,
    before: usize,
    asked: Cell<usize>,
}

impl Source for Switching<'_> {
    fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
        let reads = self.asked.get();
        self.asked.set(reads + 1);
        match reads < self.before {
            true => self.first.read(addr, len),
            false => self.then.read(addr, len),
        }
    }

    fn image_base(&self) -> u64 {
        IMAGE_BASE
    }
}

#[test]
fn a_look_shows_one_character_or_none() {
    let mut other = World::new(newest()).character(1_000_202, "Bravo", 90, 7);
    other.bag = vec![item(91), item(92)];
    other.worn[1] = Some(item(99));
    let (alpha, bravo) = (alpha().source(), other.source());
    let whole = |source: &dyn Source| step(&mut looks(), 0, source).seen;
    let (first, then) = (whole(&alpha), whole(&bravo));
    alpha.count_anew();
    whole(&alpha);
    let reads = alpha.cost().reads;
    let mut dropped = 0;
    for before in 0..=reads {
        let switching = Switching {
            first: &alpha,
            then: &bravo,
            before,
            asked: Cell::new(0),
        };
        let mut looks = looks();
        let learned = step(&mut looks, 0, &switching);
        match learned.seen {
            Some(seen) => assert!([&first, &then].contains(&&Some(seen)), "read {before}"),
            None => {
                assert_eq!(looks.character(), None);
                dropped += 1;
            }
        }
        // The next look is the new character's first, with everything read anew.
        assert_eq!(step(&mut looks, 1_000, &bravo).seen, then, "read {before}");
    }
    assert!(dropped > 20, "{dropped} looks were dropped");
}

#[test]
fn items_that_move_lose_nobody() {
    let first = alpha();
    let mut then = first.clone();
    then.bag.push(item(73));
    then.worn[0] = Some(item(82));
    let (first, then) = (first.source(), then.source());
    step(&mut looks(), 0, &first);
    let reads = first.cost().reads;
    let mut unread = 0;
    for before in 0..=reads {
        let switching = Switching {
            first: &first,
            then: &then,
            before,
            asked: Cell::new(0),
        };
        let mut looks = looks();
        let seen = step(&mut looks, 0, &switching).seen.expect("a look");
        assert_eq!(looks.character(), Some(seen.uid));
        // The bag as it was, as it is now, or nothing of it.
        match seen.bag {
            Some(bag) => assert!(bag.len() == 2 || bag.len() == 3),
            None => unread += 1,
        }
        assert_eq!(bag_of(&step(&mut looks, 1_000, &then)), [71, 72, 73]);
    }
    assert!(unread > 5, "{unread} bags were not taken");
}

#[test]
fn another_character_has_items_of_its_own() {
    let mut looks = looks();
    let mut world = alpha();
    step(&mut looks, 0, &world.source());
    // The same addresses, and another one's.
    world = world.character(1_000_202, "Bravo", 90, 7);
    world.bag[0].uid = 91;
    assert_eq!(bag_of(&step(&mut looks, 1_000, &world.source())), [91, 72]);
}

#[test]
fn an_unknown_build_is_not_read() {
    let world = alpha();
    let (stamp, size) = newest().image.unwrap();
    for image in [(stamp + 1, size), (stamp, size - 1)] {
        let mut world = world.clone();
        world.image = Some(image);
        let source = world.source();
        let mut looks = looks();
        for second in 0..5 {
            let learned = step(&mut looks, second * 1_000, &source);
            assert_eq!(learned.state, State::UnknownBuild);
            assert_eq!(learned.seen, None);
        }
        // The four numbers of the header, once, and nothing else ever.
        assert_eq!(
            source.cost(),
            Cost {
                reads: 4,
                bytes: 16
            }
        );
        assert_eq!((looks.build(), looks.character()), (None, None));
    }
    // The header is the build's and the record is not.
    let mut source = world.source();
    source.put(world.record, &[0x18]);
    let mut looks = looks();
    assert_eq!(step(&mut looks, 0, &source).state, State::UnknownBuild);
    let mut said: Vec<(u64, usize)> = [0x3C, 0x80, 0x88, 0xD0]
        .map(|at| (IMAGE_BASE + at, 4))
        .to_vec();
    // The way to the record, and its first eight bytes.
    said.extend([
        (world.root_slot(), 8),
        (world.holder, 16),
        (world.record, 8),
    ]);
    assert_eq!(source.asked(), said);
}

#[test]
fn a_stand_in_needs_no_header() {
    for build in all() {
        for image in [None, Some((1, 2))] {
            let mut world = World::new(build);
            world.image = image;
            let source = world.source();
            let mut looks = ClientLooks::new(Way::StandIn);
            assert_eq!(step(&mut looks, 0, &source).state, State::Reading);
            assert_eq!(looks.build(), Some(build.name));
            assert_eq!(asked(&source, IMAGE_BASE + 0x3C), 0);
        }
        // Only the newest build has a measured header.
        let mut world = World::new(build);
        world.image = Some((0x1234_5678, 0x100_0000));
        let mut looks = looks();
        let state = step(&mut looks, 0, &world.source()).state;
        assert_eq!(state, State::UnknownBuild, "build {}", build.name);
    }
}

#[test]
fn no_character_gives_nothing() {
    let mut looks = looks();
    let mut world = alpha();
    step(&mut looks, 0, &world.source());
    world.level = 0;
    let learned = step(&mut looks, 1_000, &world.source());
    assert_eq!((learned.state, learned.seen), (State::NoCharacter, None));
    assert_eq!((looks.character(), looks.map()), (None, None));
    assert_eq!(looks.build(), Some("1108"));
    // A record without a name, too.
    world.name = Vec::new();
    world.uid = 0;
    let state = step(&mut looks, 2_000, &world.source()).state;
    assert_eq!(state, State::NoCharacter);
    // The record is not there yet, or no longer.
    let mut source = world.source();
    source.put(world.root_slot(), &[0; 8]);
    assert_eq!(step(&mut looks, 3_000, &source).state, State::NoCharacter);
    // Then somebody comes in, and everything is read.
    let learned = step(&mut looks, 4_000, &alpha().source());
    assert_eq!(bag_of(&learned), [71, 72]);
}

#[test]
fn a_broken_limit_drops_the_look() {
    let state = |world: &World| {
        let learned = step(&mut looks(), 0, &world.source());
        assert_eq!(learned.seen.is_some(), learned.state == State::Reading);
        learned.state
    };
    let with = |change: &dyn Fn(&mut World)| {
        let mut world = alpha();
        change(&mut world);
        state(&world)
    };
    assert_eq!(with(&|world| world.uid = 1_000_000), State::Reading);
    assert_eq!(with(&|world| world.uid = 999_999), State::Unreadable);
    assert_eq!(with(&|world| world.level = 255), State::Reading);
    assert_eq!(with(&|world| world.level = 256), State::Unreadable);
    let name = |len: usize| with(&|world| world.name = vec![b'n'; len]);
    assert_eq!((name(31), name(32)), (State::Reading, State::Unreadable));
    let letter = |letter: u8| with(&|world| world.name[2] = letter);
    assert_eq!(
        (letter(0x7E), letter(0x7F)),
        (State::Reading, State::Unreadable)
    );

    // A bag that breaks a limit is no bag, and the rest is read.
    let bag = |change: &dyn Fn(&mut World, &mut FakeSource)| {
        let mut world = alpha();
        let mut source = world.source();
        change(&mut world, &mut source);
        let learned = step(&mut looks(), 0, &source);
        let seen = learned.seen.expect("a look");
        assert!(seen.worn.is_some());
        seen.bag.map(|bag| bag.len())
    };
    let full = |items: u64| {
        bag(&|world, source| {
            world.bag = (1..=items).map(item).collect();
            *source = world.source();
        })
    };
    assert_eq!((full(64), full(65)), (Some(64), None));
    let entries = |entries: u64| {
        bag(&|world, source| {
            let field = world.build.bag.unwrap().list_len;
            let at = world.record + u64::from(field.offset);
            source.put(at, &entries.to_le_bytes());
        })
    };
    assert_eq!((entries(4096), entries(4097)), (Some(2), None));
}

#[test]
fn a_stopped_client_is_asked_its_id_only() {
    let mut world = alpha();
    let mut looks = looks();
    step(&mut looks, 0, &world.source());
    looks.stop();
    assert_eq!((looks.state(), looks.character()), (State::Stopped, None));
    let source = world.source();
    let learned = step(&mut looks, 1_000, &source);
    assert_eq!((learned.state, learned.seen), (State::Stopped, None));
    // The way to the record, its check, the map object's, and the id.
    let uid = world.record + u64::from(world.build.character.uid.offset);
    assert_eq!(source.asked().last(), Some(&(uid, 4)));
    assert_eq!(source.cost().reads, 2 + 3 + 1 + 1);
    // An id that cannot be one does not end it.
    world.uid = 5;
    assert_eq!(
        step(&mut looks, 2_000, &world.source()).state,
        State::Stopped
    );
    world = world.character(1_000_202, "Bravo", 90, 7);
    let learned = step(&mut looks, 3_000, &world.source());
    assert_eq!(learned.state, State::Reading);
    assert_eq!(learned.seen.unwrap().uid, 1_000_202);
}

#[test]
fn every_field_reaches_the_book() {
    let hero = Hero {
        uid: 1_000_101,
        name: "Alpha".to_string(),
        level: 120,
        silver: Some(5),
        map_id: Some(1002),
    };
    let one = Item {
        uid: 1,
        type_id: 2,
        plus: 3,
        dura: 4,
        max_dura: 5,
        socket1: 6,
        socket2: 7,
        enchant: 8,
        legendary: 9,
        effect: None,
        slot: Some(0),
    };
    let bag = Bag {
        items: vec![one],
        unreadable: vec![1, 2, 3],
    };
    let mut worn = Worn {
        pieces: [None; 8],
        unreadable: [false; 8],
    };
    worn.pieces[6] = Some(Item {
        effect: Some(10),
        ..one
    });
    worn.unreadable[2] = true;
    let all = seen(&hero, Some(&bag), Some(&worn));
    assert_eq!(
        (all.uid, all.name.as_str(), all.level),
        (1_000_101, "Alpha", 120)
    );
    assert_eq!((all.silver, all.map_id), (Some(5), Some(1002)));
    let numbers = |item: ccomem_core::kinds::ItemRec| {
        [
            [item.uid, item.kind, item.plus, item.dura, item.max_dura],
            [
                item.socket1,
                item.socket2,
                item.enchant,
                item.legendary,
                item.effect,
            ],
        ]
    };
    let kept = all.bag.unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(numbers(kept[0]), [[1, 2, 3, 4, 5], [6, 7, 8, 9, 0]]);
    assert_eq!(all.bag_holes, 3);
    let pieces = all.worn.unwrap();
    assert_eq!(pieces.iter().flatten().count(), 1);
    assert_eq!(
        numbers(pieces[6].unwrap()),
        [[1, 2, 3, 4, 5], [6, 7, 8, 9, 10]]
    );
    assert_eq!(all.worn_holes, worn.unreadable);
    let none = seen(&hero, None, None);
    assert_eq!((none.bag, none.bag_holes), (None, 0));
    assert_eq!((none.worn, none.worn_holes), (None, [false; 8]));
}

/// Arbitrary numbers, the same on every run.
struct Arbitrary(u64);

impl Arbitrary {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }
}

#[test]
fn arbitrary_worlds_stay_within_the_bound() {
    let mut any = Arbitrary(0x243F_6A88_85A3_08D3);
    let (mut states, mut dearest) = (Vec::new(), 0);
    for round in 0..5_000 {
        let build = &all()[any.below(all().len() as u64) as usize];
        let way = match any.below(3) {
            0 => Way::Ordinary,
            _ => Way::StandIn,
        };
        let mut looks = ClientLooks::new(way);
        for second in 0..3 {
            let mut world = World::new(build);
            world.uid = 1_000_000 + any.below(3);
            world.level = any.below(4) * 90;
            world.bag = (0..any.below(70)).map(item).collect();
            world.bag_first = any.next() >> any.below(64);
            let mut source = world.source();
            // Some bytes anywhere, and an address or a count that is anything.
            for _ in 0..any.below(6) {
                let spans = source.spans();
                let (start, len) = spans[any.below(spans.len() as u64) as usize];
                let at = start + any.below(len as u64);
                match any.below(3) {
                    0 => source.put(at, &[any.next() as u8]),
                    1 => source.put(at & !7, &(any.next() >> any.below(64)).to_le_bytes()),
                    _ => source.cut(at, 1 + any.below(64) as usize),
                }
            }
            let learned = step(&mut looks, second * 1_000, &source);
            let cost = source.cost();
            assert!(cost.within(STEP_MOST), "world {round}: {cost:?}");
            dearest = dearest.max(cost.reads);
            assert!(learned.seen.is_none() || learned.state == State::Reading);
            if !states.contains(&learned.state) {
                states.push(learned.state);
            }
        }
    }
    assert_eq!(states.len(), 4, "every state but the stop: {states:?}");
    assert!(dearest > 1_000, "{dearest} reads at most");
}

#[test]
fn a_running_client_gives_the_same_look() {
    let mut game = game::game();
    let world = game::lay(&mut game, alpha());
    let process = game::open(&game);
    let source = ProcessSource::new(&process).unwrap();
    assert_eq!(source.image_base(), world.image_base);
    let made_up = world.source();
    assert_eq!(look(&source), look(&made_up));
    assert_eq!(source.cost(), made_up.cost());

    let mut looks = ClientLooks::new(Way::StandIn);
    let learned = step(&mut looks, 0, &source);
    assert_eq!(
        learned.seen,
        step(&mut ClientLooks::new(Way::StandIn), 0, &made_up).seen
    );
    assert_eq!(bag_of(&learned), [71, 72]);
    // It is another program than the game, and is not taken for it.
    assert_eq!(
        step(&mut self::looks(), 0, &source).state,
        State::UnknownBuild
    );
    // All of a range or nothing.
    assert_eq!(source.read(world.record, 0x1_0000_0000), None);
    game.kill();
    assert_eq!(source.read(world.record, 8), None);
    assert_ne!(step(&mut looks, 1_000, &source).state, State::Reading);
}
