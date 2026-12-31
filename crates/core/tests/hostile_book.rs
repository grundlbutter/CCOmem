//! Attacks on the book: a closing game, a client that lies, messages that
//! belong to others, and a clock that is set back. Each test says what the
//! book must not do.

use ccomem_core::book::{Book, Seen, MAX_BAG, MAX_CHARACTERS, MAX_NUMBER, MAX_WAREHOUSES};
use ccomem_core::bookfile::{from_bytes, to_bytes};
use ccomem_core::kinds::{self, Event, ItemRec, KINDS, MAX_EVENTS};
use ccomem_core::pb::{self, Value};

const ALPHA: u64 = 3_300_417;
const BRAVO: u64 = 3_300_529;
const T: u64 = 1_900_000_000;
const CITY: Option<u32> = Some(31);
const NEXT_CITY: Option<u32> = Some(47);

fn item(uid: u64) -> ItemRec {
    ItemRec {
        uid,
        kind: 480_031,
        plus: 3,
        dura: 700,
        max_dura: 900,
        socket1: 0,
        socket2: 0,
        enchant: 0,
        legendary: 0,
        effect: 0,
    }
}

/// A look that shows who it is and nothing else.
fn who(uid: u64, name: &str) -> Seen {
    Seen {
        uid,
        name: name.to_owned(),
        level: 70,
        silver: None,
        map_id: None,
        bag: None,
        bag_holes: 0,
        worn: None,
        worn_holes: [false; 8],
    }
}

fn with_bag(uid: u64, name: &str, uids: &[u64]) -> Seen {
    Seen {
        bag: Some(uids.iter().map(|&uid| item(uid)).collect()),
        ..who(uid, name)
    }
}

fn enter(book: &mut Book, seen: &Seen, now: u64) {
    book.look(seen, now);
    book.look(seen, now + 2);
    assert!(book.character(seen.uid).is_some());
}

fn bag(book: &Book, uid: u64) -> Option<Vec<u64>> {
    let bag = book.character(uid)?.bag()?;
    Some(bag.items.iter().map(|item| item.uid).collect())
}

fn stored(book: &Book, uid: u64, map: u32) -> Vec<u64> {
    let kept = book.character(uid).and_then(|c| c.warehouse(map));
    kept.map_or(Vec::new(), |w| w.items.iter().map(|i| i.uid).collect())
}

fn list(uids: &[u64]) -> Event {
    Event::WarehouseListed {
        capacity: Some(60),
        items: uids.iter().map(|&uid| item(uid)).collect(),
    }
}

fn deposit(uid: u64) -> Event {
    Event::WarehouseDeposit {
        uid,
        item: Some(item(uid)),
    }
}

// ---- Wrong data shown as truth ----

/// While a game closes, its records are there with zeros in them. An item
/// with the id 0 is no item, and it must not push the kept ones out.
#[test]
fn zeroed_records_do_not_replace_the_bag() {
    let mut book = Book::new();
    enter(&mut book, &with_bag(ALPHA, "Alpha", &[1, 2]), T);
    let mut closing = with_bag(ALPHA, "Alpha", &[]);
    let nothing = ItemRec {
        kind: 0,
        plus: 0,
        dura: 0,
        max_dura: 0,
        ..item(0)
    };
    closing.bag = Some(vec![nothing; 2]);
    book.look(&closing, T + 4);
    assert_eq!(bag(&book, ALPHA), Some(vec![1, 2]));
}

/// A bag of which not one item could be read is not known to be empty.
#[test]
fn an_unread_first_bag_is_not_empty() {
    let mut book = Book::new();
    let mut seen = with_bag(ALPHA, "Alpha", &[]);
    seen.bag_holes = 5;
    enter(&mut book, &seen, T);
    assert_eq!(bag(&book, ALPHA), None);
}

/// A worn piece that could not be read, with none kept, is not known to be
/// missing. `null` tells a site that nothing is worn there.
#[test]
fn an_unread_first_piece_is_not_none() {
    let mut book = Book::new();
    let mut seen = who(ALPHA, "Alpha");
    seen.worn = Some([None; 8]);
    seen.worn_holes = [true; 8];
    enter(&mut book, &seen, T);
    assert!(book.character(ALPHA).is_some_and(|c| c.worn().is_none()));
}

