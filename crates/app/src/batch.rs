//! What goes into a batch (PROTOCOL 5): which characters, which of their
//! sections, and the bytes that are made of them. There is one function that
//! decides this and one that writes the bytes, for sending and for
//! `ccomem preview` alike.

use crate::kept::{Hashes, Last};
use crate::proto::{self, b64u_encode};
use crate::reader::{Book, Character};
use crate::state::{Choice, Link};
use ccomem_win_user::Error;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fmt;

/// The most bytes of a batch.
pub const BODY_MOST: usize = 512 * 1024;

/// The most characters of a batch, and the most of a character's name.
const CHARACTERS_MOST: usize = 64;
const NAME_MOST: usize = 32;

/// The most items of a bag and of a warehouse, and the places for worn ones.
const BAG_MOST: usize = 64;
const WAREHOUSE_MOST: usize = 200;
const WORN_PLACES: usize = 8;

/// The categories of the Compose Bank.
const CATEGORIES: usize = 21;

/// Why a book is not sent. The door would refuse it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// More than 64 characters.
    Characters,
    /// A name that is empty or longer than 32 characters.
    Name,
    /// More than 64 items in a bag.
    Bag,
    /// More than 200 items in a warehouse.
    Warehouse,
    /// Not exactly eight places for worn pieces.
    Worn,
    /// A section or a key that the protocol does not name.
    Key,
    /// A key is missing, or its value is of the wrong kind.
    Value,
    /// A section that is larger than a batch may be.
    Size,
    /// Windows could not hash.
    Hash(Error),
}

impl Broken {
    /// The word for the log.
    pub fn word(&self) -> &'static str {
        match self {
            Broken::Characters => "characters",
            Broken::Name => "name",
            Broken::Bag => "bag",
            Broken::Warehouse => "warehouse",
            Broken::Worn => "worn",
            Broken::Key => "key",
            Broken::Value => "value",
            Broken::Size => "size",
            Broken::Hash(_) => "hash",
        }
    }
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Broken::Hash(error) => error.fmt(f),
            _ => write!(
                f,
                "the reader's book is not as the protocol wants it (\"{}\")",
                self.word()
            ),
        }
    }
}

impl std::error::Error for Broken {}

/// Works out a SHA-256 hash.
pub type Hash<'a> = &'a dyn Fn(&[u8]) -> Result<[u8; 32], Error>;

/// One batch. Only the time it is made at is still open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    serial: u64,
    full: bool,
    characters: Vec<Value>,
    /// The hash of every section in it.
    pub sections: Hashes,
}

impl Batch {
    /// The bytes of this batch, made at this Unix second.
    pub fn body(&self, made: u64) -> Vec<u8> {
        // The keys of an object are always written in the order of the alphabet.
        json!({
            "format": 1,
            "made": made.min(proto::MAX_WHOLE),
            "program": crate::version(),
            "builds": {"serial": self.serial},
            "full": self.full,
            "characters": self.characters,
        })
        .to_string()
        .into_bytes()
    }

    /// The serial of the build data that its characters were read with.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// How many characters are in it.
    pub fn characters(&self) -> usize {
        self.characters.len()
    }
}

/// A character with these sections, in the shape of PROTOCOL 5.
fn written(character: &Character, sections: &Map<String, Value>) -> Value {
    json!({
        "uid": character.uid,
        "name": character.name,
        "level": character.level,
        "seen": character.seen,
        "sections": sections,
    })
}

