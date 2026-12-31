//! Attacks on one whole look at a client: a process whose memory lies in
//! every number, a memory that changes between any two reads, and texts that
//! would break JSON. All of it goes through the public functions only, with
//! a memory made here by hand.

use ccomem_core::builds::{self, Build, Field, IMAGE_BASE};
use ccomem_core::look::{look, Look, LOOK_MOST};
use ccomem_core::source::{Cost, Source};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

const HOLDER: u64 = 0x100_0000;
const RECORD: u64 = 0x200_0000;
const LIST: u64 = 0x300_0000;
const PLACES: u64 = 0x400_0000;
const ITEMS: u64 = 0x500_0000;
const WORN: u64 = 0x600_0000;

/// A memory of single bytes. It counts what it is asked for.
#[derive(Clone, Default)]
struct Memory {
    bytes: BTreeMap<u64, u8>,
    cost: Cell<Cost>,
    asked: RefCell<Vec<(u64, usize)>>,
}

impl Memory {
    fn put(&mut self, at: u64, bytes: &[u8]) {
        for (step, byte) in (0u64..).zip(bytes) {
            if let Some(at) = at.checked_add(step) {
                self.bytes.insert(at, *byte);
            }
        }
    }

    fn number(&mut self, base: u64, field: &Field, value: u64) {
        let bytes = value.to_le_bytes();
        self.put(
            base + u64::from(field.offset),
            &bytes[..field.size as usize],
        );
    }
}

impl Source for Memory {
    fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
        self.cost.set(self.cost.get().plus(Cost {
            reads: 1,
            bytes: len,
        }));
        self.asked.borrow_mut().push((addr, len));
        (0..len as u64)
            .map(|step| self.bytes.get(&addr.checked_add(step)?).copied())
            .collect()
    }

    fn image_base(&self) -> u64 {
        IMAGE_BASE
    }
}

/// The numbers of one invented item.
#[derive(Clone, Copy)]
struct Thing {
    uid: u64,
    type_id: u64,
    plus: u64,
    dura: u64,
}

fn thing(uid: u64) -> Thing {
    Thing {
        uid,
        type_id: 130_005,
        plus: 5,
        dura: 1_000,
    }
}

fn lay_thing(memory: &mut Memory, build: &Build, at: u64, thing: Thing) {
    let Some(item) = &build.item else { return };
    memory.put(at, &(IMAGE_BASE + u64::from(item.tell)).to_le_bytes());
    for (field, value) in [
        (&item.uid, thing.uid),
        (&item.type_id, thing.type_id),
        (&item.plus, thing.plus),
        (&item.dura, thing.dura),
        (&item.max_dura, 2_000),
        (&item.socket1, 255),
        (&item.socket2, 13),
        (&item.enchant, 200),
        (&item.legendary_mark, 1),
        (&item.legendary, 7),
        (&item.effect, 9),
    ] {
        memory.number(at, field, value);
    }
}

/// A sound client of `build`, whose record lies at `record`.
fn client(
    build: &Build,
    uid: u64,
    name: &[u8],
    bag: &[Thing],
    worn: &[Option<Thing>; 8],
) -> Memory {
    let mut memory = Memory::default();
    let root = IMAGE_BASE + u64::from(build.root);
    memory.put(root, &HOLDER.to_le_bytes());
    memory.put(HOLDER, &RECORD.to_le_bytes());
    memory.put(HOLDER + 8, &(RECORD - 16).to_le_bytes());
    memory.put(RECORD, &(IMAGE_BASE + u64::from(build.tell)).to_le_bytes());
    let character = &build.character;
    memory.number(RECORD, &character.uid, uid);
    let mut field = vec![0; character.name.size as usize];
    for (to, from) in field.iter_mut().zip(name) {
        *to = *from;
    }
    memory.put(RECORD + u64::from(character.name.offset), &field);
    memory.number(RECORD, &character.level, 77);
    memory.number(RECORD, &character.silver, 4_321);
    if let Some(fields) = &build.bag {
        for (field, value) in [
            (&fields.list, LIST),
            (&fields.list_len, 64),
            (&fields.first, 0),
            (&fields.count, bag.len() as u64),
        ] {
            memory.number(RECORD, field, value);
        }
        for (slot, thing) in (0..64u64).zip(bag) {
            memory.put(LIST + slot * 8, &(PLACES + slot * 16).to_le_bytes());
            let at = ITEMS + slot * 0x1000;
            memory.put(PLACES + slot * 16, &at.to_le_bytes());
            lay_thing(&mut memory, build, at, *thing);
        }
    }
    if let Some(places) = &build.worn {
        for (place, (field, thing)) in (0u64..).zip(places.iter().zip(worn)) {
            let at = WORN + place * 0x1000;
            memory.number(RECORD, field, thing.map_or(0, |_| at));
            if let Some(thing) = thing {
                lay_thing(&mut memory, build, at, *thing);
            }
        }
    }
    for offset in build.self_ptrs {
        memory.put(RECORD + u64::from(*offset), &RECORD.to_le_bytes());
    }
    memory
}

