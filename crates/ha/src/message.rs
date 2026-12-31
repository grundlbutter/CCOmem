//! The message for Home Assistant, made from the book that the reader answers with.
//!
//! Format 1 of the integration, in short: a JSON object with `format`, `app`, `sent`,
//! `running`, up to 100 `widgets` and up to 64 `characters`, of 64 KB at most. Every number
//! is a whole number from 0 to 2^53 - 1, or `null` for "not known now", which leaves the
//! last value in Home Assistant as it is. The list of characters is complete each time: a
//! character that is not in it is removed there. A message without the list removes none.

use std::collections::BTreeSet;
use std::fmt;

use serde_json::{Map, Value};

/// The largest whole number the format takes: 2^53 - 1.
const LARGEST: u64 = (1 << 53) - 1;

/// How many characters a message lists at most.
const MOST_CHARACTERS: usize = 64;

/// How many characters of a name, and of the version, are sent at most. The format cuts a
/// text after as many.
const LONGEST_NAME: usize = 64;

/// A message is always smaller than this many bytes. The format allows 64 KB.
const BODY_LIMIT: usize = 64_000;

/// What the app calls itself in a message.
const APP_NAME: &str = "CCOmem";

/// The message that tells Home Assistant what is known now.
///
/// `book` is what the reader answers when it is asked for the book: `online`, the ids of
/// the characters that are in the game now, and `characters`, each with `uid`, `name`,
/// `level`, `seen` and `sections`. Whatever is missing in it or has a wrong type is not
/// known, each value on its own. Nothing in a book is an error, and what is no book at all
/// gives a message that says nothing.
///
/// The five widgets are always there, in this order:
///
/// - `silver`, `warehouse_gold`, `meteors` and `dragonballs`: the sum over every character
///   of the book. A sum with no known part is `null`, and so is one above 2^53 - 1.
///   An id that the book lists twice is one character, as it was seen more recently.
/// - `characters_online`: how many characters of the book are in the game now. `null` when
///   the book does not say who is, or does not say which characters there are.
///
/// The characters are listed with name, online, level and silver:
///
/// - only when the book has a list of characters. Without one the message has no list
///   either, so that Home Assistant keeps the characters it has;
/// - each name once: of two characters with one name, the one seen more recently;
/// - at most 64, the ones seen most recently, in the order of their ids;
/// - with what is no text left out of a name (control characters, and characters that only
///   steer how text is laid out), and the name cut after 64 characters. The integration
///   reads names this way, and names are compared as it reads them. A character without a
///   name that can be read is not listed.
///
/// `app_version` is cut after 64 characters, and `now` is sent as the largest number of the
/// format if it is beyond that.
///
/// When `running` is false the program is closing: every character is offline, and
/// `characters_online` is 0.
///
/// The message is always smaller than 64,000 bytes.
pub fn build(book: &Value, app_version: &str, now: u64, running: bool) -> Vec<u8> {
    build_within(book, app_version, now, running, BODY_LIMIT)
}

/// The same message, kept under `limit` bytes: while it is not, the listed character that
/// was seen longest ago is left out.
///
/// With 64 names of 64 characters a message has about 22,000 bytes at most, so the limit of
/// [`build`] is never met. The rule is here so that this stays true whatever is changed.
fn build_within(book: &Value, app_version: &str, now: u64, running: bool, limit: usize) -> Vec<u8> {
    let characters: Option<Vec<Character>> = book
        .get("characters")
        .and_then(Value::as_array)
        .map(|list| each_id_once(list.iter().map(Character::read).collect()));
    let online: Option<BTreeSet<u64>> = book
        .get("online")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_u64).collect());
    let known = characters.as_deref().unwrap_or_default();
    let in_the_game = |character: &Character| match (&online, character.uid) {
        (Some(online), Some(uid)) => running && online.contains(&uid),
        _ => false,
    };
    let online_count = match (&characters, &online) {
        _ if !running => Some(0),
        (Some(_), Some(_)) => {
            u64::try_from(known.iter().filter(|one| in_the_game(one)).count()).ok()
        }
        _ => None,
    };

    let version: String = app_version.chars().take(LONGEST_NAME).collect();
    let app = object([("name", APP_NAME.into()), ("version", version.into())]);
    let widgets = vec![
        widget(
            "silver",
            "Total Silver",
            sum(known.iter().map(|one| one.silver)),
            Some("silver"),
        ),
        widget(
            "warehouse_gold",
            "Warehouse Gold",
            sum(known.iter().map(|one| one.warehouse_gold)),
            Some("gold"),
        ),
        widget(
            "meteors",
            "Meteors (banked)",
            sum(known.iter().map(|one| one.meteors)),
            None,
        ),
        widget(
            "dragonballs",
            "DragonBalls (banked)",
            sum(known.iter().map(|one| one.dragonballs)),
            None,
        ),
        widget("characters_online", "Characters online", online_count, None),
    ];
    let mut message = Map::new();
    message.insert("format".to_string(), 1.into());
    message.insert("app".to_string(), app);
    message.insert("sent".to_string(), now.min(LARGEST).into());
    message.insert("running".to_string(), running.into());
    message.insert("widgets".to_string(), widgets.into());

    let Some(characters) = &characters else {
        return written(message);
    };
    let mut listed = to_list(characters);
    loop {
        // The most recently seen come first in `listed`. A message has them by their ids.
        let mut rows = listed.clone();
        rows.sort_by(|(name, one), (other_name, other)| {
            (one.id_order(), name).cmp(&(other.id_order(), other_name))
        });
        let rows: Vec<Value> = rows
            .into_iter()
            .map(|(name, one)| {
                object([
                    ("name", name.into()),
                    ("online", in_the_game(one).into()),
                    ("level", one.level.into()),
                    ("silver", one.silver.into()),
                ])
            })
            .collect();
        message.insert("characters".to_string(), rows.into());
        let body = written(message.clone());
        if body.len() < limit || listed.pop().is_none() {
            return body;
        }
    }
}

/// The message that changes nothing in Home Assistant. It is answered like every other
/// message, so it shows whether the address and the key are right.
pub fn test_message() -> Vec<u8> {
    br#"{"format":1,"test":true}"#.to_vec()
}

/// What a message says, without the time it was sent at. Two messages that differ only in
/// that time have equal keys, so a sender can tell whether anything changed.
///
/// It can only be compared. Printed, it shows nothing of the message: that is a person's
/// data.
#[derive(Clone, PartialEq, Eq)]
pub struct ContentKey(Vec<u8>);

impl fmt::Debug for ContentKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContentKey").finish_non_exhaustive()
    }
}

/// The [`ContentKey`] of a message.
///
/// Only what a message says counts: the order of its parts and the blanks between them do
/// not. Bytes that are no message have a key too, equal for the same bytes only.
pub fn content_key(body: &[u8]) -> ContentKey {
    match serde_json::from_slice(body) {
        Ok(Value::Object(mut parts)) => {
            parts.remove("sent");
            ContentKey(written(parts))
        }
        _ => ContentKey(body.to_vec()),
    }
}

/// What a book says of one character. Each part is known or not, on its own.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Character {
    uid: Option<u64>,
    name: Option<String>,
    level: Option<u64>,
    /// When the reader last saw the character. 0 when the book does not say.
    seen: u64,
    silver: Option<u64>,
    warehouse_gold: Option<u64>,
    meteors: Option<u64>,
    dragonballs: Option<u64>,
}

impl Character {
    /// Reads one entry of the list of characters. Of an entry that is no JSON object
    /// nothing is known, so it adds nothing to a message.
    fn read(entry: &Value) -> Character {
        let sections = entry.get("sections");
        let amount = |section: &str, key: &str| {
            let section = sections.and_then(|sections| sections.get(section));
            whole(section.and_then(|section| section.get(key)))
        };
        Character {
            uid: whole(entry.get("uid")),
            name: entry.get("name").and_then(Value::as_str).and_then(shown),
            level: whole(entry.get("level")),
            seen: whole(entry.get("seen")).unwrap_or(0),
            silver: amount("silver", "amount"),
            warehouse_gold: amount("warehouse_gold", "amount"),
            meteors: amount("treasure_bank", "meteors"),
            dragonballs: amount("treasure_bank", "dragonballs"),
        }
    }

    /// Where the character stands in the order of the ids. One without a known id stands
    /// after all others.
    fn id_order(&self) -> u64 {
        self.uid.unwrap_or(u64::MAX)
    }
}

/// The characters with every id once: of two with one id, the one seen more recently. Of two
/// seen at the same time everything else decides, so the order in the book never matters.
/// Characters without a known id all stay.
fn each_id_once(mut characters: Vec<Character>) -> Vec<Character> {
    characters.sort_by(|one, other| other.seen.cmp(&one.seen).then_with(|| one.cmp(other)));
    let mut ids = BTreeSet::new();
    characters.retain(|one| one.uid.is_none_or(|uid| ids.insert(uid)));
    characters
}

/// The characters that a message lists, each with its name: every name once, the most
/// recently seen first, and 64 at most.
///
/// Characters that were seen at the same time are told apart by everything else a message
/// shows of them, so the order in which a book lists them never matters.
fn to_list(characters: &[Character]) -> Vec<(&str, &Character)> {
    let mut listed: Vec<(&str, &Character)> = characters
        .iter()
        .filter_map(|one| Some((one.name.as_deref()?, one)))
        .collect();
    listed.sort_by(|(name, one), (other_name, other)| {
        other.seen.cmp(&one.seen).then_with(|| {
            (one.id_order(), name, one.level, one.silver).cmp(&(
                other.id_order(),
                other_name,
                other.level,
                other.silver,
            ))
        })
    });
    let mut names = BTreeSet::new();
    listed.retain(|(name, _)| names.insert(*name));
    listed.truncate(MOST_CHARACTERS);
    listed
}

/// A whole number of the format: from 0 to 2^53 - 1, written without a fraction. Anything
/// else is not known.
fn whole(value: Option<&Value>) -> Option<u64> {
    value?.as_u64().filter(|number| *number <= LARGEST)
}