/// The next batch, or `None` when there is nothing to send.
///
/// Only characters that the person allowed and the service did not say to
/// skip are in it, each with the sections that differ from those the door
/// has. `first`: no batch was sent since the program started, so one goes as
/// soon as such a character is in the game, even with nothing in it. What
/// does not fit into `most` bytes is left out and comes with the batch after
/// this one.
pub fn next(
    book: &Book,
    link: &Link,
    last: &Last,
    first: bool,
    most: usize,
    hash: Hash,
) -> Result<Option<Batch>, Broken> {
    let may_go: Vec<&Character> = book
        .characters
        .iter()
        .filter(|one| link.choice(one.uid) == Choice::Send)
        .collect();
    if may_go.len() > CHARACTERS_MOST {
        return Err(Broken::Characters);
    }
    let mut batch = Batch {
        serial: book.serial,
        full: false,
        characters: Vec::new(),
        sections: Hashes::new(),
    };
    // One byte for the comma after each character.
    let mut room = most.saturating_sub(batch.body(proto::MAX_WHOLE).len());
    let (mut known, mut cut) = (0, false);
    for &character in &may_go {
        check(character)?;
        known += character.sections.len();
        let mut changed = Map::new();
        let mut hashes = BTreeMap::new();
        for (name, value) in &character.sections {
            let hash = b64u_encode(&hash(value.to_string().as_bytes()).map_err(Broken::Hash)?);
            let has = |hashes: &Hashes| {
                hashes.get(&character.uid).and_then(|of| of.get(name)) == Some(&hash)
            };
            if !has(&last.accepted) && !has(&last.refused) {
                changed.insert(name.clone(), value.clone());
                hashes.insert(name.clone(), hash);
            }
        }
        let size = |sections: &Map<String, Value>| written(character, sections).to_string().len();
        if cut || changed.is_empty() {
            continue;
        }
        if size(&changed) >= room {
            cut = true;
            if !batch.characters.is_empty() {
                continue;
            }
            // More than a whole batch by itself: as many of its sections as fit.
            let mut some = Map::new();
            for (name, value) in std::mem::take(&mut changed) {
                some.insert(name.clone(), value);
                if size(&some) >= room {
                    some.remove(&name);
                    hashes.remove(&name);
                }
            }
            changed = some;
        }
        if !changed.is_empty() {
            room = room.saturating_sub(size(&changed) + 1);
            batch.characters.push(written(character, &changed));
            batch.sections.insert(character.uid, hashes);
        }
    }
    if batch.characters.is_empty() {
        if cut {
            return Err(Broken::Size);
        }
        let playing = may_go.iter().any(|one| book.online.contains(&one.uid));
        return Ok((first && playing).then_some(batch));
    }
    let sent: usize = batch.sections.values().map(|of| of.len()).sum();
    batch.full = sent == known;
    Ok(Some(batch))
}

/// Holds one character to the shapes and limits of PROTOCOL 5.
fn check(character: &Character) -> Result<(), Broken> {
    if !(1..=NAME_MOST).contains(&character.name.chars().count()) {
        return Err(Broken::Name);
    }
    let sections = &character.sections;
    sections
        .iter()
        .try_for_each(|(name, value)| check_section(name, value))
}

type Keys = Map<String, Value>;

/// The value as an object with exactly these keys.
fn object<'a>(value: &'a Value, names: &[&str]) -> Result<&'a Keys, Broken> {
    let keys = value.as_object().ok_or(Broken::Value)?;
    if keys.keys().any(|key| !names.contains(&key.as_str())) {
        return Err(Broken::Key);
    }
    if keys.len() < names.len() {
        return Err(Broken::Value);
    }
    Ok(keys)
}

fn whole(value: &Value) -> Result<(), Broken> {
    proto::whole(value).map(drop).map_err(|_| Broken::Value)
}

fn numbers(keys: &Keys, names: &[&str]) -> Result<(), Broken> {
    names.iter().try_for_each(|&name| whole(&keys[name]))
}

fn list<'a>(keys: &'a Keys, name: &str) -> Result<&'a Vec<Value>, Broken> {
    keys[name].as_array().ok_or(Broken::Value)
}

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

/// An item, with the one key more that its place gives it.
fn check_item(item: &Value, more: &str) -> Result<(), Broken> {
    let names = [&ITEM[..], &[more]].concat();
    numbers(object(item, &names)?, &names)
}

