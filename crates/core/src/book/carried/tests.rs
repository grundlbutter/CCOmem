//! Tests of the looks at memory and of their guards. Characters, items and
//! numbers are made up.

use super::*;
use crate::book::MAX_CHARACTERS;
use crate::kinds::Treasure;

const ALPHA: u64 = 3_300_417;
const BRAVO: u64 = 3_300_985;
const CHARLIE: u64 = 3_301_122;

/// The time of a test's first look.
const T: u64 = 1_900_000_000;

fn record(uid: u64) -> ItemRec {
    ItemRec {
        uid,
        kind: uid.saturating_add(480_000),
        plus: uid % 9,
        dura: 700,
        max_dura: 900,
        socket1: 255,
        socket2: 0,
        enchant: 3,
        legendary: 0,
        effect: 0,
    }
}

fn records(uids: &[u64]) -> Vec<ItemRec> {
    uids.iter().map(|&uid| record(uid)).collect()
}

/// A look that shows who it is and nothing else.
fn who(uid: u64, name: &str, level: u32) -> Seen {
    Seen {
        uid,
        name: name.to_owned(),
        level,
        silver: None,
        map_id: None,
        bag: None,
        bag_holes: 0,
        worn: None,
        worn_holes: [false; WORN_PLACES],
    }
}

/// Alpha, with these items in the bag.
fn bag(uids: &[u64]) -> Seen {
    Seen {
        bag: Some(records(uids)),
        ..who(ALPHA, "Alpha", 70)
    }
}

fn bag_with_holes(uids: &[u64], holes: usize) -> Seen {
    Seen {
        bag_holes: holes,
        ..bag(uids)
    }
}

/// Alpha, with this much silver.
fn silver(amount: u64) -> Seen {
    Seen {
        silver: Some(amount),
        ..who(ALPHA, "Alpha", 70)
    }
}

/// Alpha, with these worn pieces, 0 for an empty place, and nothing in the
/// bag but `in_bag`.
fn worn(uids: [u64; WORN_PLACES], in_bag: &[u64]) -> Seen {
    Seen {
        worn: Some(uids.map(|uid| (uid != 0).then(|| record(uid)))),
        ..bag(in_bag)
    }
}

/// A book that let Alpha in with this look, at `T - 2` and `T`.
fn book_after(seen: &Seen) -> Book {
    let mut book = Book::new();
    assert!(!book.look(seen, T - 2));
    assert!(book.look(seen, T));
    assert_eq!(book.rev(), 1);
    book
}

fn says(book: &mut Book, event: Event, now: u64) {
    let rev = book.rev();
    book.feed(ALPHA, &[event], now, None, false);
    assert_eq!(book.rev(), rev);
}

fn alpha(book: &Book) -> &Character {
    book.character(ALPHA).expect("Alpha is in the book")
}

/// The ids in Alpha's bag, and the bag's time.
fn bag_of(book: &Book) -> (Vec<u64>, u64) {
    let bag = alpha(book).bag().expect("a bag is kept");
    (bag.items.iter().map(|item| item.uid).collect(), bag.ts)
}

fn silver_of(book: &Book) -> (u64, u64) {
    let silver = alpha(book).silver().expect("silver is kept");
    (silver.amount, silver.ts)
}

/// The ids of what Alpha wears, 0 for an empty place, and the time.
fn worn_of(book: &Book) -> ([u64; WORN_PLACES], u64) {
    let worn = alpha(book).worn().expect("worn pieces are kept");
    let uids = worn.pieces.map(|piece| piece.map_or(0, |p| p.item.uid));
    (uids, worn.ts)
}

/// Looks every 2 seconds from `from` to `to`, both included. The answer says
/// at which times the content changed.
fn looks(book: &mut Book, seen: &Seen, from: u64, to: u64) -> Vec<u64> {
    let times = (from..=to).step_by(2);
    times.filter(|&now| book.look(seen, now)).collect()
}

// ---- Who comes in ----

#[test]
fn two_looks_that_agree_let_a_character_in() {
    let mut book = Book::new();
    let seen = Seen {
        silver: Some(250),
        ..bag(&[31, 32])
    };
    assert!(!book.look(&seen, T));
    assert_eq!((book.characters().count(), book.rev()), (0, 0));
    assert!(book.look(&seen, T + 2));
    assert_eq!((book.characters().count(), book.rev()), (1, 1));
    let alpha = alpha(&book);
    assert_eq!(
        (alpha.uid(), alpha.name(), alpha.level(), alpha.seen()),
        (ALPHA, "Alpha", 70, T + 2)
    );
    // The things of the second look came in with it.
    assert_eq!(bag_of(&book), (vec![31, 32], T + 2));
    assert_eq!(silver_of(&book), (250, T + 2));
    assert_eq!(alpha.worn(), None);
}

