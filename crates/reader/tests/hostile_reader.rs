//! Attacks on the whole of the reader: a made-up client that says anything, a crash at a bad
//! moment, two requests at once, and a look at the memory that the reader gives back.

#[path = "common/game.rs"]
mod game;
#[path = "common/ring.rs"]
mod ring;

use ccomem_core::book::{Seen, MAX_CHARACTERS};
use ccomem_core::builds::{all, Way};
use ccomem_core::kinds::Event;
use ccomem_core::mem::testkit::FakeMemory;
use ccomem_core::mem::Memory;
use ccomem_core::source::testkit::{FakeSource, World, WorldItem};
use ccomem_core::source::Source;
use ccomem_reader::books::Books;
use ccomem_reader::client::{ClientLooks, State, STEP_MOST};
use ccomem_reader::follow::Follower;
use ccomem_reader::ops::{DataPipe, Reader};
use ccomem_reader::request::parse;
use ccomem_reader::ring_life::RingLife;
use ccomem_reader::source::ProcessMemory;
use ccomem_reader::store::{Sid, Store};
use ccomem_reader::world::{BookSource, World as Table};
use ccomem_reader::Handler;
use ccomem_win_read::{Caller, StopFlag};
use game::{game, open, Folder, SOMEBODY_ELSE};
use ring::{gold, list, FakeRing};
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeSet;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

/// Gives memory out like any program does, and looks through what is given back.
struct Watching;

/// Whether memory that is given back is looked through.
static WATCHES: AtomicBool = AtomicBool::new(false);
/// How many blocks were given back with the mark in them.
static LEFT: AtomicUsize = AtomicUsize::new(0);
/// How many blocks of some size were looked through.
static LOOKED: AtomicUsize = AtomicUsize::new(0);

/// What the made-up game received. No other bytes of this test hold it eight times in a row.
const MARK: u8 = 0xA7;

// SAFETY: every call is passed on to the system's allocator as it came. A block is read only
// before it is given back, and only within its own length.
unsafe impl GlobalAlloc for Watching {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // Zeros, so that a block never holds what an earlier one left.
        // SAFETY: the caller keeps the rules of this call.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        if WATCHES.load(Ordering::Relaxed) && layout.size() >= 8 {
            LOOKED.fetch_add(1, Ordering::Relaxed);
            // SAFETY: the block is still the caller's, and it is as long as the layout says.
            let bytes = unsafe { std::slice::from_raw_parts(block, layout.size()) };
            if bytes.windows(8).any(|part| part == [MARK; 8]) {
                LEFT.fetch_add(1, Ordering::Relaxed);
            }
        }
        // SAFETY: as above.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static MEMORY: Watching = Watching;

const T: u64 = 1_900_000_000;
const ALPHA: u64 = 1_000_101;

fn user() -> Sid {
    Sid::parse("S-1-5-21-1-2-3-1").unwrap()
}

fn books(folder: &Folder) -> Arc<Books> {
    let store = Store::open(&folder.0).unwrap();
    Arc::new(Books::new(&folder.0, store))
}

fn json(books: &Arc<Books>) -> String {
    books.book_json(user().as_str(), &BTreeSet::new())
}

fn seen(uid: u64, name: &str) -> Seen {
    Seen {
        uid,
        name: name.to_string(),
        level: 70,
        silver: Some(5),
        map_id: Some(1002),
        bag: Some(Vec::new()),
        bag_holes: 0,
        worn: None,
        worn_holes: [false; 8],
    }
}

fn enter(books: &Books, uid: u64, name: &str, now: u64) {
    books.look(&user(), 1, &seen(uid, name), now);
    books.look(&user(), 1, &seen(uid, name), now + 1);
}

fn dice() -> impl FnMut() -> u64 {
    let mut any = 0x9E37_79B9_7F4A_7C15_u64;
    move || {
        any ^= any << 13;
        any ^= any >> 7;
        any ^= any << 17;
        any
    }
}