fn check_section(name: &str, value: &Value) -> Result<(), Broken> {
    let map = name.strip_prefix("warehouse:");
    match name {
        "worn" => {
            let keys = object(value, &["ts", "pieces"])?;
            numbers(keys, &["ts"])?;
            let pieces = list(keys, "pieces")?;
            if pieces.len() != WORN_PLACES {
                return Err(Broken::Worn);
            }
            let mut there = pieces.iter().filter(|piece| !piece.is_null());
            there.try_for_each(|piece| check_item(piece, "effect"))
        }
        "bag" => {
            let keys = object(value, &["ts", "items"])?;
            numbers(keys, &["ts"])?;
            let items = list(keys, "items")?;
            if items.len() > BAG_MOST {
                return Err(Broken::Bag);
            }
            items.iter().try_for_each(|item| check_item(item, "slot"))
        }
        "silver" | "warehouse_gold" => {
            let names = ["ts", "amount"];
            numbers(object(value, &names)?, &names)
        }
        "treasure_bank" => {
            let pairs = [("meteors", "meteors_ts"), ("dragonballs", "dragonballs_ts")];
            let names = ["ts", pairs[0].0, pairs[0].1, pairs[1].0, pairs[1].1];
            let keys = object(value, &names)?;
            numbers(keys, &["ts"])?;
            pairs.iter().try_for_each(|&(count, time)| {
                if keys[count].is_null() && keys[time].is_null() {
                    return Ok(());
                }
                numbers(keys, &[count, time])
            })
        }
        "compose_bank" => {
            let keys = object(value, &["ts", "amounts"])?;
            numbers(keys, &["ts"])?;
            let amounts = keys["amounts"].as_object().ok_or(Broken::Value)?;
            let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
            let fits = |name: &String| (1..=32).contains(&name.len()) && name.bytes().all(plain);
            if amounts.len() > CATEGORIES || !amounts.keys().all(fits) {
                return Err(Broken::Key);
            }
            amounts.values().try_for_each(whole)
        }
        _ if map.is_some_and(is_map_id) => {
            let names = ["ts", "npc", "capacity", "listed", "items"];
            let keys = object(value, &names)?;
            numbers(keys, &["ts", "listed"])?;
            for name in ["npc", "capacity"] {
                if !keys[name].is_null() {
                    whole(&keys[name])?;
                }
            }
            let items = list(keys, "items")?;
            if items.len() > WAREHOUSE_MOST {
                return Err(Broken::Warehouse);
            }
            items.iter().try_for_each(|item| check_item(item, "slot"))
        }
        _ => Err(Broken::Key),
    }
}