#[test]
fn looks_that_let_nobody_in() {
    let first = who(ALPHA, "Alpha", 70);
    let others = [
        who(BRAVO, "Alpha", 70),
        who(ALPHA, "Bravo", 70),
        who(ALPHA, "Alpha", 71),
        who(ALPHA, "Alpha", 0),
        who(ALPHA, "", 70),
    ];
    for other in others {
        let mut book = Book::new();
        assert!(!book.look(&first, T));
        assert!(!book.look(&other, T + 2), "{other:?}");
        assert!(!book.look(&first, T + 4), "{other:?}");
        assert_eq!(book.characters().count(), 0);
        assert!(book.look(&first, T + 6), "{other:?}");
        assert_eq!(book.characters().count(), 1);
    }
    // A look at a character that is in the book comes in between as well.
    let mut book = book_after(&first);
    let bravo = who(BRAVO, "Bravo", 20);
    for step in 0..5 {
        assert!(!book.look(&bravo, T + 2 + 4 * step));
        assert!(!book.look(&first, T + 4 + 4 * step));
    }
}

#[test]
fn each_client_has_its_own_row_of_looks() {
    let mut book = Book::new();
    let (alpha, bravo) = (who(ALPHA, "Alpha", 70), who(BRAVO, "Bravo", 20));
    assert!(!book.look_from(11, &alpha, T));
    assert!(!book.look_from(12, &bravo, T));
    // The same character on another client is not the second look.
    assert!(!book.look_from(13, &alpha, T + 1));
    assert!(book.look_from(11, &alpha, T + 2));
    assert!(book.look_from(12, &bravo, T + 2));

    // A client that is gone takes its first look along.
    let charlie = who(CHARLIE, "Charlie", 44);
    assert!(!book.look_from(11, &charlie, T + 4));
    book.client_gone(CHARLIE);
    assert!(!book.look_from(11, &charlie, T + 6));
    assert!(book.look_from(11, &charlie, T + 8));
}

#[test]
fn few_first_looks_wait() {
    let mut book = Book::new();
    for client in 0..1_000 {
        book.look_from(client, &who(ALPHA, "Alpha", 70), T + u64::from(client));
        assert!(book.last_looks.len() <= MAX_LAST_LOOKS);
    }
    // The newest ones wait, the oldest ones left.
    assert!(!book.look_from(5, &who(ALPHA, "Alpha", 70), T + 1_000));
    assert!(book.look_from(999, &who(ALPHA, "Alpha", 70), T + 1_001));
}

#[test]
fn a_look_at_no_character_is_not_believed() {
    let good = Seen {
        silver: Some(250),
        ..bag(&[31])
    };
    let mut book = book_after(&good);
    let before = alpha(&book).clone();
    let bad = [
        (ALPHA, "Alpha", 0),
        (ALPHA, "", 70),
        (ALPHA, "   ", 70),
        (ALPHA, "Al\u{1}pha", 70),
        (ALPHA, "Alpha\n", 70),
        (ALPHA, "a name of more than 32 characters", 70),
        (0, "Alpha", 70),
        (MAX_NUMBER + 1, "Alpha", 70),
        (u64::MAX, "Alpha", 70),
    ];
    for (uid, name, level) in bad {
        let seen = Seen {
            uid,
            name: name.to_owned(),
            level,
            silver: Some(9),
            ..bag(&[77])
        };
        for now in [T + 2, T + 4, T + 6] {
            assert!(!book.look(&seen, now), "{uid} {name:?} {level}");
        }
        // Not even the time of the last good look moved.
        assert_eq!(*alpha(&book), before);
        assert_eq!(book.characters().count(), 1);
    }
}

#[test]
fn who_leaves_for_the_65th_character() {
    // 64 characters, each seen a little later than the one before.
    let full = || {
        let mut book = Book::new();
        for number in 0..64 {
            let seen = who(700_000 + number, "Bravo", 20);
            book.look(&seen, T + number);
            assert!(book.look(&seen, T + number));
        }
        assert_eq!(book.characters().count(), MAX_CHARACTERS);
        book
    };
    let comes = |book: &mut Book| {
        let rev = book.rev();
        book.look(&who(ALPHA, "Alpha", 70), T + 900);
        assert!(book.look(&who(ALPHA, "Alpha", 70), T + 902));
        assert_eq!((book.characters().count(), book.rev()), (64, rev + 1));
        assert!(book.character(ALPHA).is_some());
    };
    let left = |book: &Book| -> Vec<u64> {
        let gone = |uid: &u64| book.character(*uid).is_none();
        (700_000..700_064).filter(gone).collect()
    };

    // With nothing stored, the one that was not seen for the longest time.
    let mut book = full();
    comes(&mut book);
    assert_eq!(left(&book), [700_000]);

    // Those with a warehouse or a bank stay longer.
    let mut book = full();
    let list = Event::WarehouseListed {
        capacity: Some(40),
        items: Vec::new(),
    };
    let said = Event::BankSaid {
        which: Treasure::Meteors,
        total: 5,
    };
    let compose = Event::ComposeBank {
        amounts: Vec::new(),
    };
    for (number, event) in [list.clone(), said, compose].into_iter().enumerate() {
        assert!(book.feed(700_000 + number as u64, &[event], T + 70, Some(1002), false));
    }
    comes(&mut book);
    assert_eq!(left(&book), [700_003]);

    // When all have one, nobody leaves and the new one stays out.
    let mut book = full();
    for uid in 700_000..700_064 {
        book.feed(uid, std::slice::from_ref(&list), T + 70, Some(1002), false);
    }
    let rev = book.rev();
    for now in [T + 900, T + 902, T + 904] {
        assert!(!book.look(&who(ALPHA, "Alpha", 70), now));
    }
    assert_eq!((left(&book), book.rev()), (vec![], rev));
    // Once the person skips one of them, there is room.
    assert!(book.skip(700_005));
    let new = who(ALPHA, "Alpha", 70);
    assert!((906..912).any(|step| book.look(&new, T + step)));
}