/// The sum of the parts that are known. Not known when no part is, and when the sum is
/// more than the format takes.
fn sum(parts: impl Iterator<Item = Option<u64>>) -> Option<u64> {
    parts
        .flatten()
        .fold(None, |total: Option<u64>, part| {
            Some(total.unwrap_or(0).saturating_add(part))
        })
        .filter(|total| *total <= LARGEST)
}

/// A name as a message shows it: without what is no text, and cut after 64 characters.
/// `None` when nothing is left to read.
fn shown(name: &str) -> Option<String> {
    let shown: String = name
        .chars()
        .filter(|character| !no_text(*character))
        .take(LONGEST_NAME)
        .collect();
    (!shown.trim().is_empty()).then_some(shown)
}

/// Whether a character is no text: a control character, a character that only steers how
/// text is laid out (a soft hyphen, a mark for the direction of writing, a space without
/// width and the like), or one of the two that break a line or a paragraph.
///
/// The integration reads every name without these, and it refuses a whole message in which
/// two names are then the same or one is empty. So they are left out here first, and names
/// are compared and cut without them.
fn no_text(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{ad}'
                | '\u{600}'..='\u{605}'
                | '\u{61c}'
                | '\u{6dd}'
                | '\u{70f}'
                | '\u{890}'..='\u{891}'
                | '\u{8e2}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{110bd}'
                | '\u{110cd}'
                | '\u{13430}'..='\u{1343f}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0001}'
                | '\u{e0020}'..='\u{e007f}'
        )
}

/// One widget. A value that is not known is `null`. A widget without a unit is a count.
fn widget(id: &str, name: &str, value: Option<u64>, unit: Option<&str>) -> Value {
    let mut parts = vec![
        ("id", id.into()),
        ("name", name.into()),
        ("value", value.into()),
    ];
    parts.extend(unit.map(|unit| ("unit", unit.into())));
    Value::Object(named(parts))
}

/// A JSON object of these parts.
fn object<const N: usize>(parts: [(&str, Value); N]) -> Value {
    Value::Object(named(parts))
}

/// These parts under their names.
fn named<'a>(parts: impl IntoIterator<Item = (&'a str, Value)>) -> Map<String, Value> {
    parts
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect()
}