/// One client goes from Alpha to Bravo and, an hour later, back. Each time
/// one look falls in the middle and pairs Alpha's id with Bravo's name.
/// These two looks are not in a row.
#[test]
fn torn_looks_an_hour_apart_are_no_rename() {
    let mut book = Book::new();
    enter(&mut book, &who(ALPHA, "Alpha"), T);
    book.look(&who(ALPHA, "Bravo"), T + 4);
    for step in 3..1_800 {
        book.look(&who(BRAVO, "Bravo"), T + 2 * step);
    }
    book.look(&who(ALPHA, "Bravo"), T + 3_600);
    assert_eq!(book.character(ALPHA).map(|c| c.name()), Some("Alpha"));
}

/// The list of the second city was among the messages that were missed. An
/// item that goes in there is not in the first city's warehouse.
#[test]
fn a_missed_list_changes_no_other_city() {
    let mut book = Book::new();
    enter(&mut book, &who(ALPHA, "Alpha"), T);
    book.feed(ALPHA, &[list(&[1])], T + 4, CITY, false);
    book.messages_missed(ALPHA);
    book.feed(ALPHA, &[deposit(2)], T + 300, NEXT_CITY, false);
    assert_eq!(stored(&book, ALPHA, 31), [1]);
}

/// A field of -1 is written as a varint of 64 set bits. The list with it is
/// not believed, but it did open another warehouse.
#[test]
fn a_refused_list_changes_no_other_city() {
    let mut book = Book::new();
    enter(&mut book, &who(ALPHA, "Alpha"), T);
    book.feed(ALPHA, &[list(&[1])], T + 4, CITY, false);
    let record = pb::encode(&[
        (1, Value::Varint(5)),
        (2, Value::Varint(480_031)),
        (10, Value::Varint(u64::MAX)),
    ]);
    let message = pb::encode(&[(2, Value::Varint(1)), (5, Value::Bytes(&record))]);
    let events = kinds::event(1102, &message, None);
    assert_eq!(events.len(), 1);
    book.feed(ALPHA, &events, T + 300, NEXT_CITY, false);
    book.feed(ALPHA, &[deposit(2)], T + 305, NEXT_CITY, false);
    assert_eq!(stored(&book, ALPHA, 31), [1]);
}

/// Alpha came in on a second client. The first one lost its connection, but
/// its window is still open and its memory still holds the old bag.
#[test]
fn a_client_left_open_brings_no_old_bag() {
    let mut book = Book::new();
    let old = with_bag(ALPHA, "Alpha", &[1, 2]);
    book.look_from(1, &old, T);
    book.look_from(1, &old, T + 2);
    let new = with_bag(ALPHA, "Alpha", &[3]);
    book.look_from(2, &new, T + 60);
    let rev = book.rev();
    for step in 1..100 {
        book.look_from(1, &old, T + 60 + 2 * step);
        book.look_from(2, &new, T + 60 + 2 * step);
    }
    // At most one more change to settle it, not two with every round.
    assert!(book.rev() <= rev + 1, "{} changes", book.rev() - rev);
}

/// The game said silver 0 before the clock was set back. That word is older
/// than the last look with silver, whatever the numbers say.
#[test]
fn an_old_word_and_a_clock_set_back() {
    let mut book = Book::new();
    let silver = |amount| Seen {
        silver: Some(amount),
        ..who(ALPHA, "Alpha")
    };
    enter(&mut book, &silver(900), T);
    book.feed(ALPHA, &[Event::Silver { amount: 0 }], T + 4, None, false);
    book.look(&silver(0), T + 4);
    // The clock goes back by an hour. The message of the new silver was
    // missed. The game shows it for a minute, and closes.
    let back = T - 3_600;
    for step in 0..30 {
        book.look(&silver(500), back + 2 * step);
    }
    book.look(&silver(0), back + 60);
    let kept = book.character(ALPHA).and_then(|c| c.silver());
    assert_eq!(kept.map(|kept| kept.amount), Some(500));
}