/// The record is read once a second and the messages ten times. A character that comes in
/// between two reads of the record must not have its messages put down for the one before.
#[test]
fn messages_after_a_switch_are_not_for_the_one_before() {
    let folder = Folder::new();
    let books = books(&folder);
    let memory = FakeMemory::new();
    let mut ring = FakeRing::lay(&memory, 0x2000_0000);
    let mut world = World::new(&all()[0]).character(ALPHA, "Alpha", 70, 5);
    world.map_id = 1002;
    let mut follower = Follower::new(Way::StandIn, 1, user());
    let mut now = 0;
    let mut step = |world: &World, now: u64| {
        follower.step(now, T + now / 1_000, &world.source(), &memory, &books);
    };
    for _ in 0..31 {
        step(&world, now);
        now += 100;
    }
    assert!(json(&books).contains("\"Alpha\""));
    // Bravo is in the record, and the server lists Bravo's warehouse.
    let bravo = World::new(&all()[0]).character(1_000_202, "Bravo", 70, 6);
    let mut bravo = bravo;
    bravo.map_id = 1002;
    let (number, payload) = list(&[7_300_001]);
    ring.say(&memory, number, &payload);
    for _ in 0..5 {
        step(&bravo, now);
        now += 100;
    }
    let told = json(&books);
    assert!(
        !told.contains("7300001"),
        "Bravo's warehouse is in Alpha's: {told}"
    );
}

/// DECISIONS B4: where the table names the first 8 bytes of the map object, they must match
/// too, or the client's build is unknown and nothing is read of it.
#[test]
fn another_map_object_makes_the_build_unknown() {
    let mut world = World::new(&all()[0]).character(ALPHA, "Alpha", 70, 5);
    world.map_id = 1002;
    let mut source = world.source();
    let map = world.build.map;
    source.put(world.image_base + u64::from(map.object), &[0x11; 8]);
    let mut looks = ClientLooks::new(Way::Ordinary);
    let learned = looks.step(0, &source).unwrap();
    assert!(learned.state == State::UnknownBuild, "{:?}", learned.state);
}

/// The same for a program image whose header was read and is no header.
#[test]
fn an_image_without_a_signature_is_an_unknown_build() {
    let world = World::new(&all()[0]).character(ALPHA, "Alpha", 70, 5);
    let mut source = world.source();
    source.put(world.image_base + 0x80, b"XXXX");
    let mut looks = ClientLooks::new(Way::Ordinary);
    let learned = looks.step(0, &source).unwrap();
    assert!(learned.state == State::UnknownBuild, "{:?}", learned.state);
}

/// The reader failed after it had written the new file and before it gave it its name.
#[test]
fn skip_also_removes_what_a_crash_left() {
    let folder = Folder::new();
    let first = books(&folder);
    enter(&first, ALPHA, "Alpha", T);
    first.save_all();
    let name = format!("{}.book", user().as_str());
    fs::rename(folder.0.join(&name), folder.0.join(format!("{name}.new"))).unwrap();
    let again = books(&folder);
    assert!(again.set_skip(user().as_str(), ALPHA, true));
    again.save_all();
    for name in folder.names() {
        let bytes = fs::read(folder.0.join(&name)).unwrap();
        let holds = bytes.windows(5).any(|part| part == b"Alpha");
        assert!(!holds, "{name} still has the skipped character");
    }
}

/// Another program holds the file for a moment, so that it cannot be read. That does not make
/// it a damaged one.
#[test]
fn a_file_that_is_busy_for_a_moment_is_not_put_aside() {
    let folder = Folder::new();
    let first = books(&folder);
    enter(&first, ALPHA, "Alpha", T);
    first.save_all();
    let path = folder.0.join(format!("{}.book", user().as_str()));
    let again = books(&folder);
    {
        // It may be renamed and removed meanwhile, but not read.
        let share_delete = 4;
        let mut options = fs::OpenOptions::new();
        let held = options.read(true).share_mode(share_delete).open(&path);
        assert!(held.is_ok());
        json(&again);
    }
    let told = json(&again);
    assert!(told.contains("Alpha"), "{told} {:?}", folder.names());
}

