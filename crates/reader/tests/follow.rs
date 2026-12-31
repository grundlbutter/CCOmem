//! One game client followed from its memory to the book: made-up memory, made-up messages and a
//! scripted clock.

#[path = "common/game.rs"]
mod game;
#[path = "common/ring.rs"]
mod ring;

use ccomem_core::builds::{all, Way};
use ccomem_core::mem::testkit::FakeMemory;
use ccomem_core::source::testkit::{World, WorldItem};
use ccomem_reader::books::Books;
use ccomem_reader::client::State;
use ccomem_reader::follow::Follower;
use ccomem_reader::ring_life::{Search, Searcher};
use ccomem_reader::store::{Sid, Store};
use ccomem_reader::world::BookSource;
use ccomem_win_read::Owner;
use game::Folder;
use ring::{attribute, compose, deposit, gold, item_gone, line, list, FakeRing};
use std::collections::BTreeSet;
use std::sync::Arc;

const T: u64 = 1_900_000_000;

/// One client, its memory, and the book that it goes into.
struct Bench {
    world: World,
    memory: FakeMemory,
    ring: FakeRing,
    follower: Follower,
    books: Arc<Books>,
    user: Sid,
    now: u64,
    _folder: Folder,
}

fn bench() -> Bench {
    let folder = Folder::new();
    let store = Store::open(&folder.0, Owner::ThisAccount).unwrap();
    let user = Sid::parse("S-1-5-21-1-2-3-1").unwrap();
    let memory = FakeMemory::new();
    let mut world = World::new(&all()[0]);
    world.map_id = 1002;
    world.bag = vec![WorldItem {
        uid: 71,
        type_id: 1_088_000,
        ..WorldItem::default()
    }];
    Bench {
        ring: FakeRing::lay(&memory, 0x2000_0000),
        world,
        memory,
        follower: Follower::new(Way::StandIn, 1, user.clone()),
        books: Arc::new(Books::new(&folder.0, store)),
        user,
        now: 0,
        _folder: folder,
    }
}

impl Bench {
    /// Follows for so many seconds. Says whether anything changed.
    fn follow(&mut self, seconds: u64) -> bool {
        let source = self.world.source();
        let mut changed = false;
        for _ in 0..seconds * 10 {
            let time = T + self.now / 1_000;
            changed |= self
                .follower
                .step(self.now, time, &source, &self.memory, &self.books);
            self.now += 100;
        }
        changed
    }

    fn say(&mut self, (number, payload): (u16, Vec<u8>)) {
        self.ring.say(&self.memory, number, &payload);
    }

    fn json(&self) -> String {
        self.books.book_json(self.user.as_str(), &BTreeSet::new())
    }

    fn online(&self) -> Vec<u64> {
        self.books.online(self.user.as_str())
    }
}

#[test]
fn every_kind_of_message_reaches_the_book() {
    let mut bench = bench();
    // What was in the buffer before the first look is history.
    bench.say(gold(1));
    assert!(bench.follow(3));
    assert_eq!(bench.online(), [bench.world.uid]);
    assert!(bench.json().contains("\"Alpha\""));
    assert!(!bench.json().contains("warehouse_gold"), "{}", bench.json());
    assert!(!bench.follow(3), "nothing changed");

    for message in [
        list(&[501, 502]),
        deposit(503),
        gold(777_001),
        line(MENU),
        line("Meteors: 3,581"),
        compose(COMPOSE_CATEGORY, 4_242),
    ] {
        // The first line of the bank's menu says nothing that is kept.
        let menu = message == line(MENU);
        bench.say(message);
        assert_eq!(bench.follow(1), !menu);
    }
    let json = bench.json();
    for part in ["501", "502", "503", "777001", "3581", "4242", "1002"] {
        assert!(json.contains(part), "{part}: {json}");
    }
    // The bag became empty, and the game said that the item left it. An empty bag alone is
    // not believed.
    bench.world.bag.clear();
    bench.follow(15);
    assert!(bench.json().contains("\"uid\": 71") || bench.json().contains("\"uid\":71"));
    bench.say(item_gone(71));
    bench.follow(15);
    let json = bench.json();
    assert!(
        !json.contains("\"uid\": 71") && !json.contains("\"uid\":71"),
        "{json}"
    );
    // Silver 0 is believed when the game says it.
    bench.world.silver = 0;
    bench.follow(3);
    let before = bench.json();
    bench.say(attribute(bench.world.uid, 5, 0));
    assert!(bench.follow(3));
    assert_ne!(bench.json(), before);
}

const COMPOSE_CATEGORY: u64 = 151;

const MENU: &str = "You may deposit an unlimited amount of Meteors and DragonBalls.";

#[test]
fn messages_of_another_one_stop_a_client() {
    let mut bench = bench();
    bench.follow(3);
    let other = bench.world.uid + 1;
    // What anybody is told of others does no harm.
    bench.say(attribute(other, 12, 5));
    bench.follow(1);
    assert_eq!(bench.follower.shown().state, State::Reading);
    for which in [5, 6, 10, 29] {
        bench.say(attribute(other, which, 5));
        bench.say(gold(777_001));
        assert!(bench.follow(1));
        assert_eq!(bench.follower.shown().state, State::Stopped);
        assert_eq!(bench.online(), []);
        // Nothing of the client is taken, and the buffer is not read.
        bench.memory.clear_log();
        bench.say(gold(777_002));
        assert!(!bench.follow(30));
        assert_eq!(bench.memory.reads(), []);
        assert!(!bench.json().contains("77700"));

        // Another character comes in. That ends it.
        bench.world.uid += 10;
        bench.follow(3);
        assert_eq!(bench.follower.shown().state, State::Reading);
        assert_eq!(bench.online(), [bench.world.uid]);
        bench.say(gold(888_000 + which));
        bench.follow(1);
        assert!(bench.json().contains(&(888_000 + which).to_string()));
    }
}

