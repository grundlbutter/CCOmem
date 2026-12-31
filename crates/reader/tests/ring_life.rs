//! The life of a receive buffer, over made-up memory and a scripted clock.

#[path = "common/ring.rs"]
mod ring;

use ccomem_core::mem::testkit::FakeMemory;
use ccomem_reader::ring_life::{Heard, RingLife, Search, Searcher};
use ccomem_reader::ring_life::{AFTER_LEAVING, MOST_RETIRED, WAITS};
use ring::{gold, FakeRing, HISTORY};

const BLOCK: u64 = 0x2000_0000;

/// Steps ten times a second, from one time up to another that is not included. Gives the times
/// at which the memory was searched: a search asks for the list of the regions.
fn steps(life: &mut RingLife, memory: &FakeMemory, from: u64, to: u64) -> Vec<u64> {
    let mut searched = Vec::new();
    for now in (from..to).step_by(100) {
        let before = memory.listings();
        life.step(now, true, memory);
        if memory.listings() > before {
            searched.push(now);
        }
    }
    searched
}

fn say(ring: &mut FakeRing, memory: &FakeMemory, amount: u64) {
    let (number, payload) = gold(amount);
    ring.say(memory, number, &payload);
}

#[test]
fn it_is_found_and_read() {
    let memory = FakeMemory::new();
    let mut ring = FakeRing::lay(&memory, BLOCK);
    let mut life = RingLife::new();
    let first = life.step(0, true, &memory);
    assert!(first.missed && life.found());
    assert_eq!(first.frames.len(), HISTORY);
    assert!(first.frames.iter().all(|frame| frame.backlog));
    assert_eq!(life.step(100, true, &memory), Heard::default());
    say(&mut ring, &memory, 5);
    say(&mut ring, &memory, 6);
    let heard = life.step(200, true, &memory);
    assert!(!heard.missed);
    let numbers: Vec<_> = heard
        .frames
        .iter()
        .map(|one| (one.number, one.backlog))
        .collect();
    assert_eq!(numbers, [(1009, false), (1009, false)]);
}

#[test]
fn it_is_retired_after_25_silent_seconds() {
    let memory = FakeMemory::new();
    let mut ring = FakeRing::lay(&memory, BLOCK);
    let mut life = RingLife::new();
    assert_eq!(steps(&mut life, &memory, 0, 25_000), [0]);
    assert!(life.found());
    assert!(life.step(25_000, true, &memory).missed);
    assert!(!life.found());
    // It is passed over while its write position stays, and the looks for it become fewer.
    let searched = steps(&mut life, &memory, 25_100, 230_000);
    let mut expected = vec![25_100];
    for wait in [WAITS[0], WAITS[1], WAITS[2], WAITS[3], WAITS[3]] {
        expected.push(expected.last().unwrap() + wait);
    }
    assert_eq!(searched, expected);
    // Something arrives, so it is taken again.
    say(&mut ring, &memory, 5);
    steps(&mut life, &memory, 230_000, 280_000);
    assert!(life.found());
}

#[test]
fn a_quiet_one_is_checked_every_5_seconds() {
    let memory = FakeMemory::new();
    FakeRing::lay(&memory, BLOCK);
    let mut life = RingLife::new();
    let mut checked = Vec::new();
    for now in (0..25_000).step_by(100) {
        memory.clear_log();
        life.step(now, true, &memory);
        // A poll that finds nothing new reads one number. A check reads more.
        if now > 0 && memory.reads().len() > 1 {
            checked.push(now);
        }
    }
    assert_eq!(checked, [15_000, 20_000]);
    // One whose numbers no longer fit is given up at the next check, and not before.
    let memory = FakeMemory::new();
    let ring = FakeRing::lay(&memory, BLOCK);
    let mut life = RingLife::new();
    steps(&mut life, &memory, 0, 15_100);
    memory.write(ring.start - 4, &[9]);
    steps(&mut life, &memory, 15_100, 20_000);
    assert!(life.found());
    assert!(life.step(20_000, true, &memory).missed);
    assert!(!life.found());
}

#[test]
fn sixteen_retired_ones_are_remembered() {
    let memory = FakeMemory::new();
    let mut life = RingLife::new();
    let mut now = 0;
    // One after another is found, falls silent and is retired. The older ones are still there.
    for number in 0..=MOST_RETIRED as u64 {
        FakeRing::lay(&memory, BLOCK + number * 0x10_0000);
        while !life.found() {
            life.step(now, true, &memory);
            now += 100;
        }
        while life.found() {
            life.step(now, true, &memory);
            now += 100;
        }
    }
    // The seventeenth pushed the first one out, so that one is found again.
    while !life.found() {
        life.step(now, true, &memory);
        now += 100;
    }
    memory.clear_log();
    life.step(now, true, &memory);
    let (first, _) = memory.reads()[0];
    assert_eq!(first, BLOCK + 0x40 + 0x1_000C);
    assert_eq!(MOST_RETIRED, 16);
}