fn newest() -> &'static Build {
    &builds::all()[0]
}

/// Memory that is `first` for `left` reads and `then` after them.
struct Turning<'a> {
    first: &'a Memory,
    then: &'a Memory,
    left: Cell<usize>,
}

impl Source for Turning<'_> {
    fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
        let left = self.left.get();
        self.left.set(left.saturating_sub(1));
        if left > 0 { self.first } else { self.then }.read(addr, len)
    }

    fn image_base(&self) -> u64 {
        IMAGE_BASE
    }
}

/// The look for every moment at which `first` can turn into `then`.
fn every_moment(first: &Memory, then: &Memory) -> Vec<Look> {
    first.cost.set(Cost::default());
    look(first);
    (0..=first.cost.get().reads)
        .map(|left| {
            look(&Turning {
                first,
                then,
                left: Cell::new(left),
            })
        })
        .collect()
}

/// A strict reader of the JSON that the program writes.
#[derive(Debug, PartialEq)]
enum Value {
    Null,
    Bool,
    Number(u64),
    Text(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

struct Strict<'a>(&'a [u8]);

impl Strict<'_> {
    fn next(&mut self) -> Result<u8, String> {
        let (first, rest) = self.0.split_first().ok_or("cut off")?;
        self.0 = rest;
        Ok(*first)
    }

    fn word(&mut self, word: &str, value: Value) -> Result<Value, String> {
        self.0 = self.0.strip_prefix(word.as_bytes()).ok_or("no word")?;
        Ok(value)
    }