/// 64 characters with a warehouse each, and a new one without. The one that was
/// not seen for the longest time leaves, and no other one loses anything.
#[test]
fn a_newcomer_costs_only_the_oldest_a_warehouse() {
    let mut book = Book::new();
    for uid in 1..=MAX_CHARACTERS as u64 {
        enter(&mut book, &who(uid, "Charlie"), T + 10 * uid);
        book.feed(uid, &[list(&[uid])], T + 10 * uid + 3, CITY, false);
    }
    let new = who(ALPHA, "Alpha");
    book.look(&new, T + 1_000);
    book.look(&new, T + 1_002);
    let kept = book.characters().filter(|c| c.warehouse(31).is_some());
    assert_eq!(kept.count(), MAX_CHARACTERS - 1);
    assert!(book.character(1).is_none() && book.character(ALPHA).is_some());
}

// ---- A client that lies ----

/// An answer of the local API has at most 8 MiB. The bounds of the book let
/// one client fill it so far that no answer can hold it.
#[test]
fn the_largest_book_fits_into_an_answer() {
    let largest = ItemRec {
        uid: MAX_NUMBER,
        kind: MAX_NUMBER,
        plus: MAX_NUMBER,
        dura: MAX_NUMBER,
        max_dura: MAX_NUMBER,
        socket1: MAX_NUMBER,
        socket2: MAX_NUMBER,
        enchant: MAX_NUMBER,
        legendary: 0,
        effect: 0,
    };
    let full = Event::WarehouseListed {
        capacity: Some(u32::MAX),
        items: vec![largest; 1_000],
    };
    let mut book = Book::new();
    for uid in 1..=MAX_CHARACTERS as u64 {
        enter(&mut book, &who(uid, "Charlie"), T);
        for map in 1..=MAX_WAREHOUSES as u32 {
            book.feed(uid, std::slice::from_ref(&full), T, Some(map), false);
        }
    }
    let length = book.characters_json().len();
    assert!(length <= 8 * 1024 * 1024, "{length} bytes");
}

#[test]
fn hostile_messages_stay_in_bounds() {
    let record = |uid: u64, rest: u64| {
        let mut fields = vec![(1, Value::Varint(uid)), (2, Value::Varint(480_031))];
        fields.extend([4, 5, 8, 10, 11, 12].map(|field| (field, Value::Varint(rest))));
        pb::encode(&fields)
    };
    let mut book = Book::new();
    enter(&mut book, &with_bag(ALPHA, "Alpha", &[1]), T);
    let mut now = T + 10;
    let mut send = |book: &mut Book, number: u32, message: &[u8]| {
        let events = kinds::event(number, message, Some(ALPHA));
        assert!(events.len() <= MAX_EVENTS);
        now += 1;
        book.feed(ALPHA, &events, now, CITY, false);
        strict(&book.characters_json());
    };

    // 10,000 records in a list, all with the same id, and a capacity of
    // 2^32 - 1.
    let same = record(9, 0);
    let mut fields = vec![
        (2, Value::Varint(1)),
        (6, Value::Varint(u64::from(u32::MAX))),
    ];
    fields.extend((0..10_000).map(|_| (5, Value::Bytes(&same))));
    send(&mut book, 1102, &pb::encode(&fields));
    assert_eq!(stored(&book, ALPHA, 31).len(), 200);

    // 100,000 records of silver in one message.
    let silver = |who: u64| {
        pb::encode(&[
            (1, Value::Varint(who)),
            (2, Value::Varint(5)),
            (3, Value::Varint(0)),
        ])
    };
    let (own, other) = (silver(ALPHA), silver(BRAVO));
    let pairs = (0..50_000).flat_map(|_| [(1, Value::Bytes(&own)), (1, Value::Bytes(&other))]);
    send(&mut book, 1017, &pb::encode(&pairs.collect::<Vec<_>>()));

    // Every kind with every extreme number in every field, with lengths
    // beyond the data, and with 2,000 messages one inside the other.
    let mut nested = Vec::new();
    for _ in 0..2_000 {
        nested = pb::encode(&[(1, Value::Bytes(&nested)), (2, Value::Bytes(&nested[..0]))]);
    }
    for number in KINDS {
        for extreme in [0, 1, 255, 1 << 31, 1 << 53, 1 << 63, u64::MAX] {
            let inner = record(extreme, extreme);
            for action in 0..=9 {
                let message = pb::encode(&[
                    (1, Value::Bytes(&inner)),
                    (2, Value::Varint(action)),
                    (4, Value::Varint(extreme)),
                    (5, Value::Bytes(&inner)),
                    (6, Value::Varint(extreme)),
                ]);
                send(&mut book, number, &message);
                send(&mut book, number, &message[..message.len() - 1]);
            }
        }
        send(&mut book, number, &nested);
        send(&mut book, number, &[0x0A, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F, 1]);
        send(&mut book, number, &[0x80; 64]);
    }

    // 10,000 items in the bag, the first of them in the warehouse too, and
    // names that no character has.
    let many: Vec<u64> = (9..10_009).collect();
    book.look(&with_bag(ALPHA, "Alpha", &many), T + 5_000);
    assert_eq!(bag(&book, ALPHA).map(|bag| bag.len()), Some(MAX_BAG));
    for name in ["\u{1}\u{2}", "", " ", "\0", "\u{7F}", &"x".repeat(33)] {
        book.look(&who(BRAVO, name), T + 5_002);
        book.look(&who(BRAVO, name), T + 5_004);
    }
    assert!(book.character(BRAVO).is_none());
    strict(&book.characters_json());
    let bytes = to_bytes(&book);
    assert_eq!(from_bytes(&bytes).map(|book| to_bytes(&book)), Some(bytes));
}