/// Two clients show Alpha. The one that came later is believed, until
/// something happens on the other one.
#[test]
fn of_two_clients_the_later_is_believed() {
    let (old, new) = (bag(&[1, 2]), bag(&[3]));
    let mut book = Book::new();
    book.look_from(1, &old, T);
    assert!(book.look_from(1, &old, T + 2));
    assert!(book.look_from(2, &new, T + 4));
    assert!(!book.look_from(1, &old, T + 4));
    // The later one is closed. The other one still shows old things, or
    // closes too.
    book.client_gone(ALPHA);
    let closing = Seen {
        silver: Some(0),
        ..bag(&[])
    };
    for (step, seen) in [&old, &old, &closing, &old].into_iter().enumerate() {
        assert!(!book.look_from(1, seen, T + 6 + 2 * step as u64));
    }
    assert_eq!(bag_of(&book), (vec![3], T + 4));
    // Something new is in its bag: the character plays there.
    assert!(book.look_from(1, &bag(&[1, 2, 4]), T + 20));
    assert_eq!(bag_of(&book).0, [1, 2, 4]);
    // Now the second one is the one that was left open.
    assert!(book.look_from(2, &new, T + 22));
    assert!(!book.look_from(1, &bag(&[1, 2, 4]), T + 22));
    // Another character was on the first one in between.
    book.look_from(1, &who(BRAVO, "Bravo", 20), T + 24);
    assert!(book.look_from(1, &old, T + 26));
    assert_eq!(bag_of(&book).0, [1, 2]);
}

/// A new name on another client than before needs its two looks, and no
/// more. The old client does not bring the old name back.
#[test]
fn a_new_name_on_another_client() {
    let (old, new) = (who(ALPHA, "Alpha", 70), who(ALPHA, "Bravo", 70));
    let mut book = Book::new();
    book.look_from(1, &old, T);
    book.look_from(1, &old, T + 2);
    assert!(!book.look_from(2, &new, T + 4));
    assert!(!book.look_from(1, &old, T + 5));
    assert!(book.look_from(2, &new, T + 6));
    for step in 4..20 {
        assert!(!book.look_from(1, &old, T + 2 * step));
    }
    assert_eq!(alpha(&book).name(), "Bravo");
}

// ---- Names, levels, times, the map ----

#[test]
fn a_rename_needs_two_looks() {
    let mut book = book_after(&silver(250));
    let renamed = Seen {
        name: String::from("Bravo"),
        ..silver(900)
    };
    // Nothing of the first look with another name is taken.
    assert!(!book.look(&renamed, T + 2));
    assert_eq!((alpha(&book).name(), alpha(&book).seen()), ("Alpha", T));
    assert_eq!(silver_of(&book), (250, T));
    assert!(book.look(&renamed, T + 4));
    assert_eq!((alpha(&book).name(), alpha(&book).seen()), ("Bravo", T + 4));
    assert_eq!(silver_of(&book), (900, T + 4));
    assert_eq!((book.characters().count(), book.rev()), (1, 2));
}

#[test]
fn another_name_now_and_then_is_no_rename() {
    let mut book = book_after(&silver(250));
    let named = |name: &str| who(ALPHA, name, 70);
    for name in ["Bravo", "Alpha", "Bravo", "Charlie", "Bravo", "", "Bravo"] {
        assert!(!book.look(&named(name), T + 2), "{name}");
        assert_eq!(alpha(&book).name(), "Alpha");
    }
    // Never to an impossible name, however often it is seen.
    for _ in 0..5 {
        assert!(!book.look(&named("Bra\u{7}vo"), T + 4));
    }
    assert_eq!(alpha(&book).name(), "Alpha");
}

#[test]
fn a_new_level_is_taken_at_once() {
    let mut book = book_after(&silver(250));
    assert!(book.look(&who(ALPHA, "Alpha", 71), T + 2));
    assert_eq!((alpha(&book).level(), book.rev()), (71, 2));
}

#[test]
fn times_move_only_with_a_change() {
    let seen = Seen {
        silver: Some(250),
        ..worn([1, 2, 0, 0, 0, 0, 0, 3], &[31, 32])
    };
    let mut book = book_after(&seen);
    assert_eq!(looks(&mut book, &seen, T + 2, T + 60), []);
    assert_eq!((alpha(&book).seen(), book.rev()), (T + 60, 1));
    assert_eq!(bag_of(&book).1, T);
    assert_eq!(worn_of(&book).1, T);
    assert_eq!(silver_of(&book).1, T);

    // One thing changes. Only its time moves.
    let richer = Seen {
        silver: Some(251),
        ..seen
    };
    assert!(book.look(&richer, T + 62));
    assert_eq!((silver_of(&book), book.rev()), ((251, T + 62), 2));
    assert_eq!((bag_of(&book).1, worn_of(&book).1), (T, T));

    // All of it changes in one look. That is one change of the book.
    let all = Seen {
        silver: Some(9),
        ..worn([1, 2, 5, 0, 0, 0, 0, 3], &[31])
    };
    assert!(book.look(&all, T + 64));
    assert_eq!(book.rev(), 3);
    let times = (bag_of(&book).1, worn_of(&book).1, silver_of(&book).1);
    assert_eq!(times, (T + 64, T + 64, T + 64));

    // A look that reads none of it leaves all of it.
    assert!(!book.look(&who(ALPHA, "Alpha", 70), T + 66));
    assert_eq!(bag_of(&book).0, [31]);
}