/// DECISIONS B9: when a 65th character comes, the one seen longest ago is dropped.
#[test]
fn a_65th_character_takes_the_place_of_the_oldest() {
    let folder = Folder::new();
    let books = books(&folder);
    let listed = Event::WarehouseListed {
        capacity: Some(60),
        items: Vec::new(),
    };
    for number in 0..=MAX_CHARACTERS as u64 {
        let (uid, now) = (ALPHA + number, T + 100 * number);
        enter(&books, uid, "Alpha", now);
        books.heard(&user(), uid, std::slice::from_ref(&listed), now, Some(1002));
    }
    let told = json(&books);
    let newest = ALPHA + MAX_CHARACTERS as u64;
    assert!(told.contains(&newest.to_string()), "the 65th stayed out");
    assert!(!told.contains(&ALPHA.to_string()), "the oldest stayed");
}

/// One program says skip while another one of the same person says unskip. Whichever is last,
/// the list and the book must agree.
#[test]
fn skip_and_unskip_at_once_agree() {
    let folder = Folder::new();
    let store = Store::open(&folder.0).unwrap();
    let books = Arc::new(Books::new(&folder.0, store.clone()));
    let reader = Reader {
        world: Table::with(Way::StandIn, || Ok(Vec::new()), |_| unreachable!()),
        store: store.clone(),
        books: Box::new(Arc::clone(&books)),
        raw: false,
        stop: StopFlag::new().unwrap(),
    };
    let caller = Caller {
        pid: 1,
        session: 1,
        user_sid: SOMEBODY_ELSE.to_string(),
    };
    let me = Sid::parse(SOMEBODY_ELSE).unwrap();
    let mut apart = 0;
    for round in 0..40 {
        let both = Barrier::new(2);
        std::thread::scope(|scope| {
            for word in ["skip", "unskip"] {
                let (both, reader, caller) = (&both, &reader, &caller);
                scope.spawn(move || {
                    let request = parse(format!("{word} {ALPHA}").as_bytes()).unwrap();
                    both.wait();
                    DataPipe(reader).handle(caller, &request);
                });
            }
        });
        let now = T + 100 * round;
        books.look(&me, 1, &seen(ALPHA, "Alpha"), now);
        books.look(&me, 1, &seen(ALPHA, "Alpha"), now + 1);
        let kept = books
            .book_json(me.as_str(), &BTreeSet::new())
            .contains("Alpha");
        apart += u32::from(kept == store.skipped(&me).contains(&ALPHA));
    }
    assert_eq!(apart, 0, "of 40 times the list and the book disagreed");
}

/// Worlds in which any eight bytes were replaced: by an address of the same world, so that
/// records and lists lead to themselves and to each other, by a number at an edge, or by
/// anything. Each step asks for no more than its bound.
#[test]
fn worlds_that_lead_to_themselves_stay_within_the_bound() {
    let mut next = dice();
    let (mut read, mut most) = (0, 0);
    for round in 0..1_500_u64 {
        let build = &all()[(next() % 3) as usize];
        let mut world = World::new(build).character(ALPHA, "Alpha", 70, 5);
        world.map_id = 1002;
        let item = |uid| WorldItem {
            uid,
            type_id: 1_088_000,
            legendary: 1,
            legendary_mark: 1,
            ..WorldItem::default()
        };
        world.bag = (0..next() % 70)
            .map(|number| item(7_000 + number))
            .collect();
        world.worn = std::array::from_fn(|place| Some(item(8_000 + place as u64)));
        let mut source: FakeSource = world.source();
        let blocks = world.blocks();
        for _ in 0..next() % 5 {
            let (addr, bytes) = &blocks[next() as usize % blocks.len()];
            let at = addr + ((next() % bytes.len().max(8) as u64) & !7);
            let edges = [
                0,
                1,
                64,
                65,
                4096,
                4097,
                u64::MAX,
                0x7FFF_FFFF_0000,
                1 << 63,
            ];
            let value = match next() % 3 {
                0 => blocks[next() as usize % blocks.len()].0 + ((next() % 64) & !7),
                1 => edges[next() as usize % edges.len()],
                _ => next(),
            };
            source.put(at, &value.to_le_bytes());
        }
        let way = [Way::StandIn, Way::Ordinary][(round % 2) as usize];
        let mut looks = ClientLooks::new(way);
        for now in [0, 1_000, 2_000] {
            source.count_anew();
            let learned = looks.step(now, &source).unwrap();
            let cost = source.cost();
            assert!(cost.reads <= STEP_MOST.reads && cost.bytes <= STEP_MOST.bytes);
            most = most.max(cost.reads);
            if let Some(seen) = learned.seen {
                read += 1;
                assert!(seen.bag.is_none_or(|bag| bag.len() <= 64));
                assert!(seen.name.len() <= 31 && seen.uid >= 1_000_000 && seen.level < 256);
            }
        }
    }
    assert!(read > 750 && most > 1_000, "{read} {most}");
    assert_eq!(FakeSource::new(0).image_base(), 0);
}