#[test]
fn a_message_to_the_own_one_leaves_a_mark() {
    let mut bench = bench();
    bench.say(attribute(bench.world.uid, 5, 1));
    bench.follow(3);
    assert!(!bench.follower.shown().own_message, "that one is history");
    bench.say(attribute(bench.world.uid, 12, 1));
    bench.follow(1);
    assert!(!bench.follower.shown().own_message);
    bench.say(attribute(bench.world.uid, 29, 1));
    bench.follow(1);
    assert!(bench.follower.shown().own_message);
    assert_eq!(bench.follower.shown().state, State::Reading);
    bench.world.uid += 1;
    bench.follow(2);
    assert!(!bench.follower.shown().own_message);
}

#[test]
fn an_unknown_build_has_no_buffer_read() {
    let mut bench = bench();
    bench.follower = Follower::new(Way::Ordinary, 1, bench.user.clone());
    bench.world.image = Some((1, 2));
    assert!(!bench.follow(30));
    assert_eq!(bench.follower.shown().state, State::UnknownBuild);
    assert_eq!(
        (bench.memory.reads().len(), bench.memory.listings()),
        (0, 0)
    );
    assert_eq!(bench.json(), "[]");
}

#[test]
fn a_character_that_left_is_offline() {
    let mut bench = bench();
    bench.follow(3);
    let level = bench.world.level;
    bench.world.level = 0;
    assert!(bench.follow(1));
    assert_eq!(bench.follower.shown().state, State::NoCharacter);
    assert_eq!(bench.online(), []);
    assert!(bench.json().contains("Alpha"), "the last values stay");
    bench.world.level = level;
    bench.follow(1);
    assert_eq!(bench.online(), [bench.world.uid]);
    // Nobody asks any more.
    assert!(bench.follower.end(&bench.books));
    assert_eq!(bench.online(), []);
    assert!(!bench.follower.end(&bench.books));
}

#[test]
fn arbitrary_messages_do_no_harm() {
    let mut any = 0x243F_6A88_85A3_08D3_u64;
    let mut next = move || {
        any ^= any << 13;
        any ^= any >> 7;
        any ^= any << 17;
        any
    };
    let mut bench = bench();
    bench.follow(2);
    let mut read = 0;
    for _ in 0..5_000 {
        for _ in 0..next() % 4 {
            let numbers = [1102, 1009, 1017, 2032, 7015, 1010, next() as u16];
            let number = numbers[(next() % 7) as usize];
            let mut payload = match next() % 6 {
                0 => list(&[next() >> (next() % 64), 502]).1,
                1 => attribute(bench.world.uid, next() % 40, next()).1,
                2 => deposit(next()).1,
                _ => (0..next() % 60).map(|_| next() as u8).collect(),
            };
            if next() % 3 == 0 && !payload.is_empty() {
                let at = next() as usize % payload.len();
                payload[at] ^= next() as u8;
            }
            match next() % 8 {
                0 => ring::put(&bench.memory, &bench.ring.raw(&payload)),
                _ => bench.say((number, payload)),
            }
        }
        let source = bench.world.source();
        let time = T + bench.now / 1_000;
        bench
            .follower
            .step(bench.now, time, &source, &bench.memory, &bench.books);
        bench.now += 100;
        read += u32::from(bench.follower.shown().state == State::Reading);
        if bench.follower.shown().state == State::Stopped {
            bench.world.uid += 1;
        }
    }
    assert!(read > 2_500, "{read}");
    assert!(bench.json().contains("Alpha"));
}

/// A search that never ends.
struct Endless;

impl Searcher for Endless {
    fn begin(&mut self, _search: Search) {}

    fn outcome(&mut self) -> Option<Option<u64>> {
        None
    }
}

#[test]
fn the_looks_go_on_during_a_search() {
    let mut bench = bench();
    for second in 0..30 {
        bench.world.silver = 600_000 + second;
        let source = bench.world.source();
        for _ in 0..10 {
            let (now, time) = (bench.now, T + second);
            let (memory, books) = (&bench.memory, &bench.books);
            let follower = &mut bench.follower;
            follower.step_with(now, time, &source, memory, &mut Endless, books);
            bench.now += 100;
        }
        let told = second == 0 || bench.json().contains(&bench.world.silver.to_string());
        assert!(told, "{second}: {}", bench.json());
    }
    assert_eq!(bench.follower.shown().ring, None);
}

#[test]
fn messages_after_character_left_nobodys() {
    let mut bench = bench();
    bench.follow(3);
    bench.world.level = 0;
    bench.say(gold(777_001));
    bench.follow(2);
    assert_eq!(bench.follower.shown().state, State::NoCharacter);
    assert!(!bench.json().contains("777001"), "{}", bench.json());
    // They come back, and their messages count again.
    bench.world.level = 70;
    bench.follow(2);
    bench.say(gold(777_002));
    bench.follow(1);
    assert!(bench.json().contains("777002"));
}