#[test]
fn the_last_map_places_a_list() {
    let list = || Event::WarehouseListed {
        capacity: Some(40),
        items: records(&[81]),
    };
    let on = |map: Option<u32>| Seen {
        map_id: map,
        ..who(ALPHA, "Alpha", 70)
    };
    let mut book = book_after(&on(None));
    assert!(!book.feed(ALPHA, &[list()], T, None, false));
    book.look(&on(Some(1002)), T + 2);
    // A look that does not know the map, or shows 0, leaves the last one. So
    // does one that is not believed.
    book.look(&on(None), T + 4);
    book.look(&on(Some(0)), T + 6);
    let unloaded = Seen {
        level: 0,
        ..on(Some(1777))
    };
    book.look(&unloaded, T + 8);
    assert!(book.feed(ALPHA, &[list()], T + 9, None, false));
    // What the caller knows goes first. 0 is no map.
    assert!(book.feed(ALPHA, &[list()], T + 9, Some(1020), false));
    assert!(!book.feed(ALPHA, &[list()], T + 9, Some(0), false));
    let maps: Vec<u32> = alpha(&book).warehouses().map(|(map, _)| map).collect();
    assert_eq!(maps, [1002, 1020]);

    // The map of a client that is gone is no map.
    let mut book = book_after(&on(Some(1002)));
    book.client_gone(ALPHA);
    assert!(!book.feed(ALPHA, &[list()], T + 2, None, false));
}

// ---- The bag ----

#[test]
fn a_bag_changes_at_once() {
    let mut book = book_after(&bag(&[31, 32, 33]));
    assert!(book.look(&bag(&[33]), T + 2));
    assert_eq!(bag_of(&book), (vec![33], T + 2));
    assert!(book.look(&bag(&[33, 34]), T + 4));
    assert_eq!(bag_of(&book), (vec![33, 34], T + 4));
}

#[test]
fn an_item_of_the_bag_is_kept_whole() {
    let legendary = ItemRec {
        legendary: 17,
        effect: 5,
        ..record(31)
    };
    let seen = Seen {
        bag: Some(vec![legendary]),
        ..who(ALPHA, "Alpha", 70)
    };
    let book = book_after(&seen);
    let kept = alpha(&book).bag().expect("a bag is kept").items[0];
    assert_eq!(kept, Item::from(legendary));
    assert_eq!((kept.kind, kept.legendary), (480_031, 17));
}

#[test]
fn a_closing_game_empties_no_bag() {
    let mut book = book_after(&bag(&[31, 32]));
    // Ten minutes of it make no difference.
    assert_eq!(looks(&mut book, &bag(&[]), T + 2, T + 600), []);
    assert_eq!(bag_of(&book), (vec![31, 32], T));
    // The next look with items is taken at once.
    assert!(book.look(&bag(&[32]), T + 602));
    assert_eq!(bag_of(&book), (vec![32], T + 602));
}

#[test]
fn a_bag_that_the_game_emptied_is_stored() {
    let mut book = book_after(&bag(&[31, 32, 33]));
    says(&mut book, Event::BagItemGone { uid: 31 }, T + 1);
    let stored = Event::WarehouseDeposit {
        uid: 32,
        item: Some(record(32)),
    };
    says(&mut book, stored, T + 1);
    // The message named the item by its record alone.
    let stored = Event::WarehouseDeposit {
        uid: 0,
        item: Some(record(33)),
    };
    says(&mut book, stored, T + 2);
    assert!(book.look(&bag(&[]), T + 2));
    assert_eq!(bag_of(&book), (vec![], T + 2));
    // An empty bag stays as it is, and items come at once.
    assert_eq!(looks(&mut book, &bag(&[]), T + 4, T + 40), []);
    assert!(book.look(&bag(&[35]), T + 42));
}

#[test]
fn items_sold_one_by_one() {
    let mut book = book_after(&bag(&[31, 32]));
    says(&mut book, Event::BagItemGone { uid: 31 }, T + 7);
    assert!(book.look(&bag(&[32]), T + 8));
    says(&mut book, Event::BagItemGone { uid: 32 }, T + 15);
    assert!(book.look(&bag(&[]), T + 16));
    assert_eq!(bag_of(&book), (vec![], T + 16));
}