// ---- Privacy ----

/// The mark is in the payload of every other kind, in the records of another
/// character, and in what an NPC says. It must not come out anywhere.
#[test]
fn a_mark_in_unread_text_never_comes_out() {
    const WORD: &str = "Zyxmark";
    const NUMBER: u64 = 7_318_294_651;
    let mut book = Book::new();
    enter(&mut book, &with_bag(ALPHA, "Alpha", &[1]), T);
    let mut told = String::new();
    let mut hear = |book: &mut Book, number: u32, message: &[u8]| {
        let events = kinds::event(number, message, Some(ALPHA));
        told.push_str(&format!("{events:?}"));
        book.feed(ALPHA, &events, T + 10, CITY, false);
    };

    let marked = pb::encode(&[
        (1, Value::Varint(NUMBER)),
        (7, Value::Bytes(WORD.as_bytes())),
    ]);
    let everywhere: Vec<u8> = pb::encode(
        &(1..20)
            .flat_map(|field| {
                [
                    (field, Value::Bytes(&marked)),
                    (field, Value::Varint(NUMBER)),
                ]
            })
            .collect::<Vec<_>>(),
    );
    for number in (0..8_000).filter(|number| !KINDS.contains(number)) {
        hear(&mut book, number, &everywhere);
        hear(&mut book, number, WORD.as_bytes());
    }
    for which in 0..64 {
        let theirs = pb::encode(&[
            (1, Value::Varint(BRAVO)),
            (2, Value::Varint(which)),
            (3, Value::Varint(NUMBER)),
            (4, Value::Bytes(WORD.as_bytes())),
        ]);
        let own = pb::encode(&[
            (1, Value::Varint(ALPHA)),
            (2, Value::Varint(5)),
            (3, Value::Varint(12)),
            (4, Value::Bytes(WORD.as_bytes())),
        ]);
        let both = [(1, Value::Bytes(&theirs)), (1, Value::Bytes(&own))];
        hear(&mut book, 1017, &pb::encode(&both));
    }
    for line in [
        format!("{WORD} has {NUMBER} Meteors."),
        format!("You have {NUMBER} {WORD}. How many would you like to withdraw?"),
        format!("You have {NUMBER} Meteors. How many would you like to withdraw? {WORD}"),
        format!("Meteors: {NUMBER} {WORD}"),
        format!("You have deposited 3 Meteors. You now have {NUMBER} in total.{WORD}"),
    ] {
        let menu = b"You may deposit an unlimited amount of Meteors and DragonBalls.";
        for text in [&menu[..], line.as_bytes()] {
            let message = pb::encode(&[(6, Value::Varint(1)), (7, Value::Bytes(text))]);
            hear(&mut book, 2032, &message);
        }
    }
    // The own silver was heard, so the messages were not lost on the way.
    assert!(told.contains("Silver { amount: 12 }"));

    let file = to_bytes(&book);
    let all = format!("{told}{book:?}{}", book.characters_json());
    for mark in [WORD.to_owned(), NUMBER.to_string()] {
        assert!(!all.contains(&mark));
        assert!(!file.windows(mark.len()).any(|part| part == mark.as_bytes()));
    }
    let coded = pb::enc_varint(NUMBER);
    assert!(!file.windows(coded.len()).any(|part| part == coded));
}