/// A buffer of another process, with its write position at every edge, frames that say they are
/// longer than they are, and holes that come while it is read.
#[test]
fn a_hostile_buffer_ends_nothing() {
    let mut next = dice();
    let mut frames = 0;
    for _ in 0..60 {
        let memory = FakeMemory::new();
        let mut ring = FakeRing::lay(&memory, 0x2000_0000);
        let write_field = ring.start + ccomem_core::ring::RingShape::default().write_field as u64;
        let mut life = RingLife::new();
        for tick in 0..400_u64 {
            match next() % 12 {
                0 => {
                    let edges = [0, 1, 0xFFFF, 0x1_0000, u64::MAX, 1 << 63, next()];
                    let write = edges[next() as usize % edges.len()];
                    memory.write(write_field, &write.to_le_bytes());
                }
                1 => ring::put(&memory, &ring.raw(&[0xFF; 9])),
                2 => ring::put(&memory, &ring.raw(&[0xFF, 0xFF, 0x51, 0x04, 1, 2])),
                3 => {
                    let at = ring.start + next() % 0x1_0000;
                    memory.write(at, &next().to_le_bytes());
                }
                _ => {
                    let (number, payload) = gold(next() % 1_000);
                    ring.say(&memory, number, &payload);
                }
            }
            if next() % 300 == 0 {
                memory.unmap(ring.start);
                ring = FakeRing::lay(&memory, 0x2000_0000);
            }
            frames += life.step(tick * 700, true, &memory).frames.len();
        }
    }
    assert!(frames > 1_000, "{frames}");
}

/// What the reader copied out of a game's receive buffer is zeros before its memory is given
/// back: while it searches and reads, and after a read of which Windows gave only a part.
#[test]
fn nothing_received_is_left_in_freed_memory() {
    let mut game = game();
    let block = game.alloc(ring::BLOCK);
    let (mut ring, mut writes) = FakeRing::new(block);
    writes.extend(ring.push(1004, &[MARK; 600]));
    for (addr, bytes) in writes.iter().filter(|(_, bytes)| !bytes.is_empty()) {
        game.write(*addr, bytes);
    }
    let edge = game.alloc(4096);
    game.write(edge, &[MARK; 4096]);
    let process = open(&game);
    let goes_on = || false;
    let memory = ProcessMemory::new(&process, &goes_on);
    let more = ring.push(1004, &[MARK; 700]);
    let mut life = RingLife::new();

    WATCHES.store(true, Ordering::SeqCst);
    let first = life.step(0, true, &memory);
    let found = life.found();
    WATCHES.store(false, Ordering::SeqCst);
    for (addr, bytes) in more.iter().filter(|(_, bytes)| !bytes.is_empty()) {
        game.write(*addr, bytes);
    }
    WATCHES.store(true, Ordering::SeqCst);
    let second = life.step(100, true, &memory);
    let live = second.frames.iter().filter(|frame| !frame.backlog).count();
    drop((first, second, life));
    // A read that goes past the end of what is there.
    let failed = memory.read(edge, 0x1_0000).is_err();
    WATCHES.store(false, Ordering::SeqCst);

    assert!(found && live == 1 && failed);
    assert!(LOOKED.load(Ordering::SeqCst) > 10);
    assert_eq!(LEFT.load(Ordering::SeqCst), 0, "blocks with the mark");
}