#[test]
fn an_emptying_with_no_word_of_the_game() {
    let gone = |uid| Event::BagItemGone { uid };
    // One item of two.
    let mut book = book_after(&bag(&[31, 32]));
    says(&mut book, gone(31), T + 1);
    assert_eq!(looks(&mut book, &bag(&[]), T + 2, T + 30), []);
    // The other one only in the backlog.
    book.feed(ALPHA, &[gone(32)], T + 31, None, true);
    assert_eq!(looks(&mut book, &bag(&[]), T + 32, T + 40), []);
    assert_eq!(bag_of(&book), (vec![31, 32], T));
    // Said at last: what was said since the last look with items counts,
    // however long ago.
    says(&mut book, gone(32), T + 41);
    assert!(book.look(&bag(&[]), T + 42));

    // What was said before a later look with the item does not count.
    let mut book = book_after(&bag(&[31]));
    says(&mut book, gone(31), T + 1);
    assert_eq!(looks(&mut book, &bag(&[31]), T + 2, T + 8), []);
    assert_eq!(looks(&mut book, &bag(&[]), T + 10, T + 30), []);

    // Put into the warehouse and taken out of it again: it is in the bag.
    let mut book = book_after(&bag(&[31]));
    let stored = Event::WarehouseDeposit {
        uid: 31,
        item: None,
    };
    says(&mut book, stored, T + 1);
    says(&mut book, Event::WarehouseWithdraw { uid: 31 }, T + 1);
    assert_eq!(looks(&mut book, &bag(&[]), T + 2, T + 30), []);

    // What a client that is gone had said does not count for the next one.
    let mut book = book_after(&bag(&[31]));
    says(&mut book, gone(31), T + 1);
    book.client_gone(ALPHA);
    assert_eq!(looks(&mut book, &bag(&[]), T + 2, T + 30), []);
}

#[test]
fn a_look_may_lag_behind_a_message() {
    let mut book = book_after(&Seen {
        silver: Some(250),
        ..bag(&[31])
    });
    says(&mut book, Event::BagItemGone { uid: 31 }, T + 2);
    says(&mut book, Event::Silver { amount: 0 }, T + 2);
    let still = Seen {
        silver: Some(250),
        ..bag(&[31])
    };
    assert!(!book.look(&still, T + 2));
    assert!(!book.look(&still, T + 4));
    let none = Seen {
        silver: Some(0),
        ..bag(&[])
    };
    assert!(book.look(&none, T + 5));
    assert_eq!(bag_of(&book), (vec![], T + 5));
    assert_eq!(silver_of(&book), (0, T + 5));
}

#[test]
fn the_items_that_left_are_few() {
    let kept: Vec<u64> = (1..=64).collect();
    let mut book = book_after(&bag(&kept));
    // First every item of the kept bag, then many others at the same time.
    for uid in (1..=64).chain(1_000..3_000) {
        says(&mut book, Event::BagItemGone { uid }, T + 1);
        assert!(alpha(&book).notes.gone.len() <= MAX_GONE);
    }
    // Later the others are forgotten. Those of the kept bag are not.
    says(&mut book, Event::BagItemGone { uid: 5_000 }, T + 9);
    assert_eq!(alpha(&book).notes.gone.len(), 65);
    assert!(book.look(&bag(&[]), T + 10));
    assert_eq!(bag_of(&book).0, []);
}

#[test]
fn a_first_bag_is_stored_as_it_is() {
    // Empty, because nothing is kept that it would take the place of.
    assert_eq!(bag_of(&book_after(&bag(&[]))), (vec![], T));
    // With a hole, at once. A record without an id is a hole too.
    assert_eq!(bag_of(&book_after(&bag_with_holes(&[31], 1))).0, [31]);
    assert_eq!(bag_of(&book_after(&bag(&[0, 31]))).0, [31]);
}

#[test]
fn a_bag_with_holes_waits_for_10_seconds() {
    let mut book = book_after(&bag(&[31, 32]));
    let holed = bag_with_holes(&[32], 1);
    for second in 1..=10 {
        // The first look at T + 1, and the last one 9 seconds after it.
        assert!(!book.look(&holed, T + second), "{second}");
    }
    assert_eq!(bag_of(&book), (vec![31, 32], T));
    assert!(book.look(&holed, T + 11));
    assert_eq!(bag_of(&book), (vec![32], T + 11));
}

#[test]
fn the_wait_for_a_bag_begins_again() {
    let holed = bag_with_holes(&[32], 1);
    // The bag shows something else, or another number of holes, or could not
    // be read at all, or no character was there, or another client's looks
    // showed another name.
    let breaks = [
        bag(&[31, 32]),
        bag_with_holes(&[33], 1),
        bag_with_holes(&[32], 2),
        who(ALPHA, "Alpha", 70),
        who(ALPHA, "Alpha", 0),
        who(ALPHA, "Bravo", 70),
    ];
    for other in breaks {
        let mut book = book_after(&bag(&[31, 32]));
        assert_eq!(looks(&mut book, &holed, T + 2, T + 10), []);
        assert!(!book.look(&other, T + 11));
        assert_eq!(looks(&mut book, &holed, T + 12, T + 40), [T + 22]);
    }
    // A break of 10 seconds, a clock that goes back, a closed client.
    let mut book = book_after(&bag(&[31, 32]));
    assert!(!book.look(&holed, T + 2));
    assert!(!book.look(&holed, T + 12));
    assert!(!book.look(&holed, T + 13));
    assert!(!book.look(&holed, T - 500));
    assert_eq!(looks(&mut book, &holed, T - 498, T - 492), []);
    book.client_gone(ALPHA);
    assert_eq!(looks(&mut book, &holed, T - 491, T - 482), []);
    assert_eq!(bag_of(&book).0, [31, 32]);
}