// ---- Times, change, and the file ----

#[test]
fn a_thousand_equal_looks_move_only_seen() {
    let mut seen = with_bag(ALPHA, "Alpha", &[1, 2]);
    seen.silver = Some(250);
    seen.worn = Some([Some(item(7)); 8]);
    let mut book = Book::new();
    enter(&mut book, &seen, T);
    book.feed(ALPHA, &[list(&[4])], T + 3, CITY, false);
    let sections = |book: &Book| {
        let text = book.characters_json();
        text.split_once("\"sections\"")
            .map(|parts| parts.1.to_owned())
    };
    let (before, rev) = (sections(&book), book.rev());
    for step in 2..1_002 {
        assert!(!book.look(&seen, T + 2 * step));
    }
    assert_eq!((sections(&book), book.rev()), (before, rev));
    assert_eq!(book.character(ALPHA).map(|c| c.seen()), Some(T + 2_002));
}

#[test]
fn a_restored_book_goes_on_as_the_saved() {
    let mut saved = Book::new();
    let mut seen = with_bag(ALPHA, "Alpha", &[1, 2]);
    seen.silver = Some(250);
    seen.map_id = CITY;
    enter(&mut saved, &seen, T);
    saved.feed(ALPHA, &[list(&[4, 5])], T + 3, CITY, false);
    saved.client_gone(ALPHA);
    let mut restored = from_bytes(&to_bytes(&saved)).expect("the file is a book's");
    for book in [&mut saved, &mut restored] {
        book.look(&seen, T + 100);
        book.feed(ALPHA, &[deposit(1), deposit(2)], T + 101, None, false);
        book.feed(ALPHA, &[Event::Silver { amount: 0 }], T + 101, None, false);
        let empty = Seen {
            silver: Some(0),
            ..with_bag(ALPHA, "Alpha", &[])
        };
        book.look(&empty, T + 102);
        assert_eq!(bag(book, ALPHA), Some(vec![]));
        assert_eq!(stored(book, ALPHA, 31), [4, 5, 1, 2]);
    }
    assert_eq!(saved.characters_json(), restored.characters_json());
}

/// Reads JSON as strictly as its standard says, and panics at any fault.
fn strict(text: &str) {
    fn value(b: &[u8], mut at: usize) -> usize {
        match b[at] {
            b'"' => string(b, at),
            b'[' | b'{' => {
                let (object, end) = (b[at] == b'{', if b[at] == b'{' { b'}' } else { b']' });
                at += 1;
                if b[at] == end {
                    return at + 1;
                }
                loop {
                    if object {
                        at = string(b, at);
                        assert_eq!(b[at], b':');
                        at += 1;
                    }
                    at = value(b, at);
                    if b[at] == end {
                        return at + 1;
                    }
                    assert_eq!(b[at], b',');
                    at += 1;
                }
            }
            b'n' => {
                assert_eq!(&b[at..at + 4], b"null");
                at + 4
            }
            _ => {
                let length = b[at..].iter().take_while(|c| c.is_ascii_digit()).count();
                assert!(length > 0 && (length == 1 || b[at] != b'0'));
                at + length
            }
        }
    }
    fn string(b: &[u8], mut at: usize) -> usize {
        assert_eq!(b[at], b'"');
        at += 1;
        while b[at] != b'"' {
            assert!(b[at] >= 0x20);
            if b[at] == b'\\' {
                at += 1;
                if b[at] == b'u' {
                    assert!(b[at + 1..at + 5].iter().all(u8::is_ascii_hexdigit));
                    at += 4;
                } else {
                    assert!(b"\"\\/bfnrt".contains(&b[at]));
                }
            }
            at += 1;
        }
        at + 1
    }
    assert_eq!(value(text.as_bytes(), 0), text.len());
}