#[test]
fn no_search_right_after_a_character_left() {
    let memory = FakeMemory::new();
    let mut life = RingLife::new();
    // Nobody is in the world yet, so nothing is looked for.
    life.step(0, false, &memory);
    assert_eq!(memory.listings(), 0);
    steps(&mut life, &memory, 100, 200);
    assert_eq!(memory.listings(), 1);
    // The next one is due at 10,100. They leave at 9,000 and are back at once.
    life.step(9_000, false, &memory);
    FakeRing::lay(&memory, BLOCK);
    assert_eq!(
        steps(&mut life, &memory, 9_100, 20_000),
        [9_000 + AFTER_LEAVING]
    );
    assert_eq!(AFTER_LEAVING, 5_000);
}

#[test]
fn a_write_position_out_of_range_ends_it() {
    let memory = FakeMemory::new();
    let ring = FakeRing::lay(&memory, BLOCK);
    let mut life = RingLife::new();
    life.step(0, true, &memory);
    memory.write(ring.start + 0x1_000C, &[0xFF; 8]);
    assert!(life.step(100, true, &memory).missed);
    assert!(!life.found());
    // One that was let go is found again where it was, without a search.
    let memory = FakeMemory::new();
    FakeRing::lay(&memory, BLOCK);
    let mut life = RingLife::new();
    life.step(0, true, &memory);
    life.let_go();
    memory.clear_log();
    let listings = memory.listings();
    assert_eq!(life.step(100, true, &memory).frames.len(), HISTORY);
    assert_eq!(memory.listings(), listings);
}

#[test]
fn a_client_that_is_gone_ends_nothing() {
    let memory = FakeMemory::new();
    let mut ring = FakeRing::lay(&memory, BLOCK);
    let mut life = RingLife::new();
    life.step(0, true, &memory);
    memory.set_gone(true);
    assert_eq!(life.step(100, true, &memory), Heard::default());
    memory.set_gone(false);
    say(&mut ring, &memory, 5);
    assert_eq!(life.step(200, true, &memory).frames.len(), 1);
}

/// A search that is over when the test says so.
#[derive(Default)]
struct Slow {
    search: Option<Search>,
    found: Option<Option<u64>>,
    begun: u32,
}

impl Searcher for Slow {
    fn begin(&mut self, search: Search) {
        assert!(self.search.is_none(), "one at a time");
        self.search = Some(search);
        self.begun += 1;
    }

    fn outcome(&mut self) -> Option<Option<u64>> {
        self.found.take()
    }
}

impl Slow {
    fn finish(&mut self, memory: &FakeMemory) {
        self.found = Some(self.search.take().unwrap().run(memory));
    }
}

#[test]
fn what_a_long_search_found_is_not_retired_at_once() {
    let memory = FakeMemory::new();
    let mut ring = FakeRing::lay(&memory, BLOCK);
    let (mut life, mut slow) = (RingLife::new(), Slow::default());
    for now in (0..40_000).step_by(100) {
        assert_eq!(
            life.step_with(now, true, &memory, &mut slow),
            Heard::default()
        );
    }
    assert_eq!((slow.begun, memory.reads().len()), (1, 0));
    slow.finish(&memory);
    let first = life.step_with(40_000, true, &memory, &mut slow);
    assert!(first.missed && first.frames.len() == HISTORY);
    for now in (40_100..64_900).step_by(100) {
        life.step_with(now, true, &memory, &mut slow);
        assert!(life.found(), "{now}");
    }
    say(&mut ring, &memory, 5);
    let heard = life.step_with(64_900, true, &memory, &mut slow);
    assert_eq!((heard.frames.len(), slow.begun), (1, 1));
}

#[test]
fn a_search_is_given_up_when_nobody_wants_it() {
    for leaves in [true, false] {
        let memory = FakeMemory::new();
        FakeRing::lay(&memory, BLOCK);
        let (mut life, mut slow) = (RingLife::new(), Slow::default());
        life.step_with(0, true, &memory, &mut slow);
        if leaves {
            life.step_with(100, false, &memory, &mut slow);
        } else {
            life.let_go();
        }
        // It reads nothing more, and no second one begins before it is over.
        life.step_with(200, true, &memory, &mut slow);
        assert_eq!(slow.begun, 1);
        slow.finish(&memory);
        assert_eq!((memory.reads().len(), memory.listings()), (0, 0));
        for now in (300..6_000).step_by(100) {
            life.step_with(now, true, &memory, &mut slow);
        }
        assert_eq!(slow.begun, 2);
        slow.finish(&memory);
        life.step_with(6_000, true, &memory, &mut slow);
        assert!(life.found());
    }
}