#[test]
fn holes_alone_do_not_empty_a_bag() {
    let mut book = book_after(&bag(&[31, 32]));
    assert_eq!(looks(&mut book, &bag_with_holes(&[], 2), T + 2, T + 60), []);
    assert_eq!(bag_of(&book).0, [31, 32]);
}

#[test]
fn a_bag_is_64_items_at_most() {
    let uids: Vec<u64> = (1..=70).collect();
    let mut book = book_after(&bag(&uids));
    assert_eq!(bag_of(&book).0, uids[..64]);
    assert!(!book.look(&bag(&uids[..65]), T + 2));
}

#[test]
fn a_number_too_large_is_as_not_read() {
    let mut book = book_after(&Seen {
        silver: Some(MAX_NUMBER),
        ..worn([1; WORN_PLACES], &[31])
    });
    assert_eq!(silver_of(&book).0, MAX_NUMBER);
    let large = ItemRec {
        effect: MAX_NUMBER + 1,
        ..record(9)
    };
    let mut pieces = [Some(record(1)); WORN_PLACES];
    pieces[2] = Some(large);
    let seen = Seen {
        silver: Some(MAX_NUMBER + 1),
        bag: Some(vec![record(31), large]),
        worn: Some(pieces),
        ..who(ALPHA, "Alpha", 70)
    };
    assert_eq!(looks(&mut book, &seen, T + 2, T + 30), []);
}

// ---- The silver ----

#[test]
fn silver_0_without_the_games_word() {
    let mut book = book_after(&silver(250));
    assert_eq!(looks(&mut book, &silver(0), T + 2, T + 600), []);
    // A word in the backlog does not count, and neither does another amount.
    book.feed(ALPHA, &[Event::Silver { amount: 0 }], T + 601, None, true);
    assert_eq!(looks(&mut book, &silver(0), T + 602, T + 610), []);
    says(&mut book, Event::Silver { amount: 40 }, T + 611);
    assert_eq!(looks(&mut book, &silver(0), T + 612, T + 620), []);
    assert_eq!(silver_of(&book), (250, T));
    // Silver above 0 is taken at once.
    assert!(book.look(&silver(3), T + 622));
    assert_eq!(silver_of(&book), (3, T + 622));
}

#[test]
fn silver_0_that_the_game_said_is_stored() {
    let mut book = book_after(&silver(250));
    says(&mut book, Event::Silver { amount: 0 }, T + 1);
    assert!(book.look(&silver(0), T + 2));
    assert_eq!(silver_of(&book), (0, T + 2));
    assert!(!book.look(&silver(0), T + 4));
}

#[test]
fn only_the_last_word_on_silver_counts() {
    // 0 was said, and then something else.
    let mut book = book_after(&silver(250));
    says(&mut book, Event::Silver { amount: 0 }, T + 1);
    says(&mut book, Event::Silver { amount: 7 }, T + 1);
    assert_eq!(looks(&mut book, &silver(0), T + 2, T + 30), []);
    // 0 was said, and then the character had silver again.
    let mut book = book_after(&silver(250));
    says(&mut book, Event::Silver { amount: 0 }, T + 1);
    assert_eq!(looks(&mut book, &silver(250), T + 2, T + 6), []);
    assert_eq!(looks(&mut book, &silver(0), T + 8, T + 30), []);
    // 0 was said on a client that is gone.
    let mut book = book_after(&silver(250));
    says(&mut book, Event::Silver { amount: 0 }, T + 1);
    book.client_gone(ALPHA);
    assert_eq!(looks(&mut book, &silver(0), T + 2, T + 30), []);
}

#[test]
fn a_first_silver_of_0_is_stored() {
    assert_eq!(silver_of(&book_after(&silver(0))), (0, T));
}

// ---- The worn pieces ----

#[test]
fn worn_pieces_are_kept_by_their_places() {
    let mut seen = worn([1, 0, 3, 0, 0, 6, 0, 8], &[]);
    if let Some(Some(piece)) = seen.worn.as_mut().map(|worn| worn[2].as_mut()) {
        (piece.effect, piece.legendary) = (203, 12);
    }
    let book = book_after(&seen);
    assert_eq!(worn_of(&book), ([1, 0, 3, 0, 0, 6, 0, 8], T));
    let pieces = alpha(&book).worn().expect("worn pieces are kept").pieces;
    let armor = pieces[2].expect("the armor is worn");
    assert_eq!((armor.effect, armor.item.legendary), (203, 12));
}

#[test]
fn worn_places_with_a_hole() {
    let mut book = book_after(&worn([1, 2, 0, 0, 0, 0, 0, 0], &[]));
    let mut seen = worn([0, 0, 0, 4, 0, 0, 0, 0], &[2]);
    seen.worn_holes[0] = true;
    assert!(book.look(&seen, T + 2));
    // The first place keeps its piece. The second is empty now.
    assert_eq!(worn_of(&book).0, [1, 0, 0, 4, 0, 0, 0, 0]);
    // A record without a type is a hole as well.
    let mut seen = worn([1, 0, 0, 5, 0, 0, 0, 0], &[4]);
    if let Some(Some(piece)) = seen.worn.as_mut().map(|worn| worn[0].as_mut()) {
        piece.kind = 0;
    }
    assert!(book.look(&seen, T + 4));
    assert_eq!(worn_of(&book).0, [1, 0, 0, 5, 0, 0, 0, 0]);
    // The book has no piece for the seventh place, so it cannot say what is
    // there. Nothing of the look at the worn pieces is taken.
    let mut seen = worn([1, 0, 0, 6, 0, 0, 0, 0], &[4, 5]);
    seen.worn_holes[6] = true;
    assert_eq!(looks(&mut book, &seen, T + 6, T + 30), [T + 6]);
    assert_eq!(bag_of(&book).0, [4, 5]);
    assert_eq!(worn_of(&book), ([1, 0, 0, 5, 0, 0, 0, 0], T + 4));
}