    fn text(&mut self) -> Result<String, String> {
        if self.next()? != b'"' {
            return Err("no quote".into());
        }
        let mut bytes = Vec::new();
        loop {
            match self.next()? {
                b'"' => return String::from_utf8(bytes).map_err(|e| e.to_string()),
                b'\\' => match self.next()? {
                    byte @ (b'"' | b'\\') => bytes.push(byte),
                    b'u' => {
                        let (digits, rest) = self.0.split_at_checked(4).ok_or("cut off")?;
                        let digits = std::str::from_utf8(digits).map_err(|e| e.to_string())?;
                        let code = u32::from_str_radix(digits, 16).map_err(|e| e.to_string())?;
                        let letter = char::from_u32(code).ok_or("no character")?;
                        bytes.extend(letter.to_string().bytes());
                        self.0 = rest;
                    }
                    other => return Err(format!("escape {other}")),
                },
                control if control < 0x20 => return Err(format!("bare {control}")),
                byte => bytes.push(byte),
            }
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        match self.0.first().ok_or("cut off")? {
            b'n' => self.word("null", Value::Null),
            b't' => self.word("true", Value::Bool),
            b'f' => self.word("false", Value::Bool),
            b'"' => self.text().map(Value::Text),
            b'0'..=b'9' => {
                let len = self.0.iter().take_while(|b| b.is_ascii_digit()).count();
                let (digits, rest) = self.0.split_at(len);
                self.0 = rest;
                if digits.len() > 1 && digits[0] == b'0' {
                    return Err("a zero in front".into());
                }
                let digits = std::str::from_utf8(digits).map_err(|e| e.to_string())?;
                let number: u64 = digits.parse().map_err(|_| "too long")?;
                match number < 1 << 53 {
                    true => Ok(Value::Number(number)),
                    false => Err("above the most".into()),
                }
            }
            open @ (b'[' | b'{') => {
                let object = *open == b'{';
                let close = if object { b'}' } else { b']' };
                self.next()?;
                let (mut values, mut members) = (Vec::new(), Vec::new());
                if self.0.first() == Some(&close) {
                    self.next()?;
                } else {
                    loop {
                        if object {
                            let key = self.text()?;
                            if self.next()? != b':' || members.iter().any(|(k, _)| *k == key) {
                                return Err(format!("key {key}"));
                            }
                            members.push((key, self.value()?));
                        } else {
                            values.push(self.value()?);
                        }
                        match self.next()? {
                            b',' => {}
                            end if end == close => break,
                            other => return Err(format!("byte {other}")),
                        }
                    }
                }
                Ok(match object {
                    true => Value::Object(members),
                    false => Value::Array(values),
                })
            }
            other => Err(format!("byte {other}")),
        }
    }
}

fn members(value: &Value) -> Vec<&str> {
    match value {
        Value::Object(members) => members.iter().map(|(key, _)| key.as_str()).collect(),
        other => panic!("no object: {other:?}"),
    }
}

/// Reads the JSON of a look back and checks it against what the look holds.
fn check_json(found: &Look) {
    const ITEM: [&str; 9] = [
        "uid",
        "type",
        "plus",
        "dura",
        "max_dura",
        "socket1",
        "socket2",
        "enchant",
        "legendary",
    ];
    let text = found.to_json().to_text().expect("it can be written");
    let mut strict = Strict(text.as_bytes());
    let value = strict.value().unwrap_or_else(|why| panic!("{why}: {text}"));
    assert!(strict.0.is_empty(), "{text}");
    let Value::Object(parts) = &value else {
        panic!("{text}")
    };
    assert_eq!(
        members(&value),
        ["build", "known", "steady", "character", "worn", "bag"]
    );
    let by_name = |name: &str| &parts.iter().find(|(key, _)| key == name).expect(name).1;
    match (&found.hero, by_name("character")) {
        (Some(hero), character) => {
            assert_eq!(members(character), ["uid", "name", "level", "silver"]);
            let Value::Object(character) = character else {
                unreachable!()
            };
            assert_eq!(character[1].1, Value::Text(hero.name.clone()));
            assert_eq!(character[0].1, Value::Number(hero.uid));
            assert!((1..=32).contains(&hero.name.chars().count()));
        }
        (None, character) => assert_eq!(*character, Value::Null),
    }
    for (name, last) in [("worn", "effect"), ("bag", "slot")] {
        if let Value::Array(items) = by_name(name) {
            assert!(if name == "worn" {
                items.len() == 8
            } else {
                items.len() <= 64
            });
            for item in items.iter().filter(|item| **item != Value::Null) {
                assert_eq!(members(item), [&ITEM[..], &[last]].concat());
            }
        }
    }
}

const HOSTILE: [u64; 20] = [
    0,
    1,
    8,
    64,
    65,
    4_096,
    4_097,
    0xFFFF_FFFF,
    0x1_0000,
    0x7FFF_FFFE_FFF8,
    0x7FFF_FFFF_0000,
    1 << 63,
    u64::MAX - 15,
    u64::MAX - 7,
    u64::MAX,
    HOLDER,
    RECORD,
    LIST,
    PLACES,
    ITEMS,
];

#[test]
fn lies_in_two_numbers_do_no_harm() {
    for build in builds::all() {
        let bag: Vec<_> = (1..=2).map(thing).collect();
        let whole = client(build, 5_001, b"Alpha", &bag, &[Some(thing(90)); 8]);
        // Every number that leads somewhere.
        let mut places = vec![
            IMAGE_BASE + u64::from(build.root),
            HOLDER,
            HOLDER + 8,
            RECORD,
            LIST,
            PLACES,
            ITEMS,
            WORN,
        ];
        places.extend(build.self_ptrs.iter().map(|at| RECORD + u64::from(*at)));
        if let Some(bag) = &build.bag {
            let four = [bag.list, bag.list_len, bag.first, bag.count];
            places.extend(four.map(|field| RECORD + u64::from(field.offset)));
        }
        if let Some(worn) = &build.worn {
            places.extend([worn[0], worn[7]].map(|field| RECORD + u64::from(field.offset)));
        }
        let pairs = build.name == newest().name;
        for (index, one) in places.iter().enumerate() {
            for lie in HOSTILE {
                let others = if pairs {
                    &places[index..]
                } else {
                    &places[index..=index]
                };
                for other in others {
                    for second in HOSTILE.iter().step_by(if other == one { 20 } else { 3 }) {
                        let mut memory = whole.clone();
                        memory.put(*other, &second.to_le_bytes());
                        memory.put(*one, &lie.to_le_bytes());
                        let found = look(&memory);
                        assert!(memory.cost.get().within(LOOK_MOST));
                        assert!(found.known || found.hero.is_none());
                        check_json(&found);
                    }
                }
            }
        }
    }
}

#[test]
fn a_list_of_character_records_has_no_item() {
    let bag: Vec<_> = (0..64).map(thing).collect();
    let mut memory = client(newest(), 5_001, b"Alpha", &bag, &[None; 8]);
    for slot in 0..64 {
        // The list leads to the holder, and the holder to the record.
        memory.put(LIST + slot * 8, &HOLDER.to_le_bytes());
    }
    let worn = newest().worn.expect("worn places");
    for field in &worn {
        memory.number(RECORD, field, RECORD);
    }
    let found = look(&memory);
    assert_eq!(found.bag, Some(Vec::new()));
    assert_eq!(found.unreadable.bag.len(), 64);
    assert_eq!(found.worn, Some([None; 8]));
    assert_eq!(found.unreadable.worn, [true; 8]);
}

#[test]
fn names_come_out_whole_or_not_at_all() {
    let long = [b'a'; 4_096];
    let cases: [(&[u8], bool); 14] = [
        (b"", false),
        (b"Al\"pha", true),
        (b"\\", true),
        (b"\\u0000\\\"", true),
        (b"</script>", true),
        (&long[..17], true),
        (&long[..31], true),
        (&long[..32], false),
        (&long[..33], false),
        (&long, false),
        (b"Al\npha", false),
        (b"Al\x7Fpha", false),
        (b"Al\xFF\xFEpha", false),
        (b"Al\xC3\xA9", false),
    ];
    for build in builds::all() {
        for (name, good) in cases {
            let found = look(&client(build, 5_001, name, &[], &[None; 8]));
            assert!(found.known);
            let read = found.hero.as_ref().map(|hero| hero.name.as_bytes());
            assert_eq!(read, good.then_some(name));
            check_json(&found);
        }
    }
}

#[test]
fn numbers_at_every_extreme_are_written() {
    let most = Thing {
        uid: u64::MAX,
        type_id: u64::MAX,
        plus: u64::MAX,
        dura: u64::MAX,
    };
    let found = look(&client(
        newest(),
        u64::MAX,
        b"Alpha",
        &[most; 64],
        &[Some(most); 8],
    ));
    assert_eq!(found.bag.as_ref().map(Vec::len), Some(64));
    check_json(&found);
}

/// The costliest image there is by hand: the roots of all newer builds lead
/// to blocks that fail only their last check, and the build found has 64
/// legendary pieces in the bag and eight worn.
#[test]
fn the_costliest_client_is_bounded() {
    let mut worst = Cost::default();
    for (index, build) in builds::all().iter().enumerate() {
        let bag: Vec<_> = (1..=64).map(thing).collect();
        let mut memory = client(build, 5_001, b"Alpha", &bag, &[Some(thing(90)); 8]);
        for (step, newer) in (1u64..).zip(&builds::all()[..index]) {
            let near = 0x1000_0000 * step;
            memory.put(IMAGE_BASE + u64::from(newer.root), &near.to_le_bytes());
            let record = near + 0x1000;
            memory.put(near, &record.to_le_bytes());
            memory.put(near + 8, &(record - 16).to_le_bytes());
            let tell = IMAGE_BASE + u64::from(newer.tell);
            memory.put(record, &tell.to_le_bytes());
            let (last, others) = newer.self_ptrs.split_last().expect("a self pointer");
            for offset in others {
                memory.put(record + u64::from(*offset), &record.to_le_bytes());
            }
            memory.put(record + u64::from(*last), &[0; 8]);
        }
        let found = look(&memory);
        assert_eq!(found.build, Some(build.name));
        assert!(found.steady);
        let cost = memory.cost.get();
        assert!(cost.within(LOOK_MOST), "{}: {cost:?}", build.name);
        worst.reads = worst.reads.max(cost.reads);
        worst.bytes = worst.bytes.max(cost.bytes);
    }
    println!("the costliest: {worst:?} of {LOOK_MOST:?}");
    assert!(worst.reads * 10 > LOOK_MOST.reads * 9, "{worst:?}");
}

#[test]
fn guesses_and_unknown_builds_stay_unread() {
    for build in builds::all() {
        let memory = client(build, 5_001, b"Alpha", &[thing(1)], &[Some(thing(90)); 8]);
        look(&memory);
        let guesses = build.worn.iter().flatten().filter(|f| f.span().is_none());
        for guess in guesses {
            let at = RECORD + u64::from(guess.offset);
            let near = |(addr, len): &(u64, usize)| *addr < at + 8 && at < *addr + *len as u64;
            assert!(!memory.asked.borrow().iter().any(near), "{}", build.name);
        }
        // The same client with another number at the start of its record.
        let mut unknown = memory.clone();
        unknown.asked.borrow_mut().clear();
        unknown.put(RECORD, &(IMAGE_BASE + 0x1238).to_le_bytes());
        assert_eq!(look(&unknown).hero, None);
        for (addr, len) in unknown.asked.borrow().iter() {
            let image = *addr >= IMAGE_BASE;
            assert!(image || [(HOLDER, 16), (RECORD, 8)].contains(&(*addr, *len)));
        }
    }
}

#[test]
fn a_switch_is_never_a_steady_mix() {
    for build in builds::all() {
        let bags = [1, 2].map(|seed| [thing(seed), thing(seed + 10)]);
        let first = client(build, 5_001, b"Alpha", &bags[0], &[Some(thing(90)); 8]);
        let then = client(build, 5_002, b"Bravo", &bags[1][..1], &[Some(thing(91)); 8]);
        let ends = [look(&first), look(&then)];
        for (left, found) in every_moment(&first, &then).iter().enumerate() {
            assert!(
                !found.steady || ends.contains(found),
                "{} {left}",
                build.name
            );
        }
    }
}

/// The player puts on the only piece in the bag while the look is made. The
/// numbers that say so lie in the own character's record, so the record
/// changed under the look.
#[test]
fn a_moved_piece_is_seen_once_if_steady() {
    let mut worn = [None; 8];
    let first = client(newest(), 5_001, b"Alpha", &[thing(1)], &worn);
    worn[2] = Some(thing(1));
    let then = client(newest(), 5_001, b"Alpha", &[], &worn);
    // The other way round it is taken off.
    for (first, then) in [(&first, &then), (&then, &first)] {
        let mut wrong = Vec::new();
        for (left, found) in every_moment(first, then).iter().enumerate() {
            let (Some(bag), Some(worn)) = (&found.bag, &found.worn) else {
                continue;
            };
            let seen = bag.len() + worn.iter().flatten().count();
            if found.steady && seen != 1 {
                wrong.push((left, seen));
            }
        }
        assert!(
            wrong.is_empty(),
            "one piece, seen this often in a steady look (after this many reads): {wrong:?}"
        );
    }
}

/// The game changes one item in place: the same id, another type, plus and
/// durability, all at one moment.
#[test]
fn a_changed_item_is_never_a_steady_mix() {
    let before = thing(1);
    let after = Thing {
        type_id: 130_006,
        plus: 6,
        dura: 2_000,
        ..before
    };
    let first = client(newest(), 5_001, b"Alpha", &[before], &[None; 8]);
    let then = client(newest(), 5_001, b"Alpha", &[after], &[None; 8]);
    let ends = [look(&first).bag, look(&then).bag];
    let mixes: Vec<_> = every_moment(&first, &then)
        .iter()
        .filter(|found| found.steady && found.bag.is_some() && !ends.contains(&found.bag))
        .flat_map(|found| found.bag.clone().unwrap_or_default())
        .map(|item| (item.type_id, item.plus, item.dura))
        .collect();
    assert!(
        mixes.is_empty(),
        "items that never were (type, plus, dura): {mixes:?}"
    );
}