/// Whether a text is a map's id, in its one usual writing.
fn is_map_id(text: &str) -> bool {
    text.parse::<u32>().is_ok_and(|id| id.to_string() == text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::{site_address, upload_address};
    use ccomem_win_user::sha256;

    const ALPHA: u64 = 1_000_001;
    const BRAVO: u64 = 1_000_002;
    const CHARLIE: u64 = 1_000_003;

    fn item(more: &str) -> Value {
        json!({"uid": 5, "type": 480_001, "plus": 1, "dura": 2, "max_dura": 3, "socket1": 0,
            "socket2": 0, "enchant": 0, "legendary": 0, more: 4})
    }

    fn all_sections() -> Value {
        json!({
            "worn": {"ts": 1, "pieces": [item("effect"), null, null, null, null, null, null, null]},
            "bag": {"ts": 1, "items": [item("slot")]},
            "silver": {"ts": 1, "amount": 10},
            "warehouse:1002": {"ts": 1, "npc": null, "capacity": null, "listed": 0,
                "items": [item("slot")]},
            "warehouse_gold": {"ts": 1, "amount": 11},
            "treasure_bank": {"ts": 1, "meteors": 3, "meteors_ts": 1, "dragonballs": null,
                "dragonballs_ts": null},
            "compose_bank": {"ts": 1, "amounts": {"1": 5, "2": 0}},
        })
    }

    fn character(uid: u64, name: &str, sections: Value) -> Character {
        Character {
            uid,
            name: name.to_owned(),
            level: 70,
            seen: 1,
            sections: sections.as_object().unwrap().clone().into_iter().collect(),
        }
    }

    fn silver(amount: u64) -> Value {
        json!({"silver": {"ts": 1, "amount": amount}, "warehouse_gold": {"ts": 1, "amount": 0}})
    }

    fn book(characters: Vec<Character>) -> Book {
        Book {
            rev: 1,
            serial: 3,
            online: vec![],
            characters,
        }
    }

    fn link(allowed: &[u64]) -> Link {
        let site = site_address("https://example.com").unwrap();
        Link {
            upload: upload_address("https://up.example.com", &site).unwrap(),
            site,
            site_name: String::from("Example"),
            key_name: String::from("ccomem-device-0123abcd"),
            key_id: String::from("key"),
            account: String::from("alpha"),
            number: 1,
            resend: String::new(),
            skip: vec![],
            allowed: allowed.to_vec(),
            refused: vec![],
            sightings: false,
            linked_at: None,
            send_new: false,
            met: Vec::new(),
            met_all: true,
            other: Map::new(),
        }
    }

    fn next_of(book: &Book, link: &Link, last: &Last) -> Result<Option<Batch>, Broken> {
        next(book, link, last, false, BODY_MOST, &sha256)
    }

    fn json_of(batch: &Batch) -> Value {
        serde_json::from_slice(&batch.body(1_798_700_000)).unwrap()
    }

    /// The door takes this batch.
    fn accept(last: &mut Last, batch: &Batch) {
        for (uid, of) in &batch.sections {
            let has = last.accepted.entry(*uid).or_default();
            has.extend(of.clone());
        }
    }

    #[test]
    fn a_new_link_gets_everything() {
        let alpha = character(ALPHA, "Alpha", all_sections());
        let batch = next_of(&book(vec![alpha]), &link(&[ALPHA]), &Last::default());
        let batch = batch.unwrap().unwrap();
        let expected = json!({
            "format": 1, "made": 1_798_700_000, "program": crate::version(),
            "builds": {"serial": 3}, "full": true,
            "characters": [{"uid": ALPHA, "name": "Alpha", "level": 70, "seen": 1,
                "sections": all_sections()}],
        });
        assert_eq!(json_of(&batch), expected);
    }

    #[test]
    fn only_what_changed_is_sent() {
        let (link, mut last) = (link(&[ALPHA, BRAVO]), Last::default());
        let bravo = character(BRAVO, "Bravo", silver(5));
        let before = book(vec![
            character(ALPHA, "Alpha", all_sections()),
            bravo.clone(),
        ]);
        let batch = next_of(&before, &link, &last).unwrap().unwrap();
        accept(&mut last, &batch);
        assert_eq!(next_of(&before, &link, &last), Ok(None));
        let mut now = all_sections();
        now["silver"] = json!({"ts": 2, "amount": 9});
        let after = book(vec![character(ALPHA, "Alpha", now), bravo]);
        let batch = next_of(&after, &link, &last).unwrap().unwrap();
        let body = json_of(&batch);
        assert_eq!(body["full"], json!(false));
        assert_eq!(body["characters"].as_array().unwrap().len(), 1);
        let sections = json!({"silver": {"ts": 2, "amount": 9}});
        assert_eq!(body["characters"][0]["sections"], sections);
        // What the door could not take is not sent again either.
        last.refused = batch.sections.clone();
        assert_eq!(next_of(&after, &link, &last), Ok(None));
    }

    #[test]
    fn each_hash_is_of_the_text_that_is_sent() {
        let alpha = character(ALPHA, "Alpha", all_sections());
        let batch = next_of(&book(vec![alpha]), &link(&[ALPHA]), &Last::default());
        let batch = batch.unwrap().unwrap();
        let body = String::from_utf8(batch.body(1)).unwrap();
        for (name, value) in all_sections().as_object().unwrap() {
            let text = value.to_string();
            assert!(body.contains(&format!("\"{name}\":{text}")), "{name}");
            let hash = b64u_encode(&sha256(text.as_bytes()).unwrap());
            assert_eq!(batch.sections[&ALPHA][name], hash);
        }
    }

    #[test]
    fn the_order_of_keys_never_changes() {
        let one = r#"{"silver": {"ts": 1, "amount": 2}, "bag": {"items": [], "ts": 1}}"#;
        let two = r#"{"bag": {"ts": 1, "items": []}, "silver": {"amount": 2, "ts": 1}}"#;
        let body = |text: &str| {
            let sections = serde_json::from_str(text).unwrap();
            let book = book(vec![character(ALPHA, "Alpha", sections)]);
            let batch = next_of(&book, &link(&[ALPHA]), &Last::default());
            batch.unwrap().unwrap().body(7)
        };
        assert_eq!(body(one), body(two));
    }

    #[test]
    fn only_allowed_characters_are_sent() {
        let characters = vec![
            character(ALPHA, "Alpha", silver(1)),
            character(BRAVO, "Bravo", silver(2)),
            character(CHARLIE, "Charlie", silver(3)),
        ];
        let mut book = book(characters);
        book.online = vec![ALPHA, BRAVO, CHARLIE];
        let mut link = link(&[]);
        // Nobody was asked yet: nothing goes, also not at the start.
        let first = next(&book, &link, &Last::default(), true, BODY_MOST, &sha256);
        assert_eq!(first, Ok(None));
        link.allowed = vec![ALPHA, CHARLIE];
        link.refused = vec![BRAVO];
        link.skip = vec![CHARLIE];
        let batch = next_of(&book, &link, &Last::default()).unwrap().unwrap();
        let body = String::from_utf8(batch.body(1)).unwrap();
        assert!(body.contains("Alpha"));
        assert!(!body.contains("Bravo") && !body.contains("Charlie"));
        assert!(!body.contains(&BRAVO.to_string()) && !body.contains(&CHARLIE.to_string()));
    }

    #[test]
    fn the_first_batch_may_be_empty() {
        let (link, mut last) = (link(&[ALPHA]), Last::default());
        let mut book = book(vec![character(ALPHA, "Alpha", silver(1))]);
        let batch = next_of(&book, &link, &last).unwrap().unwrap();
        accept(&mut last, &batch);
        let mut first = |online: &[u64]| {
            book.online = online.to_vec();
            next(&book, &link, &last, true, BODY_MOST, &sha256).unwrap()
        };
        assert_eq!(first(&[]), None);
        assert_eq!(first(&[BRAVO]), None);
        let body = json_of(&first(&[ALPHA]).unwrap());
        assert_eq!(
            (&body["characters"], &body["full"]),
            (&json!([]), &json!(false))
        );
    }

    #[test]
    fn what_is_too_much_goes_in_parts() {
        let items: Vec<Value> = (0..200).map(|_| item("slot")).collect();
        let warehouse =
            json!({"ts": 1, "npc": 1, "capacity": 200, "listed": 1, "items": items.clone()});
        let maps = |count: u32| -> Value {
            let maps = (0..count).map(|map| (format!("warehouse:{map}"), warehouse.clone()));
            Value::Object(maps.collect())
        };
        // The middle one alone is more than one batch may hold.
        let book = book(vec![
            character(ALPHA, "Alpha", maps(3)),
            character(BRAVO, "Bravo", maps(30)),
            character(CHARLIE, "Charlie", maps(2)),
        ]);
        let (link, mut last) = (link(&[ALPHA, BRAVO, CHARLIE]), Last::default());
        let (mut parts, mut sections) = (0, 0);
        while let Some(batch) = next_of(&book, &link, &last).unwrap() {
            let body = batch.body(1_798_700_000);
            assert!(body.len() <= BODY_MOST, "{}", body.len());
            assert_eq!(json_of(&batch)["full"], json!(false));
            sections += batch.sections.values().map(|of| of.len()).sum::<usize>();
            accept(&mut last, &batch);
            parts += 1;
        }
        assert_eq!(sections, 35);
        assert!((2..=4).contains(&parts), "{parts}");
        assert_eq!(
            next(&book, &link, &Last::default(), false, 1000, &sha256),
            Err(Broken::Size)
        );
    }

    /// What comes of a character whose section of this name is spoiled.
    fn spoil(name: &str, spoil: impl FnOnce(&mut Value)) -> Result<Option<Batch>, Broken> {
        let mut sections = all_sections();
        spoil(&mut sections[name]);
        let book = book(vec![character(ALPHA, "Alpha", sections)]);
        next_of(&book, &link(&[ALPHA]), &Last::default())
    }

    fn many(count: usize, more: &str) -> Value {
        Value::Array((0..count).map(|_| item(more)).collect())
    }

    #[test]
    fn every_limit_is_held() {
        assert!(spoil("bag", |bag| bag["items"] = many(64, "slot")).is_ok());
        let result = spoil("bag", |bag| bag["items"] = many(65, "slot"));
        assert_eq!(result, Err(Broken::Bag));
        assert!(spoil("warehouse:1002", |it| it["items"] = many(200, "slot")).is_ok());
        let result = spoil("warehouse:1002", |it| it["items"] = many(201, "slot"));
        assert_eq!(result, Err(Broken::Warehouse));
        for count in [7, 9] {
            let result = spoil("worn", |worn| worn["pieces"] = many(count, "effect"));
            assert_eq!(result, Err(Broken::Worn));
        }
        for (name, expected) in [
            ("n".repeat(32), None),
            ("n".repeat(33), Some(Broken::Name)),
            (String::new(), Some(Broken::Name)),
        ] {
            let book = book(vec![character(ALPHA, &name, silver(1))]);
            let result = next_of(&book, &link(&[ALPHA]), &Last::default());
            assert_eq!(result.err(), expected);
        }
        let ids: Vec<u64> = (1..=65).collect();
        let characters = ids.iter().map(|&uid| character(uid, "Alpha", silver(uid)));
        let mut book = book(characters.collect());
        let result = next_of(&book, &link(&ids), &Last::default());
        assert_eq!(result, Err(Broken::Characters));
        book.characters.pop();
        let batch = next_of(&book, &link(&ids), &Last::default()).unwrap();
        assert_eq!(batch.unwrap().characters(), 64);
    }

    #[test]
    fn no_unknown_key_and_no_odd_value() {
        for name in all_sections().as_object().unwrap().keys() {
            let more = spoil(name, |section| section["guild"] = json!(1));
            assert_eq!(more, Err(Broken::Key), "{name}");
            for odd in [json!("1"), json!(null), json!(-1), json!(1u64 << 53)] {
                let result = spoil(name, |section| section["ts"] = odd);
                assert_eq!(result, Err(Broken::Value), "{name}");
            }
            let missing = spoil(name, |section| {
                section.as_object_mut().unwrap().remove("ts");
            });
            assert_eq!(missing, Err(Broken::Value), "{name}");
        }
        let odd_item = spoil("bag", |bag| bag["items"][0]["name"] = json!("x"));
        assert_eq!(odd_item, Err(Broken::Key));
        let odd_item = spoil("worn", |worn| worn["pieces"][0]["plus"] = json!(null));
        assert_eq!(odd_item, Err(Broken::Value));
        let half = spoil("treasure_bank", |bank| bank["dragonballs"] = json!(1));
        assert_eq!(half, Err(Broken::Value));
        let category = spoil("compose_bank", |bank| bank["amounts"]["a b"] = json!(1));
        assert_eq!(category, Err(Broken::Key));
        for name in ["friends", "warehouse:", "warehouse:x", "warehouse:01"] {
            let mut sections = silver(1);
            sections[name] = json!({"ts": 1, "amount": 1});
            let book = book(vec![character(ALPHA, "Alpha", sections)]);
            let result = next_of(&book, &link(&[ALPHA]), &Last::default());
            assert_eq!(result, Err(Broken::Key), "{name}");
        }
    }
}