#[test]
fn a_piece_taken_off_is_in_the_bag() {
    let mut book = book_after(&worn([1, 2, 0, 0, 0, 0, 0, 0], &[]));
    assert!(book.look(&worn([5, 2, 0, 0, 0, 0, 0, 0], &[1]), T + 2));
    assert!(book.look(&worn([5, 0, 0, 0, 0, 0, 0, 0], &[1, 2]), T + 4));
    // The last piece too.
    assert!(book.look(&worn([0; 8], &[1, 2, 5]), T + 6));
    assert_eq!(worn_of(&book), ([0; 8], T + 6));
}

#[test]
fn worn_pieces_that_are_suddenly_gone() {
    // Some are gone, and they are not in the bag: 10 seconds.
    let mut book = book_after(&worn([1, 2, 0, 0, 0, 0, 0, 0], &[31]));
    let less = worn([1, 0, 0, 0, 0, 0, 0, 0], &[31]);
    assert_eq!(looks(&mut book, &less, T + 2, T + 30), [T + 12]);
    assert_eq!(worn_of(&book), ([1, 0, 0, 0, 0, 0, 0, 0], T + 12));
    // All are gone: never.
    let none = worn([0; 8], &[31]);
    assert_eq!(looks(&mut book, &none, T + 32, T + 600), []);
    assert_eq!(worn_of(&book).0, [1, 0, 0, 0, 0, 0, 0, 0]);
    // Back again: at once.
    assert!(book.look(&worn([1, 0, 9, 0, 0, 0, 0, 0], &[31]), T + 602));
}

// ---- Skipped characters ----

#[test]
fn a_skipped_character_is_dropped() {
    let mut book = book_after(&bag(&[31]));
    assert!(book.skip(ALPHA));
    assert_eq!(book.skipped().collect::<Vec<_>>(), [ALPHA]);
    assert!(book.character(ALPHA).is_none());
    assert_eq!((book.characters().count(), book.rev()), (0, 2));

    let before = book.clone();
    assert_eq!(looks(&mut book, &bag(&[31, 32]), T + 2, T + 20), []);
    assert!(!book.feed(ALPHA, &[Event::WarehouseGold { amount: 5 }], T, None, false));
    assert!(book.skip(ALPHA));
    assert_eq!(book, before);

    // Off the list, it comes in as a new one.
    assert!(book.unskip(ALPHA));
    assert!(!book.unskip(ALPHA));
    assert_eq!(book.skipped().count(), 0);
    assert_eq!(looks(&mut book, &bag(&[32]), T + 30, T + 36), [T + 32]);
    assert_eq!(bag_of(&book), (vec![32], T + 32));
}

#[test]
fn a_character_skipped_before_it_was_seen() {
    let mut book = Book::new();
    book.look(&who(ALPHA, "Alpha", 70), T);
    assert!(book.skip(ALPHA));
    assert_eq!(book.rev(), 0);
    // The first look does not wait on the other side of the skipping.
    book.unskip(ALPHA);
    assert!(!book.look(&who(ALPHA, "Alpha", 70), T + 2));
}

#[test]
fn the_list_of_the_skipped_has_a_bound() {
    let mut book = Book::new();
    assert!(!book.skip(0));
    assert!(!book.skip(MAX_NUMBER + 1));
    for uid in 1..=MAX_SKIPPED as u64 {
        assert!(book.skip(uid));
    }
    assert!(!book.skip(ALPHA));
    assert!(book.skip(7));
    assert_eq!(book.skipped().count(), MAX_SKIPPED);
}

// ---- Any looks and events at all ----

/// A small generator of test input (xorshift).
struct Dice(u64);

