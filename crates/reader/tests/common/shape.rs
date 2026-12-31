//! A strict check of an answer of `book`: the shape of a character that docs/PROTOCOL.md gives
//! in its section 5, and nothing beside it. It reads the JSON itself, so what the reader
//! writes is read by code that it does not share.

#![allow(dead_code)]

use std::collections::BTreeMap;

/// A JSON value, as far as the reader writes any: every number is whole and not below 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(u64),
    Text(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

impl Value {
    pub fn number(&self) -> u64 {
        match self {
            Value::Number(number) => *number,
            other => panic!("no number: {other:?}"),
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Value::Text(text) => text,
            other => panic!("no text: {other:?}"),
        }
    }

    pub fn array(&self) -> &[Value] {
        match self {
            Value::Array(values) => values,
            other => panic!("no array: {other:?}"),
        }
    }

    pub fn object(&self) -> &BTreeMap<String, Value> {
        match self {
            Value::Object(members) => members,
            other => panic!("no object: {other:?}"),
        }
    }

    /// A member that must be there.
    pub fn at(&self, name: &str) -> &Value {
        let member = self.object().get(name);
        member.unwrap_or_else(|| panic!("no {name} in {self:?}"))
    }

    /// The members of an object that must have exactly these.
    fn only(&self, names: &[&str]) -> &BTreeMap<String, Value> {
        let mut names = names.to_vec();
        names.sort_unstable();
        let members = self.object();
        assert!(members.keys().eq(names.iter()), "{names:?}: {self:?}");
        members
    }
}

/// Reads one JSON value that is the whole text. Anything that is not exactly JSON, and a name
/// that comes twice in one object, fails the test.
pub fn json(text: &str) -> Value {
    let mut left = text;
    let value = value(&mut left);
    assert_eq!(left.trim_start(), "", "more after the value");
    value
}

fn take(left: &mut &str, word: &str) -> bool {
    *left = left.trim_start_matches([' ', '\n', '\r', '\t']);
    let rest = left.strip_prefix(word);
    *left = rest.unwrap_or(left);
    rest.is_some()
}

fn value(left: &mut &str) -> Value {
    if take(left, "null") {
        Value::Null
    } else if take(left, "true") {
        Value::Bool(true)
    } else if take(left, "false") {
        Value::Bool(false)
    } else if take(left, "\"") {
        Value::Text(text(left))
    } else if take(left, "[") {
        let mut values = Vec::new();
        if !take(left, "]") {
            loop {
                values.push(value(left));
                if take(left, "]") {
                    break;
                }
                assert!(take(left, ","), "in an array: {left}");
            }
        }
        Value::Array(values)
    } else if take(left, "{") {
        let mut members = BTreeMap::new();
        if !take(left, "}") {
            loop {
                assert!(take(left, "\""), "no name: {left}");
                let name = text(left);
                assert!(take(left, ":"), "no colon: {left}");
                let before = members.insert(name.clone(), value(left));
                assert_eq!(before, None, "{name} comes twice");
                if take(left, "}") {
                    break;
                }
                assert!(take(left, ","), "in an object: {left}");
            }
        }
        Value::Object(members)
    } else {
        let end = left.find(|c: char| !c.is_ascii_digit());
        let (digits, rest) = left.split_at(end.unwrap_or(left.len()));
        assert!(digits == "0" || !digits.starts_with('0'), "{digits}");
        *left = rest;
        Value::Number(digits.parse().expect("a whole number"))
    }
}

/// The rest of a text after its first quotation mark. No test has a character in it that has
/// to be written in another way.
fn text(left: &mut &str) -> String {
    let (text, rest) = left.split_once('"').expect("the end of a text");
    assert!(!text.contains('\\') && !text.chars().any(char::is_control));
    *left = rest;
    text.to_string()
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

fn item(item: &Value, more: &str) {
    let mut names = ITEM.to_vec();
    names.push(more);
    item.only(&names).values().for_each(|one| {
        one.number();
    });
    assert!(item.at("uid").number() > 0 && item.at("type").number() > 0);
}

fn items(section: &Value, most: usize) {
    let items = section.at("items").array();
    assert!(items.len() <= most);
    items.iter().for_each(|one| item(one, "slot"));
    let slots: Vec<u64> = items.iter().map(|one| one.at("slot").number()).collect();
    assert!(slots.windows(2).all(|two| two[0] < two[1]), "{slots:?}");
}

/// Checks a whole answer of `book`, and gives back its characters by their ids.
pub fn book(answer: &str) -> BTreeMap<u64, Value> {
    let answer = json(answer);
    let members = answer.only(&["ok", "rev", "builds", "online", "characters"]);
    assert_eq!(members["ok"], Value::Bool(true));
    members["rev"].number();
    members["builds"].only(&["serial"])["serial"].number();
    for uid in members["online"].array() {
        uid.number();
    }
    let characters = members["characters"].array();
    assert!(characters.len() <= 64);
    let characters = characters.iter().map(|one| {
        character(one);
        (one.at("uid").number(), one.clone())
    });
    characters.collect()
}

fn character(one: &Value) {
    one.only(&["uid", "name", "level", "seen", "sections"]);
    assert!((1..=32).contains(&one.at("name").text().chars().count()));
    assert!(one.at("level").number() > 0);
    let seen = one.at("seen").number();
    assert!(seen > 1_700_000_000, "{seen}");
    for (name, section) in one.at("sections").object() {
        assert!(section.at("ts").number() <= seen + 5, "{name}: {section:?}");
        match name.as_str() {
            "worn" => {
                let pieces = section.only(&["ts", "pieces"])["pieces"].array();
                assert_eq!(pieces.len(), 8);
                let there = pieces.iter().filter(|piece| **piece != Value::Null);
                there.for_each(|piece| item(piece, "effect"));
            }
            "bag" => {
                section.only(&["ts", "items"]);
                items(section, 64);
            }
            "silver" | "warehouse_gold" => {
                section.only(&["ts", "amount"])["amount"].number();
            }
            "treasure_bank" => {
                let names = [
                    "ts",
                    "meteors",
                    "meteors_ts",
                    "dragonballs",
                    "dragonballs_ts",
                ];
                section.only(&names);
            }
            "compose_bank" => {
                section.only(&["ts", "amounts"])["amounts"].object();
            }
            warehouse => {
                let map = warehouse.strip_prefix("warehouse:");
                let map = map.unwrap_or_else(|| panic!("a section {warehouse}"));
                assert!(map.parse::<u32>().is_ok(), "{map}");
                section.only(&["ts", "npc", "capacity", "listed", "items"]);
                for name in ["npc", "listed"] {
                    section.at(name).number();
                }
                if *section.at("capacity") != Value::Null {
                    section.at("capacity").number();
                }
                items(section, 200);
            }
        }
    }
}