/// A JSON object as the bytes that are sent.
fn written(parts: Map<String, Value>) -> Vec<u8> {
    Value::Object(parts).to_string().into_bytes()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::{json, Value};

    use super::{build, build_within, content_key, no_text, test_message};
    use crate::arbitrary::Source;

    /// A made-up time: one minute into the year 2026.
    const NOW: u64 = 1_767_225_660;

    /// The largest whole number the format takes, 2^53 - 1, written out.
    const LARGEST: u64 = 9_007_199_254_740_991;

    /// The ids of the five widgets, in their order.
    const IDS: [&str; 5] = [
        "silver",
        "warehouse_gold",
        "meteors",
        "dragonballs",
        "characters_online",
    ];

    /// The message for the book of [`three`], sent at [`NOW`] by version 0.1.0.
    const MESSAGE_FOR_THREE: &str = r#"{
        "format": 1,
        "app": {"name": "CCOmem", "version": "0.1.0"},
        "sent": 1767225660,
        "running": true,
        "widgets": [
            {"id": "silver", "name": "Total Silver", "value": 1750, "unit": "silver"},
            {"id": "warehouse_gold", "name": "Warehouse Gold", "value": 20000, "unit": "gold"},
            {"id": "meteors", "name": "Meteors (banked)", "value": 12},
            {"id": "dragonballs", "name": "DragonBalls (banked)", "value": 7},
            {"id": "characters_online", "name": "Characters online", "value": 1}
        ],
        "characters": [
            {"name": "Alpha", "online": false, "level": 130, "silver": 1500},
            {"name": "Bravo", "online": true, "level": 77, "silver": 250},
            {"name": "Charlie", "online": false, "level": 15, "silver": null}
        ]
    }"#;

    /// A made-up book: three characters, of which Bravo is in the game now. Alpha has
    /// everything a message counts, Bravo a part of it, and Charlie nothing.
    fn three() -> Value {
        json!({
            "ok": true,
            "rev": 12,
            "builds": {"serial": 3},
            "online": [1002],
            "characters": [
                {
                    "uid": 1001,
                    "name": "Alpha",
                    "level": 130,
                    "seen": 1_767_225_000,
                    "sections": {
                        "worn": {"ts": 1_767_225_000, "pieces": [null, null]},
                        "bag": {"ts": 1_767_225_000, "items": []},
                        "silver": {"ts": 1_767_225_000, "amount": 1500},
                        "warehouse_gold": {"ts": 1_767_220_000, "amount": 20000},
                        "treasure_bank": {
                            "ts": 1_767_220_000,
                            "meteors": 12,
                            "meteors_ts": 1_767_220_000,
                            "dragonballs": 3,
                            "dragonballs_ts": 1_767_220_000,
                        },
                    },
                },
                {
                    "uid": 1002,
                    "name": "Bravo",
                    "level": 77,
                    "seen": 1_767_225_600,
                    "sections": {
                        "silver": {"ts": 1_767_225_600, "amount": 250},
                        "treasure_bank": {
                            "ts": 1_767_225_100,
                            "meteors": null,
                            "meteors_ts": 0,
                            "dragonballs": 4,
                            "dragonballs_ts": 1_767_225_100,
                        },
                    },
                },
                {
                    "uid": 1003,
                    "name": "Charlie",
                    "level": 15,
                    "seen": 1_767_000_000,
                    "sections": {},
                },
            ],
        })
    }

    fn read(body: &[u8]) -> Value {
        serde_json::from_slice(body).expect("a message is JSON")
    }

    /// The message for a book, as version 0.1.0 sends it at [`NOW`].
    fn message(book: &Value, running: bool) -> Value {
        read(&build(book, "0.1.0", NOW, running))
    }

    /// The values of the widgets, in their order.
    fn values(message: &Value) -> Vec<Value> {
        let widgets = message["widgets"].as_array().expect("widgets is a list");
        widgets
            .iter()
            .map(|widget| widget["value"].clone())
            .collect()
    }

    /// The names of the listed characters, in their order.
    fn names(message: &Value) -> Vec<String> {
        let list = message["characters"]
            .as_array()
            .expect("characters is a list");
        list.iter()
            .map(|character| character["name"].as_str().expect("a name is a text"))
            .map(str::to_string)
            .collect()
    }

    /// A book with these characters, of which those with these ids are in the game now.
    fn book_of(characters: Vec<Value>, online: &[u64]) -> Value {
        json!({
            "ok": true,
            "rev": 1,
            "builds": {"serial": 3},
            "online": online,
            "characters": characters,
        })
    }

    /// A character with the four amounts that a message counts, in the order silver,
    /// warehouse gold, meteors, dragonballs. `Value::Null` stands for one that is not known.
    fn counted(uid: u64, name: &str, amounts: [Value; 4]) -> Value {
        let [silver, gold, meteors, dragonballs] = amounts;
        json!({
            "uid": uid,
            "name": name,
            "level": 50,
            "seen": NOW,
            "sections": {
                "silver": {"ts": NOW, "amount": silver},
                "warehouse_gold": {"ts": NOW, "amount": gold},
                "treasure_bank": {
                    "ts": NOW,
                    "meteors": meteors,
                    "meteors_ts": NOW,
                    "dragonballs": dragonballs,
                    "dragonballs_ts": NOW,
                },
            },
        })
    }

    /// A character of which a list shows everything: a name, a level and silver.
    fn listed(uid: u64, name: &str, level: u64, seen: u64, silver: u64) -> Value {
        json!({
            "uid": uid,
            "name": name,
            "level": level,
            "seen": seen,
            "sections": {"silver": {"ts": seen, "amount": silver}},
        })
    }

    /// A book with one character, Alpha, whose `sections` are these.
    fn alpha_with(sections: Value) -> Value {
        let alpha = json!({
            "uid": 1001,
            "name": "Alpha",
            "level": 130,
            "seen": NOW,
            "sections": sections,
        });
        book_of(vec![alpha], &[])
    }

    /// A book with one character whose name is this value.
    fn named(name: Value) -> Value {
        let mut character = listed(1001, "Alpha", 130, NOW, 1500);
        character["name"] = name;
        book_of(vec![character], &[1001])
    }

    #[test]
    fn three_characters_give_this_message() {
        let expected: Value = serde_json::from_str(MESSAGE_FOR_THREE).expect("JSON");

        assert_eq!(message(&three(), true), expected);
    }

    /// The widgets are those of section 7 of the design document, word for word and in its
    /// order.
    #[test]
    fn the_widgets_are_those_of_the_design() {
        let design = include_str!("../../../docs/DESIGN.md");
        let lines: Vec<&str> = design
            .lines()
            .skip_while(|line| !line.starts_with("## 7. "))
            .skip_while(|line| !line.trim_start().starts_with("widgets:"))
            .take_while(|line| !line.trim_start().starts_with("characters:"))
            .collect();
        let quoted = |text: &str| text.split('"').nth(1).map(str::to_string);
        let in_the_design: Vec<Value> = lines
            .iter()
            .map(|line| {
                let line = line.trim_start().trim_start_matches("widgets:");
                let id = line.split_whitespace().next().expect("an id");
                let name = quoted(line).expect("a name in quotes");
                match line.split_once(" unit ") {
                    Some((_, unit)) => json!({
                        "id": id,
                        "name": name,
                        "unit": quoted(unit).expect("a unit in quotes"),
                    }),
                    None => json!({"id": id, "name": name}),
                }
            })
            .collect();
        assert_eq!(in_the_design.len(), 5);

        let mut widgets = message(&three(), true)["widgets"].clone();
        for widget in widgets.as_array_mut().expect("widgets is a list") {
            widget.as_object_mut().expect("an object").remove("value");
        }

        assert_eq!(widgets, Value::Array(in_the_design));
    }

    /// The five widgets are in every message, with their ids, names and units, also when
    /// nothing is known.
    #[test]
    fn the_five_widgets_are_always_there() {
        let expected = json!([
            {"id": "silver", "name": "Total Silver", "value": null, "unit": "silver"},
            {"id": "warehouse_gold", "name": "Warehouse Gold", "value": null, "unit": "gold"},
            {"id": "meteors", "name": "Meteors (banked)", "value": null},
            {"id": "dragonballs", "name": "DragonBalls (banked)", "value": null},
            {"id": "characters_online", "name": "Characters online", "value": null},
        ]);

        assert_eq!(message(&Value::Null, true)["widgets"], expected);
        let ids: Vec<&str> = expected
            .as_array()
            .expect("a list")
            .iter()
            .map(|widget| widget["id"].as_str().expect("an id"))
            .collect();
        assert_eq!(ids, IDS);
    }

    #[test]
    fn a_message_says_who_sent_it_and_when() {
        let message = read(&build(&three(), "9.8.7-made-up", 1_767_300_000, true));

        assert_eq!(message["format"], json!(1));
        assert_eq!(
            message["app"],
            json!({"name": "CCOmem", "version": "9.8.7-made-up"})
        );
        assert_eq!(message["sent"], json!(1_767_300_000));
        assert_eq!(message["running"], json!(true));
    }

    /// A message has these six parts and no other.
    #[test]
    fn a_message_has_six_parts() {
        let message = message(&three(), true);
        let parts: BTreeSet<&str> = message
            .as_object()
            .expect("a message is an object")
            .keys()
            .map(String::as_str)
            .collect();

        assert_eq!(
            parts,
            BTreeSet::from(["format", "app", "sent", "running", "widgets", "characters"])
        );
    }

    /// The format cuts a text after 64 characters, so no more are sent.
    #[test]
    fn a_version_is_cut_to_64_characters() {
        let long = "v".repeat(10_000);
        let wide = "\u{1f600}".repeat(100);

        let message = read(&build(&three(), &long, NOW, true));
        assert_eq!(message["app"]["version"], json!("v".repeat(64)));
        let message = read(&build(&three(), &wide, NOW, true));
        assert_eq!(message["app"]["version"], json!("\u{1f600}".repeat(64)));
        let message = read(&build(&three(), "", NOW, true));
        assert_eq!(message["app"]["version"], json!(""));
    }

    /// The time is a whole number of at most 2^53 - 1, like every number of the format. A
    /// clock that shows more is wrong, and the largest number is sent in its place.
    #[test]
    fn the_time_stays_a_number_of_the_format() {
        for (now, sent) in [
            (0, 0),
            (1, 1),
            (LARGEST - 1, LARGEST - 1),
            (LARGEST, LARGEST),
            (LARGEST + 1, LARGEST),
            (u64::MAX, LARGEST),
        ] {
            let message = read(&build(&three(), "0.1.0", now, true));
            assert_eq!(message["sent"], json!(sent), "at {now}");
        }
    }

    #[test]
    fn each_sum_counts_every_character() {
        let book = book_of(
            vec![
                counted(1, "Alpha", [json!(5), json!(6), json!(7), json!(8)]),
                counted(2, "Bravo", [json!(10), json!(20), json!(30), json!(40)]),
                counted(
                    3,
                    "Charlie",
                    [json!(100), json!(200), json!(300), json!(400)],
                ),
            ],
            &[],
        );

        assert_eq!(
            values(&message(&book, true)),
            [json!(115), json!(226), json!(337), json!(448), json!(0)]
        );
    }

    /// Each of the four sums is null when no character has a known part of it, and the
    /// other three are not touched by that.
    #[test]
    fn a_sum_with_no_known_part_is_null() {
        for missing in 0..4 {
            let mut alpha = [json!(5), json!(6), json!(7), json!(8)];
            let mut bravo = [json!(10), json!(20), json!(30), json!(40)];
            alpha[missing] = Value::Null;
            bravo[missing] = Value::Null;
            let book = book_of(
                vec![counted(1, "Alpha", alpha), counted(2, "Bravo", bravo)],
                &[],
            );

            let mut expected = [json!(15), json!(26), json!(37), json!(48), json!(0)];
            expected[missing] = Value::Null;
            assert_eq!(values(&message(&book, true)), expected, "{}", IDS[missing]);
        }
    }

    /// One known part is enough for a sum, and a part of 0 is a known part.
    #[test]
    fn a_sum_needs_only_one_known_part() {
        for known in 0..4 {
            let mut alpha = [Value::Null, Value::Null, Value::Null, Value::Null];
            let mut bravo = alpha.clone();
            alpha[known] = json!(9);
            let book = book_of(
                vec![
                    counted(1, "Alpha", alpha),
                    counted(2, "Bravo", bravo.clone()),
                ],
                &[],
            );
            let mut expected = [Value::Null, Value::Null, Value::Null, Value::Null, json!(0)];
            expected[known] = json!(9);
            assert_eq!(values(&message(&book, true)), expected, "{}", IDS[known]);

            bravo[known] = json!(0);
            let book = book_of(vec![counted(2, "Bravo", bravo)], &[]);
            expected[known] = json!(0);
            assert_eq!(values(&message(&book, true)), expected, "{}", IDS[known]);
        }
    }

    /// What is missing or of a wrong type is not known, and never an error: the sum is made
    /// of the rest.
    #[test]
    fn silver_of_a_wrong_form_is_not_known() {
        let beyond_all_numbers: Value = serde_json::from_str("18446744073709551616").expect("JSON");
        let not_known = [
            json!({}),
            json!({"silver": {}}),
            json!({"silver": {"ts": NOW}}),
            json!({"silver": {"amount": null}}),
            json!({"silver": {"amount": "1500"}}),
            json!({"silver": {"amount": true}}),
            json!({"silver": {"amount": [1500]}}),
            json!({"silver": {"amount": {"amount": 1500}}}),
            json!({"silver": {"amount": -1}}),
            json!({"silver": {"amount": -1500}}),
            json!({"silver": {"amount": 0.5}}),
            json!({"silver": {"amount": 1500.5}}),
            json!({"silver": {"amount": 1500.0}}),
            json!({"silver": {"amount": 1.5e3}}),
            json!({"silver": {"amount": beyond_all_numbers}}),
            json!({"silver": {"Amount": 1500}}),
            json!({"Silver": {"amount": 1500}}),
            json!({"silver": 1500}),
            json!({"silver": "1500"}),
            json!({"silver": [{"amount": 1500}]}),
            json!({"silver": null}),
            json!({"amount": 1500}),
            Value::Null,
            json!([]),
            json!([{"silver": {"amount": 1500}}]),
            json!("silver"),
            json!(1500),
            json!(true),
        ];

        for sections in not_known {
            let mut book = alpha_with(sections.clone());
            let alone = message(&book, true);
            assert_eq!(values(&alone)[0], Value::Null, "{sections}");
            assert_eq!(
                alone["characters"],
                json!([{"name": "Alpha", "online": false, "level": 130, "silver": null}]),
                "{sections}"
            );

            let bravo = listed(1002, "Bravo", 77, NOW, 250);
            book["characters"]
                .as_array_mut()
                .expect("a list")
                .push(bravo);
            assert_eq!(values(&message(&book, true))[0], json!(250), "{sections}");
        }
    }

    /// The same for the other three amounts. A count of the bank is null while it is not
    /// known, and one count can be known without the other.
    #[test]
    fn other_amounts_of_a_wrong_form() {
        let wrong = [
            Value::Null,
            json!("12"),
            json!(-12),
            json!(12.5),
            json!(12.0),
            json!(false),
            json!([12]),
            json!({"amount": 12}),
            json!(LARGEST + 1),
        ];

        for amount in wrong {
            let gold = alpha_with(json!({"warehouse_gold": {"ts": NOW, "amount": amount}}));
            assert_eq!(values(&message(&gold, true))[1], Value::Null, "{amount}");

            let meteors = alpha_with(json!({
                "treasure_bank": {"ts": NOW, "meteors": amount, "dragonballs": 4},
            }));
            assert_eq!(
                values(&message(&meteors, true))[2..4],
                [Value::Null, json!(4)],
                "{amount}"
            );

            let dragonballs = alpha_with(json!({
                "treasure_bank": {"ts": NOW, "meteors": 12, "dragonballs": amount},
            }));
            assert_eq!(
                values(&message(&dragonballs, true))[2..4],
                [json!(12), Value::Null],
                "{amount}"
            );
        }

        for bank in [json!(12), json!([12, 4]), json!("12"), Value::Null] {
            let book = alpha_with(json!({"treasure_bank": bank}));
            assert_eq!(
                values(&message(&book, true))[2..4],
                [Value::Null, Value::Null],
                "{bank}"
            );
        }
    }

    /// 2^53 - 1 is the largest number of the format, and it is still a value: as an amount,
    /// as a sum, as a level and as a character's silver.
    #[test]
    fn the_largest_number_is_still_a_value() {
        let largest = json!(LARGEST);
        let mut alpha = counted(
            1,
            "Alpha",
            [
                largest.clone(),
                largest.clone(),
                largest.clone(),
                largest.clone(),
            ],
        );
        alpha["level"] = largest.clone();
        alpha["uid"] = largest.clone();
        alpha["seen"] = largest.clone();
        let book = book_of(vec![alpha], &[LARGEST]);

        let message = message(&book, true);

        assert_eq!(
            values(&message),
            [
                largest.clone(),
                largest.clone(),
                largest.clone(),
                largest.clone(),
                json!(1)
            ]
        );
        assert_eq!(
            message["characters"],
            json!([{"name": "Alpha", "online": true, "level": LARGEST, "silver": LARGEST}])
        );
    }

    /// One more than that is not a number of the format: it is not known.
    #[test]
    fn one_above_the_largest_is_not_known() {
        for beyond in [LARGEST + 1, LARGEST + 2, u64::MAX - 1, u64::MAX] {
            let beyond = json!(beyond);
            let mut alpha = counted(
                1,
                "Alpha",
                [
                    beyond.clone(),
                    beyond.clone(),
                    beyond.clone(),
                    beyond.clone(),
                ],
            );
            alpha["level"] = beyond.clone();
            alpha["uid"] = beyond.clone();
            let mut book = book_of(vec![alpha], &[]);
            book["online"] = json!([beyond]);

            let message = message(&book, true);

            assert_eq!(
                values(&message),
                [Value::Null, Value::Null, Value::Null, Value::Null, json!(0)],
                "{beyond}"
            );
            assert_eq!(
                message["characters"],
                json!([{"name": "Alpha", "online": false, "level": null, "silver": null}]),
                "{beyond}"
            );
        }
    }

    /// A sum may be exactly 2^53 - 1. One more, and it is null. Each character's own silver
    /// is shown all the same.
    #[test]
    fn a_sum_at_the_edge_and_one_above() {
        for part in 0..4 {
            let mut alpha = [json!(1), json!(1), json!(1), json!(1)];
            let mut bravo = alpha.clone();
            alpha[part] = json!(LARGEST - 1);
            let at_the_edge = book_of(
                vec![
                    counted(1, "Alpha", alpha.clone()),
                    counted(2, "Bravo", bravo.clone()),
                ],
                &[],
            );
            let mut expected = [json!(2), json!(2), json!(2), json!(2), json!(0)];
            expected[part] = json!(LARGEST);
            assert_eq!(
                values(&message(&at_the_edge, true)),
                expected,
                "{}",
                IDS[part]
            );

            bravo[part] = json!(2);
            let above = book_of(
                vec![counted(1, "Alpha", alpha), counted(2, "Bravo", bravo)],
                &[],
            );
            expected[part] = Value::Null;
            assert_eq!(values(&message(&above, true)), expected, "{}", IDS[part]);
        }

        let both_large = book_of(
            vec![
                listed(1, "Alpha", 1, NOW, LARGEST),
                listed(2, "Bravo", 1, NOW, 1),
            ],
            &[],
        );
        let message = message(&both_large, true);
        assert_eq!(values(&message)[0], Value::Null);
        assert_eq!(message["characters"][0]["silver"], json!(LARGEST));
        assert_eq!(message["characters"][1]["silver"], json!(1));
    }

    /// Many characters with the largest amount: the sum is far beyond every number, and it
    /// is null, not a failure and not a small number.
    #[test]
    fn a_sum_far_too_large_is_null() {
        let with_the_largest = |uid: u64| {
            let largest = json!(LARGEST);
            counted(
                uid,
                &format!("Alpha{uid}"),
                [
                    largest.clone(),
                    largest.clone(),
                    largest.clone(),
                    largest.clone(),
                ],
            )
        };
        let nothing_known = [Value::Null, Value::Null, Value::Null, Value::Null, json!(0)];

        let characters: Vec<Value> = (0..5_000).map(with_the_largest).collect();
        let far_too_large = message(&book_of(characters, &[]), true);
        assert_eq!(values(&far_too_large), nothing_known);

        // 2,048 times the largest amount is 2,048 less than a number of 64 bits can hold. With
        // 2,053 more, a sum that started again from zero would be 5.
        let mut characters: Vec<Value> = (0..2_048).map(with_the_largest).collect();
        let more = json!(2_053);
        characters.push(counted(
            9_999,
            "Bravo",
            [more.clone(), more.clone(), more.clone(), more.clone()],
        ));
        let five_too_large = message(&book_of(characters, &[]), true);
        assert_eq!(values(&five_too_large), nothing_known);
    }

    /// A level that is no whole number of the format is not known. The character is listed
    /// all the same.
    #[test]
    fn a_level_of_a_wrong_form_is_null() {
        let wrong = [
            Value::Null,
            json!("130"),
            json!(-130),
            json!(130.5),
            json!(130.0),
            json!(true),
            json!([130]),
            json!({"level": 130}),
            json!(LARGEST + 1),
        ];

        for level in wrong {
            let mut alpha = listed(1001, "Alpha", 130, NOW, 1500);
            alpha["level"] = level.clone();
            let message = message(&book_of(vec![alpha], &[]), true);
            assert_eq!(
                message["characters"],
                json!([{"name": "Alpha", "online": false, "level": null, "silver": 1500}]),
                "{level}"
            );
        }

        let mut alpha = listed(1001, "Alpha", 130, NOW, 1500);
        alpha.as_object_mut().expect("an object").remove("level");
        let message = message(&book_of(vec![alpha], &[]), true);
        assert_eq!(message["characters"][0]["level"], Value::Null);
    }

    /// Of 70 characters the 64 seen most recently are listed, in the order of their ids.
    /// The sums count all 70.
    #[test]
    fn of_70_the_64_most_recent_in_id_order() {
        // The six that were seen longest ago. They are neither first nor last by their ids.
        let oldest = [2005u64, 2017, 2023, 2042, 2058, 2069];
        // The ids 2001 to 2070, in an order that is neither that of the ids nor that of the
        // times: 37 and 13 have no divisor in common with 70.
        let characters: Vec<Value> = (0..70u64)
            .map(|step| {
                let uid = 2001 + (step * 37) % 70;
                let seen = if oldest.contains(&uid) {
                    1_767_000_000 + uid
                } else {
                    1_767_100_000 + (uid * 13) % 70
                };
                listed(uid, &format!("Alpha{uid}"), 1, seen, 3)
            })
            .collect();
        let ids: BTreeSet<u64> = characters
            .iter()
            .map(|character| character["uid"].as_u64().expect("an id"))
            .collect();
        assert_eq!(ids, (2001..=2070).collect());

        let message = message(&book_of(characters, &[]), true);

        let expected: Vec<String> = (2001..=2070u64)
            .filter(|uid| !oldest.contains(uid))
            .map(|uid| format!("Alpha{uid}"))
            .collect();
        assert_eq!(expected.len(), 64);
        assert_eq!(names(&message), expected);
        assert_eq!(values(&message)[0], json!(210));
    }

    /// With exactly 64 characters, and with 65, the list holds 64.
    #[test]
    fn a_list_holds_64_and_never_65() {
        for count in [63u64, 64, 65, 500] {
            let characters: Vec<Value> = (0..count)
                .map(|uid| listed(uid, &format!("Alpha{uid}"), 1, 1_767_000_000 + uid, 1))
                .collect();
            let all: Vec<u64> = (0..count).collect();

            let message = message(&book_of(characters, &all), true);

            let listed = names(&message);
            assert_eq!(listed.len() as u64, count.min(64), "of {count}");
            // The one seen first is the first to go.
            assert_eq!(listed.contains(&"Alpha0".to_string()), count <= 64);
            assert_eq!(values(&message)[4], json!(count));
        }
    }

    /// The order in the list is that of the ids as numbers, not as texts, and not that of
    /// the book or of the names.
    #[test]
    fn the_list_is_in_the_order_of_the_ids() {
        let book = book_of(
            vec![
                listed(100, "Bravo", 1, NOW, 1),
                listed(9, "Charlie", 1, NOW - 50, 1),
                listed(1000, "Alpha", 1, NOW - 10, 1),
                listed(20, "Alpha2", 1, NOW - 99, 1),
            ],
            &[],
        );

        assert_eq!(
            names(&message(&book, true)),
            ["Charlie", "Alpha2", "Bravo", "Alpha"]
        );
    }

    /// Two characters with one name: the one seen more recently is listed, whichever stands
    /// first in the book. Both are characters of the book, so the sums count both.
    #[test]
    fn of_two_with_one_name_the_later_stays() {
        let earlier = listed(3001, "Alpha", 10, 1_767_000_000, 111);
        let later = listed(3002, "Alpha", 20, 1_767_100_000, 222);
        let bravo = listed(3003, "Bravo", 30, 1_767_050_000, 4);

        for characters in [
            vec![earlier.clone(), later.clone(), bravo.clone()],
            vec![later.clone(), bravo.clone(), earlier.clone()],
        ] {
            let message = message(&book_of(characters, &[3002]), true);

            assert_eq!(
                message["characters"],
                json!([
                    {"name": "Alpha", "online": true, "level": 20, "silver": 222},
                    {"name": "Bravo", "online": false, "level": 30, "silver": 4},
                ])
            );
            assert_eq!(values(&message)[0], json!(337));
        }
    }

    /// The later one stays also when it has the smaller id, and when many have the name.
    #[test]
    fn a_name_is_listed_once_among_many() {
        let characters: Vec<Value> = (0..40u64)
            .map(|step| {
                let seen = 1_767_000_000 + (step * 7) % 40;
                listed(4000 + step, "Alpha", step, seen, step)
            })
            .collect();
        // The one seen last is the one whose step times 7 leaves 39: step 17.
        let message = message(&book_of(characters, &[]), true);

        assert_eq!(
            message["characters"],
            json!([{"name": "Alpha", "online": false, "level": 17, "silver": 17}])
        );
    }

    /// A name that stands twice takes one place in the list, and the other place goes to
    /// the next character: of 70 characters of which the ten seen last share a name, 61 are
    /// listed.
    #[test]
    fn a_name_twice_leaves_room_for_another() {
        let characters: Vec<Value> = (0..70u64)
            .map(|step| {
                let name = if step < 60 {
                    format!("Alpha{step}")
                } else {
                    "Bravo".to_string()
                };
                listed(5000 + step, &name, 1, 1_767_000_000 + step, 1)
            })
            .collect();

        let listed = names(&message(&book_of(characters, &[]), true));

        assert_eq!(listed.len(), 61);
        assert_eq!(listed.iter().filter(|name| *name == "Bravo").count(), 1);
        assert!(listed.contains(&"Alpha0".to_string()));
    }

    /// Characters that were seen at the same time are told apart by their ids, the lower
    /// one first: of two with one name the one with the lower id stays, and of 65 the one
    /// with the highest id is left out. Nothing else decides, and not the order of the book.
    #[test]
    fn seen_at_one_time_the_lower_id_is_first() {
        // The higher id has the lower level and less silver.
        let low = listed(7, "Alpha", 50, NOW, 500);
        let high = listed(8, "Alpha", 10, NOW, 100);
        for characters in [vec![low.clone(), high.clone()], vec![high, low]] {
            let message = message(&book_of(characters, &[]), true);
            assert_eq!(
                message["characters"],
                json!([{"name": "Alpha", "online": false, "level": 50, "silver": 500}])
            );
        }

        let mut characters: Vec<Value> = (1..=65u64)
            .map(|uid| listed(uid, &format!("Alpha{uid}"), 100 - uid, NOW, 100 - uid))
            .collect();
        for _ in 0..2 {
            let listed = names(&message(&book_of(characters.clone(), &[]), true));
            assert_eq!(listed.len(), 64);
            assert!(!listed.contains(&"Alpha65".to_string()));
            characters.reverse();
        }
    }

    /// Characters of which a book gives neither a time nor an id cannot be told apart by
    /// these. The message is the same all the same, whatever their order in the book: the
    /// name decides, then the level, then the silver, each time the lower one first.
    #[test]
    fn without_time_and_id_the_rest_decides() {
        let bare = |name: &str, level: u64, silver: u64| {
            let mut character = listed(0, name, level, 0, silver);
            let parts = character.as_object_mut().expect("an object");
            parts.remove("uid");
            parts.remove("seen");
            character
        };
        // One name three times: the lowest level stays, and of two with that level the one
        // with less silver.
        let mut one_name = vec![
            bare("Alpha", 20, 1),
            bare("Alpha", 10, 500),
            bare("Alpha", 10, 100),
        ];
        // 65 names: the last one in the order of the letters is left out.
        let mut many: Vec<Value> = (10..75u64)
            .map(|step| bare(&format!("Bravo{step}"), 1, 1))
            .collect();

        for _ in 0..3 {
            one_name.rotate_left(1);
            assert_eq!(
                message(&book_of(one_name.clone(), &[]), true)["characters"],
                json!([{"name": "Alpha", "online": false, "level": 10, "silver": 100}])
            );

            many.rotate_left(20);
            let listed = names(&message(&book_of(many.clone(), &[]), true));
            assert_eq!(listed.len(), 64);
            assert!(!listed.contains(&"Bravo74".to_string()));
        }
    }

    /// Names are told apart exactly: by capital letters and by blanks too.
    #[test]
    fn names_that_differ_at_all_are_two() {
        let book = book_of(
            vec![
                listed(1, "Alpha", 1, NOW, 1),
                listed(2, "alpha", 1, NOW, 1),
                listed(3, "Alpha ", 1, NOW, 1),
                listed(4, " Alpha", 1, NOW, 1),
                listed(5, "Al pha", 1, NOW, 1),
            ],
            &[],
        );

        assert_eq!(
            names(&message(&book, true)),
            ["Alpha", "alpha", "Alpha ", " Alpha", "Al pha"]
        );
    }

    #[test]
    fn a_name_of_100_characters_is_cut_to_64() {
        let long = "Alpha".repeat(20);
        assert_eq!(long.chars().count(), 100);

        let message = message(&named(json!(long)), true);

        let expected = format!("{}Alph", "Alpha".repeat(12));
        assert_eq!(names(&message), [expected]);
    }

    /// The cut counts characters, not bytes, and never cuts a character in two.
    #[test]
    fn a_name_is_cut_by_characters_not_bytes() {
        for letter in ["\u{e4}", "\u{4e2d}", "\u{1f600}"] {
            let cut = message(&named(json!(letter.repeat(100))), true);
            assert_eq!(names(&cut), [letter.repeat(64)]);

            let whole = message(&named(json!(letter.repeat(64))), true);
            assert_eq!(names(&whole), [letter.repeat(64)]);
        }
    }

    /// Two long names that are the same up to the cut are one name in a message.
    #[test]
    fn names_alike_up_to_the_cut_are_one() {
        let start = "Bravo".repeat(13);
        let book = book_of(
            vec![
                listed(1, &format!("{start}-one"), 10, 1_767_000_000, 1),
                listed(2, &format!("{start}-two"), 20, 1_767_100_000, 2),
            ],
            &[],
        );

        let message = message(&book, true);

        assert_eq!(
            message["characters"],
            json!([{"name": start[..64], "online": false, "level": 20, "silver": 2}])
        );
    }

    /// A quote, a backslash and a letter outside ASCII: the message is valid JSON in UTF-8,
    /// and the name in it is the same name.
    #[test]
    fn a_name_with_odd_characters_stays_whole() {
        let odd = [
            "Al\"pha\\ Br\u{e4}vo",
            "\"\"\"",
            "\\\\",
            "\\\"",
            "Alpha\\",
            "{\"name\": \"Bravo\"}",
            "</script>",
            "Alpha, Bravo & Charlie's",
            "\u{4e2d}\u{6587}",
            "\u{1f600}\u{1f600}",
            "\u{e9}\u{301}",
        ];

        for name in odd {
            let body = build(&named(json!(name)), "0.1.0", NOW, true);
            let text = std::str::from_utf8(&body).expect("a message is UTF-8");
            let message: Value = serde_json::from_str(text).expect("a message is JSON");

            assert_eq!(
                message["characters"],
                json!([{"name": name, "online": true, "level": 130, "silver": 1500}]),
                "{name}"
            );
        }
    }

    /// Control characters, characters that only steer how text is laid out, and the two
    /// that break a line or a paragraph are no text. The integration reads a name without
    /// them, so they are left out before names are compared and cut.
    #[test]
    fn what_is_no_text_is_left_out_of_a_name() {
        let name = "\u{feff}Al\u{0}p\u{7}h\u{ad}a\u{200b} \u{2028}B\u{202e}r\u{85}avo\n";

        let message = message(&named(json!(name)), true);

        assert_eq!(names(&message), ["Alpha Bravo"]);
    }

    /// So two names that differ only in such a character are one name, and the cut counts
    /// only what is text.
    #[test]
    fn names_that_differ_in_no_text_are_one() {
        let book = book_of(
            vec![
                listed(1, "Alpha", 10, 1_767_000_000, 1),
                listed(2, "Al\u{200b}pha", 20, 1_767_100_000, 2),
                listed(3, "\u{0}Alpha\u{0}", 30, 1_767_050_000, 3),
            ],
            &[],
        );
        assert_eq!(
            message(&book, true)["characters"],
            json!([{"name": "Alpha", "online": false, "level": 20, "silver": 2}])
        );

        let spread_out = "A\u{200b}".repeat(100);
        let message = message(&named(json!(spread_out)), true);
        assert_eq!(names(&message), ["A".repeat(64)]);
    }

    /// The characters that are no text are the 65 control characters and 172 others.
    #[test]
    fn the_characters_that_are_no_text() {
        let all = || (0..=0x10_ffff_u32).filter_map(char::from_u32);

        assert_eq!(all().filter(|c| no_text(*c)).count(), 237);
        assert_eq!(all().filter(|c| c.is_control()).count(), 65);
        assert!(all().filter(|c| c.is_control()).all(no_text));

        // The first and the last of each run of them.
        let no_text_at = [
            0x0, 0x1f, 0x7f, 0x9f, 0xad, 0x600, 0x605, 0x61c, 0x6dd, 0x70f, 0x890, 0x891, 0x8e2,
            0x180e, 0x200b, 0x200f, 0x2028, 0x202e, 0x2060, 0x2064, 0x2066, 0x206f, 0xfeff, 0xfff9,
            0xfffb, 0x110bd, 0x110cd, 0x13430, 0x1343f, 0x1bca0, 0x1bca3, 0x1d173, 0x1d17a,
            0xe0001, 0xe0020, 0xe007f,
        ];
        for point in no_text_at {
            let character = char::from_u32(point).expect("a character");
            assert!(no_text(character), "{point:x}");
        }
        // What stands right beside them, and other things that are text: letters, signs,
        // and every blank that is not a control character.
        let text_at = [
            0x20, 0x21, 0x41, 0x7e, 0xa0, 0xa1, 0xac, 0xae, 0xe4, 0x5ff, 0x606, 0x61b, 0x61d,
            0x6dc, 0x6de, 0x70e, 0x710, 0x88f, 0x892, 0x8e1, 0x8e3, 0x180d, 0x180f, 0x1680, 0x2000,
            0x200a, 0x2010, 0x2027, 0x202f, 0x205f, 0x2065, 0x2070, 0x3000, 0x4e2d, 0xfefe, 0xfff8,
            0xfffc, 0xfffd, 0x110bc, 0x110be, 0x110cc, 0x110ce, 0x1342f, 0x13440, 0x1bc9f, 0x1bca4,
            0x1d172, 0x1d17b, 0x1f600, 0xe0000, 0xe0002, 0xe001f, 0xe0080, 0x10ffff,
        ];
        for point in text_at {
            let character = char::from_u32(point).expect("a character");
            assert!(!no_text(character), "{point:x}");
        }
    }

    /// A character without a name that can be read is not listed: the format knows a
    /// character by its name. Its silver is counted, and it counts as online.
    #[test]
    fn without_a_name_it_is_not_listed() {
        let no_name = [
            Value::Null,
            json!(""),
            json!(" "),
            json!("   "),
            json!("\u{a0}\u{3000}\u{2003}"),
            json!("\u{0}\u{200b}\u{feff}"),
            json!(" \t\r\n "),
            json!(7),
            json!(true),
            json!(["Alpha"]),
            json!({"name": "Alpha"}),
        ];

        for name in no_name {
            let message = message(&named(name.clone()), true);
            assert_eq!(message["characters"], json!([]), "{name}");
            assert_eq!(values(&message)[0], json!(1500), "{name}");
            assert_eq!(values(&message)[4], json!(1), "{name}");
        }

        let mut book = named(json!("Alpha"));
        book["characters"][0]
            .as_object_mut()
            .expect("an object")
            .remove("name");
        let message = message(&book, true);
        assert_eq!(message["characters"], json!([]));
        assert_eq!(values(&message)[0], json!(1500));
    }

    /// What stands in the list of characters and is no object says nothing of a character.
    #[test]
    fn what_is_no_object_is_no_character() {
        let mut book = three();
        let list = book["characters"].as_array_mut().expect("a list");
        list.insert(0, Value::Null);
        list.insert(2, json!("Alpha2"));
        list.insert(3, json!([{"uid": 1, "name": "Alpha2"}]));
        list.push(json!(1002));
        list.push(json!(true));
        let expected: Value = serde_json::from_str(MESSAGE_FOR_THREE).expect("JSON");

        assert_eq!(message(&book, true), expected);
    }

    /// A character whose id is not known cannot be in the game as far as the book says, and
    /// stands after those with an id.
    #[test]
    fn without_an_id_listed_last_and_offline() {
        let mut no_id = listed(0, "Alpha", 10, NOW, 1);
        no_id.as_object_mut().expect("an object").remove("uid");
        let mut text_id = listed(0, "Bravo", 20, NOW, 2);
        text_id["uid"] = json!("1002");
        let mut negative_id = listed(0, "Charlie", 30, NOW, 3);
        negative_id["uid"] = json!(-1003);
        let with_id = listed(LARGEST, "Alpha2", 40, NOW - 500, 4);
        let mut book = book_of(vec![no_id, text_id, negative_id, with_id], &[]);
        book["online"] = json!(["1002", -1003, null, 0]);

        let message = message(&book, true);

        assert_eq!(
            message["characters"],
            json!([
                {"name": "Alpha2", "online": false, "level": 40, "silver": 4},
                {"name": "Alpha", "online": false, "level": 10, "silver": 1},
                {"name": "Bravo", "online": false, "level": 20, "silver": 2},
                {"name": "Charlie", "online": false, "level": 30, "silver": 3},
            ])
        );
        assert_eq!(values(&message)[4], json!(0));
    }

    /// A character whose time is not known counts as seen longest ago.
    #[test]
    fn without_a_time_it_was_seen_longest_ago() {
        let mut characters: Vec<Value> = (1..=64u64)
            .map(|uid| listed(uid, &format!("Alpha{uid}"), 1, uid, 1))
            .collect();
        let mut no_time = listed(500, "Bravo", 1, NOW, 1);
        no_time.as_object_mut().expect("an object").remove("seen");
        let mut text_time = listed(501, "Charlie", 1, NOW, 1);
        text_time["seen"] = json!("1767225660");
        characters.insert(10, no_time);
        characters.insert(20, text_time);

        let listed = names(&message(&book_of(characters, &[]), true));

        assert_eq!(listed.len(), 64);
        assert!(!listed.contains(&"Bravo".to_string()));
        assert!(!listed.contains(&"Charlie".to_string()));
    }

    #[test]
    fn everyone_in_the_game_is_counted() {
        let mut book = three();
        for (online, count) in [
            (json!([]), 0),
            (json!([1002]), 1),
            (json!([1003, 1001]), 2),
            (json!([1001, 1002, 1003]), 3),
        ] {
            book["online"] = online.clone();
            let message = message(&book, true);

            assert_eq!(values(&message)[4], json!(count), "{online}");
            let in_the_game: Vec<Value> = message["characters"]
                .as_array()
                .expect("a list")
                .iter()
                .filter(|character| character["online"] == json!(true))
                .map(|character| character["name"].clone())
                .collect();
            assert_eq!(in_the_game.len(), count, "{online}");
        }
    }

    /// Only an id that is a whole number, and that a character of the book has, counts. An
    /// id that stands twice counts once.
    #[test]
    fn only_known_characters_count_as_online() {
        let mut book = three();
        book["online"] = json!([
            1002,
            1002,
            9999,
            "1001",
            -1001,
            1001.0,
            1001.5,
            null,
            true,
            [1003],
            {"uid": 1003},
        ]);

        let message = message(&book, true);

        assert_eq!(values(&message)[4], json!(1));
        let expected: Value = serde_json::from_str(MESSAGE_FOR_THREE).expect("JSON");
        assert_eq!(message["characters"], expected["characters"]);
    }

    /// How many are in the game is not known when the book does not say who is, or does
    /// not say which characters there are. Nobody is shown as being in the game then.
    #[test]
    fn who_is_online_can_be_not_known() {
        let wrong = [
            Value::Null,
            json!(1002),
            json!("1002"),
            json!({"1002": true}),
            json!(true),
        ];
        for online in wrong {
            let mut book = three();
            book["online"] = online.clone();
            let message = message(&book, true);

            assert_eq!(
                values(&message),
                [json!(1750), json!(20000), json!(12), json!(7), Value::Null],
                "{online}"
            );
            assert_eq!(names(&message), ["Alpha", "Bravo", "Charlie"]);
            for character in message["characters"].as_array().expect("a list") {
                assert_eq!(character["online"], json!(false), "{online}");
            }
        }

        let mut book = three();
        book.as_object_mut().expect("an object").remove("online");
        assert_eq!(values(&message(&book, true))[4], Value::Null);

        let mut book = three();
        book.as_object_mut()
            .expect("an object")
            .remove("characters");
        assert_eq!(values(&message(&book, true))[4], Value::Null);
    }

    /// When the program is closing, every character is offline and nobody is in the game,
    /// whatever the book says. The rest of the message is the same.
    #[test]
    fn not_running_means_nobody_is_online() {
        let mut expected: Value = serde_json::from_str(MESSAGE_FOR_THREE).expect("JSON");
        expected["running"] = json!(false);
        expected["widgets"][4]["value"] = json!(0);
        expected["characters"][1]["online"] = json!(false);

        assert_eq!(message(&three(), false), expected);

        let mut everyone = three();
        everyone["online"] = json!([1001, 1002, 1003]);
        assert_eq!(message(&everyone, false), expected);

        // Also when the book does not say who is in the game.
        let mut nobody_known = three();
        nobody_known["online"] = Value::Null;
        assert_eq!(message(&nobody_known, false), expected);
    }

    /// What is no book says nothing: every widget is null, which leaves its last value in
    /// Home Assistant as it is. The message has no list of characters at all, because a
    /// list would be complete, and an empty one would remove every character there.
    #[test]
    fn what_is_no_book_says_nothing() {
        let no_books = [
            Value::Null,
            json!([]),
            json!([1001, 1002]),
            json!([{"characters": [], "online": []}]),
            json!("a text"),
            json!(""),
            json!({}),
            json!(7),
            json!(true),
            json!({"ok": false, "err": "busy", "msg": "made up"}),
            json!({"Characters": [], "Online": []}),
        ];

        for book in no_books {
            let running = message(&book, true);
            assert_eq!(
                running,
                json!({
                    "format": 1,
                    "app": {"name": "CCOmem", "version": "0.1.0"},
                    "sent": NOW,
                    "running": true,
                    "widgets": [
                        {"id": "silver", "name": "Total Silver", "value": null, "unit": "silver"},
                        {
                            "id": "warehouse_gold",
                            "name": "Warehouse Gold",
                            "value": null,
                            "unit": "gold",
                        },
                        {"id": "meteors", "name": "Meteors (banked)", "value": null},
                        {"id": "dragonballs", "name": "DragonBalls (banked)", "value": null},
                        {"id": "characters_online", "name": "Characters online", "value": null},
                    ],
                }),
                "{book}"
            );

            let closing = message(&book, false);
            assert!(closing.get("characters").is_none(), "{book}");
            assert_eq!(closing["running"], json!(false), "{book}");
            assert_eq!(
                values(&closing),
                [Value::Null, Value::Null, Value::Null, Value::Null, json!(0)],
                "{book}"
            );
        }
    }

    /// The same when only the list of characters is missing or is no list.
    #[test]
    fn without_a_list_no_list_is_sent() {
        let wrong = [
            Value::Null,
            json!({"1001": {"name": "Alpha"}}),
            json!("Alpha"),
            json!(3),
            json!(false),
        ];
        for characters in wrong {
            let mut book = three();
            book["characters"] = characters.clone();
            let message = message(&book, true);

            assert!(message.get("characters").is_none(), "{characters}");
            assert_eq!(
                values(&message),
                [
                    Value::Null,
                    Value::Null,
                    Value::Null,
                    Value::Null,
                    Value::Null
                ],
                "{characters}"
            );
        }
    }

    /// A book that knows no character is another thing: its list is there and empty, and
    /// nobody is in the game.
    #[test]
    fn a_book_without_characters_lists_none() {
        for online in [json!([]), json!([1001, 1002])] {
            let book = json!({"ok": true, "rev": 1, "online": online, "characters": []});
            let message = message(&book, true);

            assert_eq!(message["characters"], json!([]));
            assert_eq!(
                values(&message),
                [Value::Null, Value::Null, Value::Null, Value::Null, json!(0)]
            );
        }
    }

    /// The order in which a book lists its characters, and those in the game, does not
    /// change the message.
    #[test]
    fn the_order_of_a_book_does_not_matter() {
        let book = three();
        let mut turned = three();
        turned["characters"]
            .as_array_mut()
            .expect("a list")
            .reverse();
        turned["online"] = json!([9999, 1002]);
        let mut other = three();
        other["characters"]
            .as_array_mut()
            .expect("a list")
            .rotate_left(1);

        let body = build(&book, "0.1.0", NOW, true);

        assert_eq!(build(&turned, "0.1.0", NOW, true), body);
        assert_eq!(build(&other, "0.1.0", NOW, true), body);
    }

    /// The longest message there can be: 64 characters whose names are 64 of the widest
    /// characters, with the largest numbers everywhere. A character that is not in the game
    /// takes one byte more than one that is. It has about 22,000 bytes, far under the
    /// limit, so no character is ever left out for its size.
    #[test]
    fn the_longest_message_is_under_the_limit() {
        let wide = "\u{1f600}".repeat(63);
        let characters: Vec<Value> = (0..64u32)
            .map(|step| {
                let first = char::from_u32(0x1f600 + step).expect("a character");
                let largest = json!(LARGEST);
                let mut character = counted(
                    LARGEST - u64::from(step),
                    &format!("{first}{wide}"),
                    [
                        largest.clone(),
                        largest.clone(),
                        largest.clone(),
                        largest.clone(),
                    ],
                );
                character["level"] = largest;
                character
            })
            .collect();
        let version = "\u{1f600}".repeat(64);

        let body = build(&book_of(characters, &[]), &version, LARGEST, true);

        let message = read(&body);
        let listed = names(&message);
        assert_eq!(listed.len(), 64);
        for name in &listed {
            assert_eq!(name.chars().count(), 64);
            assert_eq!(name.len(), 256);
        }
        for character in message["characters"].as_array().expect("a list") {
            assert_eq!(character["level"], json!(LARGEST));
            assert_eq!(character["silver"], json!(LARGEST));
            assert_eq!(character["online"], json!(false));
        }
        assert_eq!(message["sent"], json!(LARGEST));
        assert!(body.len() > 22_000, "{} bytes", body.len());
        assert!(body.len() < 23_000, "{} bytes", body.len());
    }

    /// A book far larger than a message may be: a thousand characters with names of ten
    /// thousand characters. The message stays under 64,000 bytes.
    #[test]
    fn a_huge_book_gives_a_message_that_fits() {
        let characters: Vec<Value> = (0..1_000u64)
            .map(|uid| {
                let name = format!("{uid}-{}", "\u{4e2d}\"\\".repeat(3_400));
                listed(uid, &name, 140, 1_767_000_000 + uid, LARGEST)
            })
            .collect();
        let book = book_of(characters, &[]);
        assert!(book.to_string().len() > 10_000_000);

        let body = build(&book, "0.1.0", NOW, true);

        assert!(body.len() < 64_000, "{} bytes", body.len());
        let listed = names(&read(&body));
        assert_eq!(listed.len(), 64);
        assert!(listed.iter().all(|name| name.chars().count() == 64));
    }

    /// When a message would not be under the limit, characters are left out of it, the one
    /// seen longest ago first, until it is. A limit this small cannot be met with the limit
    /// of the format, so the rule is held here with smaller ones.
    #[test]
    fn over_the_limit_the_oldest_are_dropped() {
        // In the order of their ids. By the time they were seen: Alpha2, Bravo, Bravo2,
        // Alpha, Charlie.
        let book = book_of(
            vec![
                listed(1, "Alpha", 1, 1_767_000_400, 1),
                listed(2, "Bravo", 1, 1_767_000_200, 1),
                listed(3, "Charlie", 1, 1_767_000_500, 1),
                listed(4, "Alpha2", 1, 1_767_000_100, 1),
                listed(5, "Bravo2", 1, 1_767_000_300, 1),
            ],
            &[1, 2, 3, 4, 5],
        );
        let within = |limit: usize| build_within(&book, "0.1.0", NOW, true, limit);
        let whole = within(usize::MAX);
        assert_eq!(
            names(&read(&whole)),
            ["Alpha", "Bravo", "Charlie", "Alpha2", "Bravo2"]
        );
        assert_eq!(whole, build(&book, "0.1.0", NOW, true));

        // One byte more than it needs: nothing is left out.
        assert_eq!(within(whole.len() + 1), whole);

        // As many bytes as it has is not under the limit: the oldest one goes.
        let mut limit = whole.len();
        for expected in [
            vec!["Alpha", "Bravo", "Charlie", "Bravo2"],
            vec!["Alpha", "Charlie", "Bravo2"],
            vec!["Alpha", "Charlie"],
            vec!["Charlie"],
            vec![],
        ] {
            let body = within(limit);
            assert!(body.len() < limit, "{} is not under {limit}", body.len());
            let message = read(&body);
            assert_eq!(names(&message), expected);
            // The rest of the message is as it was: the sums still count everyone.
            assert_eq!(message["widgets"], read(&whole)["widgets"]);
            limit = body.len();
        }

        // With no character left there is nothing more to leave out.
        let smallest = within(0);
        assert_eq!(read(&smallest)["characters"], json!([]));
        assert_eq!(within(1), smallest);
        assert_eq!(within(limit), smallest);
    }

    #[test]
    fn the_test_message_is_these_bytes() {
        assert_eq!(test_message(), br#"{"format":1,"test":true}"#);
    }

    /// Two messages that differ only in the time they were sent at have the same key.
    #[test]
    fn the_key_is_the_same_whenever_sent() {
        let first = build(&three(), "0.1.0", NOW, true);

        for later in [NOW + 1, NOW + 30, NOW + 300, 0, LARGEST] {
            let second = build(&three(), "0.1.0", later, true);
            assert_ne!(first, second);
            assert_eq!(content_key(&first), content_key(&second), "at {later}");
        }
        assert_eq!(content_key(&first), content_key(&first));
    }

    /// Every other change gives another key.
    #[test]
    fn the_key_differs_for_any_other_change() {
        let mut bodies = vec![
            build(&three(), "0.1.0", NOW, true),
            build(&three(), "0.1.0", NOW, false),
            build(&three(), "0.1.1", NOW, true),
            build(&Value::Null, "0.1.0", NOW, true),
            build(&Value::Null, "0.1.0", NOW, false),
            build(&book_of(Vec::new(), &[]), "0.1.0", NOW, true),
            test_message(),
        ];
        let mut changed = |change: &dyn Fn(&mut Value)| {
            let mut book = three();
            change(&mut book);
            bodies.push(build(&book, "0.1.0", NOW, true));
        };
        changed(&|book| book["online"] = json!([]));
        changed(&|book| book["online"] = json!([1001]));
        changed(&|book| book["online"] = json!([1001, 1002]));
        changed(&|book| book["online"] = Value::Null);
        changed(&|book| book["characters"][0]["name"] = json!("Alpha2"));
        changed(&|book| book["characters"][0]["name"] = json!("alpha"));
        changed(&|book| book["characters"][0]["level"] = json!(131));
        changed(&|book| book["characters"][2]["level"] = Value::Null);
        changed(&|book| book["characters"][0]["sections"]["silver"]["amount"] = json!(1501));
        changed(&|book| book["characters"][0]["sections"]["silver"]["amount"] = Value::Null);
        changed(&|book| book["characters"][0]["sections"]["warehouse_gold"]["amount"] = json!(1));
        changed(&|book| book["characters"][0]["sections"]["treasure_bank"]["meteors"] = json!(1));
        changed(&|book| {
            book["characters"][1]["sections"]["treasure_bank"]["dragonballs"] = json!(5)
        });
        changed(&|book| book["characters"][2]["sections"] = json!({"silver": {"amount": 0}}));
        changed(&|book| {
            book["characters"].as_array_mut().expect("a list").pop();
        });
        changed(&|book| {
            let one_more = listed(1004, "Alpha2", 1, NOW, 0);
            book["characters"]
                .as_array_mut()
                .expect("a list")
                .push(one_more);
        });

        let keys: Vec<_> = bodies.iter().map(|body| content_key(body)).collect();
        for (at, key) in keys.iter().enumerate() {
            for (other_at, other) in keys.iter().enumerate() {
                assert_eq!(key == other, at == other_at, "{at} and {other_at}");
            }
        }
    }

    /// The key is made of what a message says: the order of its parts and the blanks
    /// between them say nothing.
    #[test]
    fn the_key_is_of_what_a_message_says() {
        let test = content_key(&test_message());

        assert_eq!(content_key(br#"{"test": true, "format": 1}"#), test);
        assert_eq!(
            content_key(b" {\n\"format\" : 1,\n\"sent\" : 5,\n\"test\" : true\n} "),
            test
        );
        assert_ne!(content_key(br#"{"format":1,"test":false}"#), test);
        assert_ne!(content_key(br#"{"format":1,"test":true,"x":1}"#), test);
        assert_ne!(content_key(br#"{"format":1}"#), test);
        // Only the time of the message itself is left out, not a key of that name further
        // inside.
        assert_ne!(
            content_key(br#"{"format":1,"test":true,"app":{"sent":1}}"#),
            content_key(br#"{"format":1,"test":true,"app":{"sent":2}}"#)
        );
    }

    /// What is no message has a key all the same: equal for the same bytes and for nothing
    /// else.
    #[test]
    fn what_is_no_message_has_a_key_too() {
        let no_messages: [&[u8]; 9] = [
            b"",
            b" ",
            b"not JSON",
            b"null",
            b"[1, 2]",
            b"[1, 3]",
            b"\"sent\"",
            b"\xff\xfe\x00",
            b"{\"format\":1,",
        ];

        for (at, body) in no_messages.iter().enumerate() {
            for (other_at, other) in no_messages.iter().enumerate() {
                assert_eq!(
                    content_key(body) == content_key(other),
                    at == other_at,
                    "{at} and {other_at}"
                );
            }
            assert_ne!(content_key(body), content_key(&test_message()));
            assert_ne!(content_key(body), content_key(b"{}"));
        }

        // Nor do made-up bytes of any kind make it fail.
        let mut source = Source::new(53);
        for round in 0..500 {
            let body = source.body();
            assert_eq!(content_key(&body), content_key(&body), "round {round}");
        }
    }

    /// A key that is printed shows nothing of the message: it holds a person's data.
    #[test]
    fn a_key_that_is_printed_shows_no_content() {
        let key = content_key(&build(&three(), "0.1.0", NOW, true));

        let shown = format!("{key:?} {key:#?}");

        for hidden in ["Alpha", "Bravo", "Charlie", "1750", "20000", "silver"] {
            assert!(!shown.contains(hidden), "{shown}");
        }
        let as_bytes: Vec<String> = "Alpha".bytes().map(|byte| byte.to_string()).collect();
        let packed: String = shown.split_whitespace().collect();
        assert!(!packed.contains(&as_bytes.join(",")), "{shown}");
        assert!(shown.starts_with("ContentKey"), "{shown}");
    }

    /// One of the four sums, counted from the book in another way than the code under test
    /// counts it.
    fn counted_again(book: &Value, section: &str, key: &str) -> Value {
        let Some(list) = book["characters"].as_array() else {
            return Value::Null;
        };
        let mut total = 0u128;
        let mut known = false;
        for character in list.iter().filter(|character| character.is_object()) {
            match character["sections"][section][key].as_u64() {
                Some(amount) if amount <= LARGEST => {
                    total += u128::from(amount);
                    known = true;
                }
                _ => {}
            }
        }
        match u64::try_from(total) {
            Ok(total) if known && total <= LARGEST => json!(total),
            _ => Value::Null,
        }
    }

    /// The names that a list for this book must hold, whatever their order: each name that
    /// can be read, once.
    fn names_to_list(book: &Value) -> Option<BTreeSet<String>> {
        let list = book["characters"].as_array()?;
        let names = list
            .iter()
            .filter(|character| character.is_object())
            .filter_map(|character| character["name"].as_str())
            .map(|name| {
                let shown: String = name.chars().filter(|c| !no_text(*c)).take(64).collect();
                shown
            })
            .filter(|name| !name.trim().is_empty())
            .collect();
        Some(names)
    }

    /// Holds a message against the rules of format 1, and against the book it was made
    /// from. Gives the first rule that it breaks.
    fn broken_rule(body: &[u8], book: &Value, running: bool) -> Result<(), String> {
        let book = &with_each_id_once(book);
        macro_rules! hold {
            ($rule:expr, $($why:tt)+) => {
                if !$rule {
                    return Err(format!($($why)+));
                }
            };
        }
        let number = |value: &Value| value.as_u64().is_some_and(|number| number <= LARGEST);
        let keys = |value: &Value| -> Vec<String> {
            let parts = value.as_object();
            parts
                .map(|parts| parts.keys().cloned().collect())
                .unwrap_or_default()
        };

        hold!(body.len() < 64_000, "{} bytes", body.len());
        let Ok(message) = serde_json::from_slice::<Value>(body) else {
            return Err("it is not JSON".to_string());
        };
        let to_list = names_to_list(book);
        let parts = if to_list.is_some() {
            vec!["app", "characters", "format", "running", "sent", "widgets"]
        } else {
            vec!["app", "format", "running", "sent", "widgets"]
        };
        hold!(
            keys(&message) == parts,
            "its parts are {:?}",
            keys(&message)
        );
        hold!(message["format"] == json!(1), "format");
        hold!(
            message["app"] == json!({"name": "CCOmem", "version": "0.1.0"}),
            "app"
        );
        hold!(message["sent"] == json!(NOW), "sent");
        hold!(message["running"] == json!(running), "running");

        let widgets = message["widgets"].as_array().ok_or("widgets is no list")?;
        hold!(widgets.len() == 5, "{} widgets", widgets.len());
        let units = [Some("silver"), Some("gold"), None, None, None];
        for ((widget, id), unit) in widgets.iter().zip(IDS).zip(units) {
            hold!(widget["id"] == json!(id), "the id of {id}");
            hold!(widget["name"].is_string(), "the name of {id}");
            hold!(
                widget.get("unit") == unit.map(|unit| json!(unit)).as_ref(),
                "the unit of {id}"
            );
            hold!(
                widget["value"].is_null() || number(&widget["value"]),
                "the value of {id}"
            );
            let parts = if unit.is_some() { 4 } else { 3 };
            hold!(keys(widget).len() == parts, "the parts of {id}");
        }
        let sums = [
            ("silver", "amount"),
            ("warehouse_gold", "amount"),
            ("treasure_bank", "meteors"),
            ("treasure_bank", "dragonballs"),
        ];
        for ((section, key), widget) in sums.into_iter().zip(widgets) {
            let expected = counted_again(book, section, key);
            hold!(
                widget["value"] == expected,
                "the sum of {key} is not {expected}"
            );
        }

        let in_the_game: Option<usize> =
            match (book["characters"].as_array(), book["online"].as_array()) {
                (Some(list), Some(online)) => Some(
                    list.iter()
                        .filter(|character| character.is_object())
                        .filter(|character| number(&character["uid"]))
                        .filter(|character| online.contains(&character["uid"]))
                        .count(),
                ),
                _ => None,
            };
        let expected = match in_the_game {
            _ if !running => json!(0),
            Some(count) => json!(count),
            None => Value::Null,
        };
        hold!(
            widgets[4]["value"] == expected,
            "{} in the game, not {expected}",
            widgets[4]["value"]
        );

        let Some(to_list) = to_list else {
            return Ok(());
        };
        let list = message["characters"]
            .as_array()
            .ok_or("characters is no list")?;
        hold!(list.len() <= 64, "{} characters", list.len());
        hold!(
            list.len() == to_list.len().min(64),
            "{} of {} names",
            list.len(),
            to_list.len()
        );
        let mut names = BTreeSet::new();
        let mut listed_in_the_game = 0;
        for character in list {
            hold!(
                keys(character) == ["level", "name", "online", "silver"],
                "the parts of a character"
            );
            let name = character["name"].as_str().ok_or("a name is no text")?;
            hold!(
                to_list.contains(name),
                "the name {name:?} is not of the book"
            );
            hold!(names.insert(name), "the name {name:?} twice");
            hold!(!name.trim().is_empty(), "an empty name");
            hold!(name.chars().count() <= 64, "a long name");
            hold!(!name.chars().any(no_text), "a name with what is no text");
            for part in ["level", "silver"] {
                hold!(
                    character[part].is_null() || number(&character[part]),
                    "{part}"
                );
            }
            let online = character["online"]
                .as_bool()
                .ok_or("online is no yes or no")?;
            hold!(running || !online, "in the game while not running");
            listed_in_the_game += usize::from(online);
        }
        hold!(
            listed_in_the_game <= in_the_game.unwrap_or(0),
            "{listed_in_the_game} listed as in the game"
        );
        Ok(())
    }

    /// The same book with every id once: an entry goes when another one with its id was seen
    /// more recently. Between two seen at the same time it is the order of what was read.
    fn with_each_id_once(book: &Value) -> Value {
        let mut once = book.clone();
        if let Some(list) = once.get_mut("characters").and_then(Value::as_array_mut) {
            let all: Vec<super::Character> = list.iter().map(super::Character::read).collect();
            let goes = |at: usize| {
                all[at].uid.is_some()
                    && all.iter().enumerate().any(|(other_at, other)| {
                        let (one, order) = (&all[at], (other, other_at) < (&all[at], at));
                        other.uid == one.uid
                            && (other.seen > one.seen || (other.seen == one.seen && order))
                    })
            };
            let mut at = 0;
            list.retain(|_| {
                at += 1;
                !goes(at - 1)
            });
        }
        once
    }

    /// The same book with its lists turned around.
    fn turned_around(book: &Value) -> Value {
        let mut turned = book.clone();
        for list in ["characters", "online"] {
            if let Some(list) = turned.get_mut(list).and_then(Value::as_array_mut) {
                list.reverse();
            }
        }
        turned
    }

    /// Whatever a book holds, the message keeps every rule of the format, counts what the
    /// book holds, and does not depend on the order of the book. Nothing fails.
    #[test]
    fn any_book_gives_a_message_that_holds() {
        let mut source = Source::new(2026);

        for round in 0..1_000 {
            let book = source.book();
            let turned = turned_around(&book);
            for running in [true, false] {
                let body = build(&book, "0.1.0", NOW, running);
                if let Err(rule) = broken_rule(&body, &book, running) {
                    panic!("round {round}, running {running}: {rule}\n{book}");
                }
                assert_eq!(build(&turned, "0.1.0", NOW, running), body, "round {round}");
            }
            assert_eq!(
                content_key(&build(&book, "0.1.0", NOW, true)),
                content_key(&build(&book, "0.1.0", NOW + 300, true)),
                "round {round}"
            );
        }
    }

    /// The check above is worth something only if it finds a message that breaks a rule.
    #[test]
    fn the_check_finds_a_broken_rule() {
        let book = three();
        let good: Value = serde_json::from_str(MESSAGE_FOR_THREE).expect("JSON");
        assert_eq!(
            broken_rule(good.to_string().as_bytes(), &book, true),
            Ok(())
        );

        let mut broken: Vec<Value> = Vec::new();
        let mut breaking = |change: &dyn Fn(&mut Value)| {
            let mut message = good.clone();
            change(&mut message);
            broken.push(message);
        };
        breaking(&|message| message["format"] = json!(2));
        breaking(&|message| message["sent"] = json!(NOW + 1));
        breaking(&|message| message["running"] = json!(false));
        breaking(&|message| message["app"]["name"] = json!("Other"));
        breaking(&|message| message["extra"] = json!(1));
        breaking(&|message| message["widgets"][0]["value"] = json!(1751));
        breaking(&|message| message["widgets"][0]["value"] = json!(-1));
        breaking(&|message| message["widgets"][1]["unit"] = json!("silver"));
        breaking(&|message| message["widgets"][2]["unit"] = json!("pieces"));
        breaking(&|message| message["widgets"][2]["value"] = Value::Null);
        breaking(&|message| message["widgets"][3]["id"] = json!("dragon_balls"));
        breaking(&|message| message["widgets"][4]["value"] = json!(2));
        breaking(&|message| message["widgets"][4]["value"] = Value::Null);
        breaking(&|message| {
            message["widgets"].as_array_mut().expect("a list").pop();
        });
        breaking(&|message| message["characters"][0]["name"] = json!("Bravo"));
        breaking(&|message| message["characters"][0]["name"] = json!("Alpha2"));
        breaking(&|message| message["characters"][0]["name"] = json!(""));
        breaking(&|message| message["characters"][0]["online"] = json!(true));
        breaking(&|message| message["characters"][0]["online"] = Value::Null);
        breaking(&|message| message["characters"][0]["level"] = json!(1.5));
        breaking(&|message| message["characters"][0]["silver"] = json!(LARGEST + 1));
        breaking(&|message| message["characters"][0]["uid"] = json!(1001));
        breaking(&|message| {
            message["characters"].as_array_mut().expect("a list").pop();
        });
        breaking(&|message| {
            message
                .as_object_mut()
                .expect("an object")
                .remove("characters");
        });

        for message in broken {
            let body = message.to_string();
            assert!(broken_rule(body.as_bytes(), &book, true).is_err(), "{body}");
        }
        assert!(broken_rule(b"not JSON", &book, true).is_err());
        let padded = format!("{good}{}", " ".repeat(64_000));
        assert!(broken_rule(padded.as_bytes(), &book, true).is_err());
        // A message for a book without a list of characters must not have one either.
        assert!(broken_rule(good.to_string().as_bytes(), &Value::Null, true).is_err());
    }
}