impl Dice {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % bound
    }

    fn number(&mut self) -> u64 {
        match self.below(30) {
            0 => MAX_NUMBER,
            1 => MAX_NUMBER + 1,
            2 => u64::MAX,
            _ => self.below(6),
        }
    }

    fn record(&mut self) -> ItemRec {
        ItemRec {
            effect: self.number(),
            ..record(self.number())
        }
    }

    fn records(&mut self) -> Vec<ItemRec> {
        let length = if self.below(30) == 0 {
            70
        } else {
            self.below(4)
        };
        (0..length).map(|_| self.record()).collect()
    }

    fn seen(&mut self) -> Seen {
        let uid = match self.below(20) {
            0 => self.number(),
            1..=4 => 500 + self.below(90),
            _ => [ALPHA, BRAVO][self.below(2) as usize],
        };
        let name = match self.below(20) {
            0 => String::new(),
            1 => "x".repeat(33),
            2 => String::from("\0"),
            3 => String::from("Charlie"),
            _ => String::from("Alpha"),
        };
        Seen {
            uid,
            name,
            level: if self.below(12) == 0 { 0 } else { 70 },
            silver: (self.below(4) > 0).then(|| self.number()),
            map_id: (self.below(4) > 0).then(|| self.below(4) as u32),
            bag: (self.below(4) > 0).then(|| self.records()),
            bag_holes: self.below(9).saturating_sub(6) as usize,
            worn: (self.below(4) > 0)
                .then(|| [0; WORN_PLACES].map(|_| (self.below(3) > 0).then(|| self.record()))),
            worn_holes: [0; WORN_PLACES].map(|_| self.below(9) == 0),
        }
    }

    fn event(&mut self) -> Event {
        let uid = self.number();
        match self.below(8) {
            0 => Event::Silver { amount: uid },
            1 | 2 => Event::BagItemGone { uid },
            3 => Event::WarehouseDeposit {
                uid,
                item: (self.below(2) == 0).then(|| self.record()),
            },
            4 => Event::WarehouseWithdraw { uid },
            5 => Event::WarehouseGold { amount: uid },
            6 => Event::BankSaid {
                which: Treasure::Meteors,
                total: uid,
            },
            _ => Event::WarehouseListed {
                capacity: None,
                items: self.records(),
            },
        }
    }
}

fn check(book: &Book) {
    assert!(book.characters().count() <= MAX_CHARACTERS);
    assert!(book.skipped().count() <= MAX_SKIPPED);
    assert!(book.last_looks.len() <= MAX_LAST_LOOKS);
    let fits = |item: &Item| {
        let record = ItemRec {
            legendary: item.legendary,
            ..record(1)
        };
        item.uid <= MAX_NUMBER && item.kind <= MAX_NUMBER && record_fits(&record)
    };
    for character in book.characters() {
        assert!(possible_name(character.name()) && character.level() != 0);
        assert!(character.seen() <= MAX_NUMBER);
        assert!(book.skipped().all(|uid| uid != character.uid()));
        assert!(character.notes.gone.len() <= MAX_GONE);
        if let Some(bag) = character.bag() {
            assert!(bag.items.len() <= MAX_BAG && bag.items.iter().all(fits));
        }
        if let Some(worn) = character.worn() {
            let mut pieces = worn.pieces.iter().flatten();
            assert!(pieces.all(|piece| fits(&piece.item) && piece.effect <= MAX_NUMBER));
        }
        assert!(character.silver().is_none_or(|s| s.amount <= MAX_NUMBER));
    }
}

#[test]
fn arbitrary_looks_and_events_never_panic() {
    let mut dice = Dice(20_321_017);
    let (mut full, mut changes, mut waits) = (0, 0, 0);
    for round in 0..5_000 {
        let mut book = Book::new();
        let mut now = T;
        // Who the last look at each client showed, when it was a good one.
        let mut last: [Option<(u64, String, u32)>; 3] = [None, None, None];
        // A few rounds are long enough to fill the book.
        let steps = if round % 500 == 0 { 6_000 } else { 30 };
        let mut most = 0;
        for _ in 0..steps {
            now = match dice.below(60) {
                0 => now - 50,
                1 => now + 15,
                2 => u64::MAX - 60,
                _ => now.saturating_add(dice.below(3)),
            }
            .min(u64::MAX - 60);
            let before: Vec<u64> = book.characters().map(Character::uid).collect();
            let rev = book.rev();
            let changed = match dice.below(20) {
                0 => {
                    let uid = [ALPHA, BRAVO, 500, 0][dice.below(4) as usize];
                    let was = book.character(uid).is_some();
                    book.skip(uid);
                    was
                }
                1 => {
                    book.unskip([ALPHA, BRAVO, 500][dice.below(3) as usize]);
                    false
                }
                2 => {
                    book.client_gone([ALPHA, BRAVO][dice.below(2) as usize]);
                    false
                }
                3..=8 => {
                    let event = dice.event();
                    let backlog = dice.below(8) == 0;
                    book.feed(ALPHA, &[event], now, None, backlog)
                }
                _ => {
                    let client = dice.below(3) as usize;
                    let mut seen = dice.seen();
                    if dice.below(2) == 0 {
                        if let Some((uid, name, level)) = last[client].clone() {
                            (seen.uid, seen.name, seen.level) = (uid, name, level);
                        }
                    }
                    let shown = Some((seen.uid, seen.name.clone(), seen.level));
                    let skipped = book.skipped().any(|uid| uid == seen.uid);
                    let changed = book.look_from(client as u32, &seen, now);
                    // Who comes in was shown by this client's last look too.
                    for character in book.characters() {
                        if !before.contains(&character.uid()) {
                            assert_eq!(last[client], shown);
                            assert_eq!(character.uid(), seen.uid);
                        }
                    }
                    assert!(!(skipped && changed));
                    last[client] = shown;
                    changed
                }
            };
            assert_eq!(book.rev(), rev + u64::from(changed));
            changes += u32::from(changed);
            check(&book);
            most = most.max(book.characters().count());
        }
        full += u32::from(most == MAX_CHARACTERS);
        waits += u32::from(book.characters().any(|c| c.notes.bag_wait.is_some()));
    }
    // The steps reached what they are meant to try.
    assert!(
        full >= 5 && changes > 10_000 && waits > 100,
        "{full} {changes} {waits}"
    );
}
