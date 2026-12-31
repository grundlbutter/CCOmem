//! Writing JSON.
//!
//! What CCOmem knows of a character is passed on as JSON, in the shape that
//! section 5 of the protocol (`docs/PROTOCOL.md`) gives it. This file writes
//! that JSON. It only writes: nothing here reads JSON.
//!
//! **A value.** A [`Json`] is one JSON value: null, true or false, a whole
//! number, a text, an array or an object. [`Json::to_text`] writes it out:
//!
//! - An object's members come in the order they were given.
//! - A number is a whole number of at most 2^53 - 1 ([`MOST`]), the largest
//!   the protocol allows. A value that holds a larger one is not written.
//! - An object that holds the same key twice is not written either: which of
//!   the two a reader would take is not settled.
//! - In a text, a quote and a backslash get a backslash in front. Each of
//!   the 32 control characters, the ones below the space, is written as
//!   `\u00` and its two hexadecimal digits. Every other character is kept as
//!   it is, in UTF-8.
//! - Nothing stands between the parts: no space and no line end.
//!
//! **The shapes.** An [`Item`], a section ([`WornSection`], [`BagSection`],
//! [`SilverSection`]) and a whole character ([`Hero::to_json`]) each give
//! the value the protocol describes for them, with the protocol's key names.
//! The sections here are the three that are read from a game client's
//! memory.

use crate::hero::Hero;
use crate::items::Item;

/// The largest whole number the protocol allows: 2^53 - 1.
pub const MOST: u64 = (1 << 53) - 1;

/// One JSON value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number. The protocol has no other kind.
    Number(u64),
    /// A text.
    Text(String),
    /// An array: values in order.
    Array(Vec<Json>),
    /// An object: keys with their values, in the order they are written.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// An object with these members, in this order.
    pub fn object<'a>(members: impl IntoIterator<Item = (&'a str, Json)>) -> Json {
        let owned = |(key, value): (&str, Json)| (key.to_string(), value);
        Json::Object(members.into_iter().map(owned).collect())
    }

    /// This value as JSON text, with nothing between its parts.
    ///
    /// `None` when the value cannot be written as the protocol wants it:
    /// somewhere in it is a number above [`MOST`], or an object that holds
    /// the same key twice.
    pub fn to_text(&self) -> Option<String> {
        let mut text = String::new();
        self.write(&mut text)?;
        Some(text)
    }

    /// Adds this value to `text`. `None` when the value cannot be written:
    /// what `text` holds by then is to be thrown away.
    fn write(&self, text: &mut String) -> Option<()> {
        match self {
            Json::Null => text.push_str("null"),
            Json::Bool(true) => text.push_str("true"),
            Json::Bool(false) => text.push_str("false"),
            Json::Number(number) if *number <= MOST => text.push_str(&number.to_string()),
            Json::Number(_) => return None,
            Json::Text(value) => write_text(value, text),
            Json::Array(values) => {
                text.push('[');
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        text.push(',');
                    }
                    value.write(text)?;
                }
                text.push(']');
            }
            Json::Object(members) => {
                text.push('{');
                for (index, (key, value)) in members.iter().enumerate() {
                    // The same key earlier in this object: not written.
                    if members
                        .iter()
                        .take(index)
                        .any(|(earlier, _)| earlier == key)
                    {
                        return None;
                    }
                    if index > 0 {
                        text.push(',');
                    }
                    write_text(key, text);
                    text.push(':');
                    value.write(text)?;
                }
                text.push('}');
            }
        }
        Some(())
    }
}

/// Adds `value` to `text` as a JSON text: between two quotes, with a
/// backslash in front of a quote and of a backslash, and each control
/// character as `\u00` and its two hexadecimal digits.
fn write_text(value: &str, text: &mut String) {
    text.push('"');
    for character in value.chars() {
        match character {
            '"' => text.push_str("\\\""),
            '\\' => text.push_str("\\\\"),
            control if control < ' ' => {
                text.push_str(&format!("\\u{:04x}", u32::from(control)));
            }
            other => text.push(other),
        }
    }
    text.push('"');
}

impl Item {
    /// This item as the protocol gives an item: `uid`, `type`, `plus`,
    /// `dura`, `max_dura`, `socket1`, `socket2`, `enchant` and `legendary`,
    /// in this order. After them comes `effect` when the item has one, as a
    /// worn piece does, and then `slot` when it has one, as an item in the
    /// bag does.
    pub fn to_json(&self) -> Json {
        let mut members = vec![
            ("uid", Json::Number(self.uid)),
            ("type", Json::Number(self.type_id)),
            ("plus", Json::Number(self.plus)),
            ("dura", Json::Number(self.dura)),
            ("max_dura", Json::Number(self.max_dura)),
            ("socket1", Json::Number(self.socket1)),
            ("socket2", Json::Number(self.socket2)),
            ("enchant", Json::Number(self.enchant)),
            ("legendary", Json::Number(self.legendary)),
        ];
        if let Some(effect) = self.effect {
            members.push(("effect", Json::Number(effect)));
        }
        if let Some(slot) = self.slot {
            members.push(("slot", Json::Number(slot)));
        }
        Json::object(members)
    }
}

/// The section `worn` of a character: the pieces they wear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WornSection<'a> {
    /// When the pieces were read, in Unix seconds.
    pub ts: u64,
    /// The eight places in the order of [`crate::builds::WORN_PLACES`]:
    /// the piece worn there, or `None` for nothing.
    pub pieces: &'a [Option<Item>; 8],
}

impl WornSection<'_> {
    /// This section as the protocol gives it: `ts`, then `pieces`, an array
    /// of the eight places, each `null` or an item.
    pub fn to_json(&self) -> Json {
        let piece = |piece: &Option<Item>| piece.as_ref().map_or(Json::Null, Item::to_json);
        let pieces = self.pieces.iter().map(piece).collect();
        Json::object([
            ("ts", Json::Number(self.ts)),
            ("pieces", Json::Array(pieces)),
        ])
    }
}

/// The section `bag` of a character: the items in their bag.
///
/// The protocol takes at most 64 items of a bag. That is not checked here:
/// [`crate::items::read_bag`] gives no more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BagSection<'a> {
    /// When the bag was read, in Unix seconds.
    pub ts: u64,
    /// The items, each with its `slot`.
    pub items: &'a [Item],
}

impl BagSection<'_> {
    /// This section as the protocol gives it: `ts`, then `items`, an array
    /// of items.
    pub fn to_json(&self) -> Json {
        let items = self.items.iter().map(Item::to_json).collect();
        Json::object([("ts", Json::Number(self.ts)), ("items", Json::Array(items))])
    }
}

/// The section `silver` of a character: the silver they carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SilverSection {
    /// When the silver was read, in Unix seconds.
    pub ts: u64,
    /// How much silver.
    pub amount: u64,
}

impl SilverSection {
    /// This section as the protocol gives it: `ts`, then `amount`.
    pub fn to_json(&self) -> Json {
        Json::object([
            ("ts", Json::Number(self.ts)),
            ("amount", Json::Number(self.amount)),
        ])
    }
}

/// The sections of one character that are to be written. A section that is
/// `None` is left out: the protocol leaves out what did not change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sections<'a> {
    /// The pieces they wear.
    pub worn: Option<WornSection<'a>>,
    /// The items in their bag.
    pub bag: Option<BagSection<'a>>,
    /// The silver they carry.
    pub silver: Option<SilverSection>,
}

impl Sections<'_> {
    /// These sections as the protocol gives the sections of a character: an
    /// object with one member for each section that is there, under the
    /// names `worn`, `bag` and `silver`, in this order.
    pub fn to_json(&self) -> Json {
        let sections = [
            ("worn", self.worn.map(|section| section.to_json())),
            ("bag", self.bag.map(|section| section.to_json())),
            ("silver", self.silver.map(|section| section.to_json())),
        ];
        let there = |(name, section): (&'static str, Option<Json>)| Some((name, section?));
        Json::object(sections.into_iter().filter_map(there))
    }
}

impl Hero {
    /// This character as the protocol gives a whole character: `uid`,
    /// `name`, `level`, `seen` and `sections`, in this order.
    ///
    /// `seen` is when the character was last read, in Unix seconds.
    ///
    /// The silver the character carries is not written from here. The
    /// protocol keeps it in a section of its own, with the time it was read:
    /// give it as [`Sections::silver`].
    pub fn to_json(&self, seen: u64, sections: &Sections<'_>) -> Json {
        Json::object([
            ("uid", Json::Number(self.uid)),
            ("name", Json::Text(self.name.clone())),
            ("level", Json::Number(self.level)),
            ("seen", Json::Number(seen)),
            ("sections", sections.to_json()),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::{BagSection, Json, Sections, SilverSection, WornSection, MOST};
    use crate::builds;
    use crate::hero::{locate, read_hero, Hero};
    use crate::items::{read_bag, read_worn, Item};
    use crate::source::testkit::{World, WorldItem};

    /// The text of a value that can be written.
    fn written(value: &Json) -> String {
        value.to_text().expect("a value that can be written")
    }

    /// A made-up item with no effect and no slot. Its numbers all differ.
    fn item(seed: u64) -> Item {
        Item {
            uid: 70_000 + seed,
            type_id: 130_000 + seed,
            plus: seed,
            dura: 3_000 + seed,
            max_dura: 4_000 + seed,
            socket1: 100 + seed,
            socket2: 250 - seed,
            enchant: 90_000 + seed,
            legendary: 500 + seed,
            effect: None,
            slot: None,
        }
    }

    /// The same item as a worn piece.
    fn piece(seed: u64) -> Item {
        Item {
            effect: Some(30 + seed),
            ..item(seed)
        }
    }

    /// The same item at `slot` of a bag.
    fn in_bag(seed: u64, slot: u64) -> Item {
        Item {
            slot: Some(slot),
            ..item(seed)
        }
    }

    /// Alpha, a made-up character.
    fn alpha() -> Hero {
        Hero {
            uid: 1_000_101,
            name: "Alpha".to_string(),
            level: 120,
            silver: Some(54_321),
            map_id: None,
        }
    }

    #[test]
    fn plain_values_are_written() {
        assert_eq!(written(&Json::Null), "null");
        assert_eq!(written(&Json::Bool(true)), "true");
        assert_eq!(written(&Json::Bool(false)), "false");
        assert_eq!(written(&Json::Number(0)), "0");
        assert_eq!(written(&Json::Number(7)), "7");
        assert_eq!(written(&Json::Number(1_700_000_000)), "1700000000");
        assert_eq!(written(&Json::Text(String::new())), "\"\"");
        assert_eq!(written(&Json::Text("Alpha".to_string())), "\"Alpha\"");
        assert_eq!(
            written(&Json::Text("two words".to_string())),
            "\"two words\""
        );
        assert_eq!(written(&Json::Array(vec![])), "[]");
        assert_eq!(written(&Json::Object(vec![])), "{}");
        assert_eq!(written(&Json::object([])), "{}");
    }

    #[test]
    fn arrays_and_objects_keep_their_order() {
        let numbers = Json::Array(vec![Json::Number(3), Json::Number(1), Json::Number(2)]);
        assert_eq!(written(&numbers), "[3,1,2]");
        let mixed = Json::Array(vec![
            Json::Null,
            Json::Bool(true),
            Json::Number(5),
            Json::Text("x".to_string()),
            Json::Array(vec![Json::Array(vec![])]),
            Json::object([]),
        ]);
        assert_eq!(written(&mixed), "[null,true,5,\"x\",[[]],{}]");
        // The keys are not sorted: they come as they were given.
        let object = Json::object([
            ("zulu", Json::Number(1)),
            ("alpha", Json::Bool(false)),
            ("mike", Json::Null),
            ("", Json::Number(4)),
        ]);
        assert_eq!(
            written(&object),
            "{\"zulu\":1,\"alpha\":false,\"mike\":null,\"\":4}"
        );
        // The same object, made member by member.
        let by_hand = Json::Object(vec![
            ("zulu".to_string(), Json::Number(1)),
            ("alpha".to_string(), Json::Bool(false)),
            ("mike".to_string(), Json::Null),
            (String::new(), Json::Number(4)),
        ]);
        assert_eq!(object, by_hand);
        // One inside the other, several deep.
        let nested = Json::object([
            ("ok", Json::Bool(true)),
            (
                "clients",
                Json::Array(vec![
                    Json::object([("pid", Json::Number(5_252)), ("build", Json::Null)]),
                    Json::object([
                        ("pid", Json::Number(6_363)),
                        ("build", Json::Text("1108".to_string())),
                    ]),
                ]),
            ),
            ("builds", Json::object([("serial", Json::Number(1))])),
        ]);
        let said = concat!(
            r#"{"ok":true,"clients":[{"pid":5252,"build":null},"#,
            r#"{"pid":6363,"build":"1108"}],"builds":{"serial":1}}"#,
        );
        assert_eq!(written(&nested), said);
    }

    #[test]
    fn a_number_above_the_most_is_not_written() {
        assert_eq!(MOST, 9_007_199_254_740_991);
        assert_eq!(written(&Json::Number(MOST)), "9007199254740991");
        assert_eq!(written(&Json::Number(MOST - 1)), "9007199254740990");
        for large in [MOST + 1, MOST + 2, 1 << 60, u64::MAX] {
            assert_eq!(Json::Number(large).to_text(), None, "{large}");
            // Wherever it stands in a value, nothing of the value is written.
            let in_array = Json::Array(vec![Json::Number(1), Json::Number(large)]);
            assert_eq!(in_array.to_text(), None, "{large}");
            let in_object = Json::object([("a", Json::Number(1)), ("b", Json::Number(large))]);
            assert_eq!(in_object.to_text(), None, "{large}");
            let deep = Json::object([("a", Json::Array(vec![Json::object([("b", in_array)])]))]);
            assert_eq!(deep.to_text(), None, "{large}");
        }
    }

    #[test]
    fn a_key_given_twice_is_not_written() {
        let twice = Json::object([
            ("uid", Json::Number(1)),
            ("name", Json::Null),
            ("uid", Json::Number(2)),
        ]);
        assert_eq!(twice.to_text(), None);
        // Also deep inside a value, and with an empty key.
        let deep = Json::Array(vec![Json::object([("a", twice)])]);
        assert_eq!(deep.to_text(), None);
        let empty = Json::object([("", Json::Null), ("", Json::Null)]);
        assert_eq!(empty.to_text(), None);
        // The same key in two objects is no key given twice.
        let apart = Json::object([
            ("a", Json::object([("uid", Json::Number(1))])),
            ("b", Json::object([("uid", Json::Number(2))])),
            ("uid", Json::Number(3)),
        ]);
        assert_eq!(
            written(&apart),
            "{\"a\":{\"uid\":1},\"b\":{\"uid\":2},\"uid\":3}"
        );
        // Keys that differ only in a capital are two keys.
        let capital = Json::object([("uid", Json::Number(1)), ("Uid", Json::Number(2))]);
        assert_eq!(written(&capital), "{\"uid\":1,\"Uid\":2}");
    }

    #[test]
    fn text_is_escaped() {
        let text = |value: &str| written(&Json::Text(value.to_string()));
        // A quote and a backslash get a backslash in front.
        assert_eq!(text("say \"hi\""), r#""say \"hi\"""#);
        assert_eq!(text("a\\b"), r#""a\\b""#);
        assert_eq!(text("\\\"\\"), r#""\\\"\\""#);
        // A control character is written with its number, in four digits.
        assert_eq!(text("\0"), r#""\u0000""#);
        assert_eq!(text("a\tb"), r#""a\u0009b""#);
        assert_eq!(text("line\nline"), r#""line\u000aline""#);
        assert_eq!(text("\r\n"), r#""\u000d\u000a""#);
        assert_eq!(text("\u{1b}[0m"), r#""\u001b[0m""#);
        assert_eq!(text("\u{1f}"), r#""\u001f""#);
        // The space is the first character that is kept.
        assert_eq!(text(" "), "\" \"");
        // A slash and an apostrophe need nothing.
        assert_eq!(text("a/b's"), "\"a/b's\"");
        // The character after the last plain one is kept as it is.
        assert_eq!(text("\u{7f}").as_bytes(), [b'"', 0x7F, b'"']);
        // Letters beyond ASCII are kept, in UTF-8: of two, three and four
        // bytes.
        assert_eq!(
            text("caf\u{e9}").as_bytes(),
            [b'"', b'c', b'a', b'f', 0xC3, 0xA9, b'"']
        );
        assert_eq!(text("\u{4e2d}").as_bytes(), [b'"', 0xE4, 0xB8, 0xAD, b'"']);
        assert_eq!(
            text("\u{10348}").as_bytes(),
            [b'"', 0xF0, 0x90, 0x8D, 0x88, b'"']
        );
        // So are the two that end a line in some programs.
        assert_eq!(text("\u{2028}\u{2029}").chars().count(), 4);
        // A key is escaped like any text.
        let object = Json::object([("a\"b\\c\n", Json::Text("d\"e".to_string()))]);
        assert_eq!(written(&object), r#"{"a\"b\\c\u000a":"d\"e"}"#);
    }

    #[test]
    fn every_character_is_kept_or_escaped() {
        // Every character there is, one by one.
        let (mut escaped, mut kept) = (0, 0);
        for character in (0..=0x10_FFFF).filter_map(char::from_u32) {
            let text = written(&Json::Text(character.to_string()));
            let number = u32::from(character);
            if number < 0x20 {
                let digits = [number / 16, number % 16]
                    .map(|digit| char::from_digit(digit, 16).expect("a digit below sixteen"));
                let said: String = ['"', '\\', 'u', '0', '0', digits[0], digits[1], '"']
                    .iter()
                    .collect();
                assert_eq!(text, said, "character {number}");
                escaped += 1;
            } else if character == '"' || character == '\\' {
                let said: String = ['"', '\\', character, '"'].iter().collect();
                assert_eq!(text, said, "character {number}");
                escaped += 1;
            } else {
                let said: String = ['"', character, '"'].iter().collect();
                assert_eq!(text, said, "character {number}");
                kept += 1;
            }
        }
        // All of them but the 2048 numbers that are no character.
        assert_eq!((escaped, kept), (34, 0x11_0000 - 2048 - 34));
    }

    #[test]
    fn an_item_is_written_with_its_keys() {
        // An item in the bag: the nine keys every item has, then its slot.
        let said = concat!(
            r#"{"uid":70003,"type":130003,"plus":3,"dura":3003,"max_dura":4003,"#,
            r#""socket1":103,"socket2":247,"enchant":90003,"legendary":503,"slot":2}"#,
        );
        assert_eq!(written(&in_bag(3, 2).to_json()), said);
        // A worn piece: the nine keys, then its effect.
        let said = concat!(
            r#"{"uid":70004,"type":130004,"plus":4,"dura":3004,"max_dura":4004,"#,
            r#""socket1":104,"socket2":246,"enchant":90004,"legendary":504,"effect":34}"#,
        );
        assert_eq!(written(&piece(4).to_json()), said);
        // The nine keys alone, with no legendary id.
        let plain = Item {
            legendary: 0,
            ..item(5)
        };
        let said = concat!(
            r#"{"uid":70005,"type":130005,"plus":5,"dura":3005,"max_dura":4005,"#,
            r#""socket1":105,"socket2":245,"enchant":90005,"legendary":0}"#,
        );
        assert_eq!(written(&plain.to_json()), said);
        // An item that has both: the effect comes first.
        let both = Item {
            effect: Some(0),
            slot: Some(0),
            ..item(6)
        };
        let said = concat!(
            r#"{"uid":70006,"type":130006,"plus":6,"dura":3006,"max_dura":4006,"#,
            r#""socket1":106,"socket2":244,"enchant":90006,"legendary":506,"effect":0,"slot":0}"#,
        );
        assert_eq!(written(&both.to_json()), said);
    }

    #[test]
    fn an_item_at_its_extremes_is_written() {
        // The most a record of the table can hold in each field.
        let most = u64::from(u32::MAX);
        let large = Item {
            uid: most,
            type_id: most,
            plus: 255,
            dura: 65_535,
            max_dura: 65_535,
            socket1: 255,
            socket2: 255,
            enchant: most,
            legendary: most,
            effect: Some(255),
            slot: Some(63),
        };
        let said = concat!(
            r#"{"uid":4294967295,"type":4294967295,"plus":255,"dura":65535,"max_dura":65535,"#,
            r#""socket1":255,"socket2":255,"enchant":4294967295,"legendary":4294967295,"#,
            r#""effect":255,"slot":63}"#,
        );
        assert_eq!(written(&large.to_json()), said);
        // The least.
        let small = Item {
            uid: 0,
            type_id: 0,
            plus: 0,
            dura: 0,
            max_dura: 0,
            socket1: 0,
            socket2: 0,
            enchant: 0,
            legendary: 0,
            effect: None,
            slot: None,
        };
        let said = concat!(
            r#"{"uid":0,"type":0,"plus":0,"dura":0,"max_dura":0,"#,
            r#""socket1":0,"socket2":0,"enchant":0,"legendary":0}"#,
        );
        assert_eq!(written(&small.to_json()), said);
        // The largest number the protocol allows, in every place.
        let largest = Item {
            uid: MOST,
            type_id: MOST,
            plus: MOST,
            dura: MOST,
            max_dura: MOST,
            socket1: MOST,
            socket2: MOST,
            enchant: MOST,
            legendary: MOST,
            effect: Some(MOST),
            slot: Some(MOST),
        };
        let text = written(&largest.to_json());
        assert_eq!(text.matches("9007199254740991").count(), 11);
        // One more than that, in each place in turn: the item is not
        // written.
        for place in 0..11 {
            let mut item = largest;
            let number = match place {
                0 => &mut item.uid,
                1 => &mut item.type_id,
                2 => &mut item.plus,
                3 => &mut item.dura,
                4 => &mut item.max_dura,
                5 => &mut item.socket1,
                6 => &mut item.socket2,
                7 => &mut item.enchant,
                8 => &mut item.legendary,
                9 => item.effect.as_mut().expect("it has an effect"),
                _ => item.slot.as_mut().expect("it has a slot"),
            };
            *number = MOST + 1;
            assert_eq!(item.to_json().to_text(), None, "place {place}");
        }
    }

    #[test]
    fn a_worn_list_is_written() {
        // The necklace and the boots, and nothing else.
        let mut pieces = [None; 8];
        pieces[1] = Some(piece(1));
        pieces[7] = Some(piece(2));
        let section = WornSection {
            ts: 1_700_000_100,
            pieces: &pieces,
        };
        let said = concat!(
            r#"{"ts":1700000100,"pieces":[null,"#,
            r#"{"uid":70001,"type":130001,"plus":1,"dura":3001,"max_dura":4001,"#,
            r#""socket1":101,"socket2":249,"enchant":90001,"legendary":501,"effect":31},"#,
            r#"null,null,null,null,null,"#,
            r#"{"uid":70002,"type":130002,"plus":2,"dura":3002,"max_dura":4002,"#,
            r#""socket1":102,"socket2":248,"enchant":90002,"legendary":502,"effect":32}]}"#,
        );
        assert_eq!(written(&section.to_json()), said);
        // Nothing worn at all: eight times null.
        let nothing = WornSection {
            ts: 0,
            pieces: &[None; 8],
        };
        let said = r#"{"ts":0,"pieces":[null,null,null,null,null,null,null,null]}"#;
        assert_eq!(written(&nothing.to_json()), said);
        // A piece at every place: eight items, in their order.
        let mut pieces = [None; 8];
        for (place, seed) in pieces.iter_mut().zip(1..) {
            *place = Some(piece(seed));
        }
        let section = WornSection {
            ts: 9,
            pieces: &pieces,
        };
        let text = written(&section.to_json());
        assert!(!text.contains("null"), "{text}");
        let uids: Vec<usize> = (70_001..=70_008)
            .map(|uid| {
                text.find(&format!("\"uid\":{uid},"))
                    .expect("this piece is written")
            })
            .collect();
        assert!(uids.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
        assert_eq!(text.matches("\"effect\":").count(), 8);
    }

    #[test]
    fn a_bag_is_written() {
        let items = [in_bag(1, 0), in_bag(2, 1), in_bag(3, 5)];
        let section = BagSection {
            ts: 1_700_000_200,
            items: &items,
        };
        let said = concat!(
            r#"{"ts":1700000200,"items":["#,
            r#"{"uid":70001,"type":130001,"plus":1,"dura":3001,"max_dura":4001,"#,
            r#""socket1":101,"socket2":249,"enchant":90001,"legendary":501,"slot":0},"#,
            r#"{"uid":70002,"type":130002,"plus":2,"dura":3002,"max_dura":4002,"#,
            r#""socket1":102,"socket2":248,"enchant":90002,"legendary":502,"slot":1},"#,
            r#"{"uid":70003,"type":130003,"plus":3,"dura":3003,"max_dura":4003,"#,
            r#""socket1":103,"socket2":247,"enchant":90003,"legendary":503,"slot":5}]}"#,
        );
        assert_eq!(written(&section.to_json()), said);
        // An empty bag.
        let empty = BagSection {
            ts: 1_700_000_201,
            items: &[],
        };
        assert_eq!(written(&empty.to_json()), r#"{"ts":1700000201,"items":[]}"#);
        // A full one: 64 items, each with its slot.
        let full: Vec<Item> = (0..64).map(|slot| in_bag(slot, slot)).collect();
        let section = BagSection {
            ts: 3,
            items: &full,
        };
        let text = written(&section.to_json());
        assert_eq!(text.matches("\"uid\":").count(), 64);
        assert!(text.ends_with("\"legendary\":563,\"slot\":63}]}"), "{text}");
    }

    #[test]
    fn silver_is_written() {
        let section = SilverSection {
            ts: 1_700_000_300,
            amount: 54_321,
        };
        assert_eq!(
            written(&section.to_json()),
            r#"{"ts":1700000300,"amount":54321}"#
        );
        let none = SilverSection { ts: 0, amount: 0 };
        assert_eq!(written(&none.to_json()), r#"{"ts":0,"amount":0}"#);
    }

    #[test]
    fn a_whole_character_is_written() {
        let mut pieces = [None; 8];
        pieces[5] = Some(piece(6));
        let items = [in_bag(1, 0)];
        let sections = Sections {
            worn: Some(WornSection {
                ts: 1_700_000_100,
                pieces: &pieces,
            }),
            bag: Some(BagSection {
                ts: 1_700_000_200,
                items: &items,
            }),
            silver: Some(SilverSection {
                ts: 1_700_000_300,
                amount: 54_321,
            }),
        };
        let said = concat!(
            r#"{"uid":1000101,"name":"Alpha","level":120,"seen":1700000400,"sections":{"#,
            r#""worn":{"ts":1700000100,"pieces":[null,null,null,null,null,"#,
            r#"{"uid":70006,"type":130006,"plus":6,"dura":3006,"max_dura":4006,"#,
            r#""socket1":106,"socket2":244,"enchant":90006,"legendary":506,"effect":36},"#,
            r#"null,null]},"#,
            r#""bag":{"ts":1700000200,"items":["#,
            r#"{"uid":70001,"type":130001,"plus":1,"dura":3001,"max_dura":4001,"#,
            r#""socket1":101,"socket2":249,"enchant":90001,"legendary":501,"slot":0}]},"#,
            r#""silver":{"ts":1700000300,"amount":54321}}}"#,
        );
        assert_eq!(written(&alpha().to_json(1_700_000_400, &sections)), said);
        // The sections alone.
        let text = written(&sections.to_json());
        assert!(text.starts_with("{\"worn\":{\"ts\":1700000100,"), "{text}");
        assert!(said.ends_with(&format!("\"sections\":{text}}}")), "{text}");
    }

    #[test]
    fn a_section_that_is_not_there_is_left_out() {
        // No section at all. The silver the character carries is not
        // written from the character itself.
        let none = Sections::default();
        assert_eq!(written(&none.to_json()), "{}");
        let said = r#"{"uid":1000101,"name":"Alpha","level":120,"seen":5,"sections":{}}"#;
        assert_eq!(written(&alpha().to_json(5, &none)), said);
        // Each section alone, and each pair. They keep their order.
        let pieces = [None; 8];
        let worn = WornSection {
            ts: 1,
            pieces: &pieces,
        };
        let bag = BagSection { ts: 2, items: &[] };
        let silver = SilverSection { ts: 3, amount: 4 };
        let worn_text = r#""worn":{"ts":1,"pieces":[null,null,null,null,null,null,null,null]}"#;
        let bag_text = r#""bag":{"ts":2,"items":[]}"#;
        let silver_text = r#""silver":{"ts":3,"amount":4}"#;
        for which in 0..8 {
            let sections = Sections {
                worn: (which & 1 != 0).then_some(worn),
                bag: (which & 2 != 0).then_some(bag),
                silver: (which & 4 != 0).then_some(silver),
            };
            let mut parts = Vec::new();
            if which & 1 != 0 {
                parts.push(worn_text);
            }
            if which & 2 != 0 {
                parts.push(bag_text);
            }
            if which & 4 != 0 {
                parts.push(silver_text);
            }
            let said = format!("{{{}}}", parts.join(","));
            assert_eq!(written(&sections.to_json()), said, "sections {which}");
        }
    }

    #[test]
    fn a_character_is_written_as_it_is() {
        let none = Sections::default();
        // A name may hold a quote and a backslash. Both are escaped.
        let odd = Hero {
            uid: 1_000_202,
            name: "Br\"a\\vo".to_string(),
            level: 0,
            silver: None,
            map_id: None,
        };
        let said = r#"{"uid":1000202,"name":"Br\"a\\vo","level":0,"seen":0,"sections":{}}"#;
        assert_eq!(written(&odd.to_json(0, &none)), said);
        // The largest numbers the protocol allows.
        let large = Hero {
            uid: MOST,
            name: "Charlie".to_string(),
            level: MOST,
            silver: Some(MOST),
            map_id: None,
        };
        let said = concat!(
            r#"{"uid":9007199254740991,"name":"Charlie","level":9007199254740991,"#,
            r#""seen":9007199254740991,"sections":{}}"#,
        );
        assert_eq!(written(&large.to_json(MOST, &none)), said);
        // One more than that, anywhere: the character is not written.
        let too_large = Hero {
            uid: MOST + 1,
            ..large.clone()
        };
        assert_eq!(too_large.to_json(MOST, &none).to_text(), None);
        let too_large = Hero {
            level: MOST + 1,
            ..large.clone()
        };
        assert_eq!(too_large.to_json(MOST, &none).to_text(), None);
        assert_eq!(large.to_json(MOST + 1, &none).to_text(), None);
        let late = Sections {
            silver: Some(SilverSection {
                ts: MOST + 1,
                amount: 1,
            }),
            ..none
        };
        assert_eq!(large.to_json(MOST, &late).to_text(), None);
        let rich = Sections {
            silver: Some(SilverSection {
                ts: 1,
                amount: MOST + 1,
            }),
            ..none
        };
        assert_eq!(large.to_json(MOST, &rich).to_text(), None);
        // The silver in the character itself is not written, so it does not
        // count.
        let unwritten = Hero {
            silver: Some(MOST + 1),
            ..large
        };
        assert!(unwritten.to_json(MOST, &none).to_text().is_some());
    }

    #[test]
    fn what_is_read_writes_itself() {
        // A made-up client of the newest build: Bravo, with two items in the
        // bag and a ring worn.
        let newest = &builds::all()[0];
        let mut world = World::new(newest).character(1_000_202, "Bravo", 87, 9_000);
        world.bag = vec![
            WorldItem {
                uid: 81_001,
                type_id: 1_077_031,
                plus: 0,
                dura: 1,
                max_dura: 1,
                socket1: 0,
                socket2: 0,
                enchant: 0,
                legendary_mark: 0,
                legendary: 0,
                effect: 0,
            },
            WorldItem {
                uid: 81_002,
                type_id: 431_052,
                plus: 9,
                dura: 6_500,
                max_dura: 7_085,
                socket1: 13,
                socket2: 255,
                enchant: 200,
                legendary_mark: 1,
                legendary: 12,
                effect: 0,
            },
        ];
        world.worn[5] = Some(WorldItem {
            uid: 81_003,
            type_id: 150_259,
            plus: 12,
            dura: 4_000,
            max_dura: 4_099,
            socket1: 3,
            socket2: 3,
            enchant: 255,
            legendary_mark: 0,
            legendary: 0,
            effect: 200,
        });
        let source = world.source();
        let located = locate(&source).expect("the record is found");
        let hero = read_hero(&source, &located).expect("a character");
        let bag = read_bag(&source, &located).expect("a bag");
        let worn = read_worn(&source, &located).expect("the worn pieces");
        assert_eq!((bag.unreadable.len(), worn.unreadable), (0, [false; 8]));
        let sections = Sections {
            worn: Some(WornSection {
                ts: 1_700_000_001,
                pieces: &worn.pieces,
            }),
            bag: Some(BagSection {
                ts: 1_700_000_002,
                items: &bag.items,
            }),
            silver: hero.silver.map(|amount| SilverSection {
                ts: 1_700_000_003,
                amount,
            }),
        };
        let said = concat!(
            r#"{"uid":1000202,"name":"Bravo","level":87,"seen":1700000004,"sections":{"#,
            r#""worn":{"ts":1700000001,"pieces":[null,null,null,null,null,"#,
            r#"{"uid":81003,"type":150259,"plus":12,"dura":4000,"max_dura":4099,"#,
            r#""socket1":3,"socket2":3,"enchant":255,"legendary":0,"effect":200},"#,
            r#"null,null]},"#,
            r#""bag":{"ts":1700000002,"items":["#,
            r#"{"uid":81001,"type":1077031,"plus":0,"dura":1,"max_dura":1,"#,
            r#""socket1":0,"socket2":0,"enchant":0,"legendary":0,"slot":0},"#,
            r#"{"uid":81002,"type":431052,"plus":9,"dura":6500,"max_dura":7085,"#,
            r#""socket1":13,"socket2":255,"enchant":200,"legendary":12,"slot":1}]},"#,
            r#""silver":{"ts":1700000003,"amount":9000}}}"#,
        );
        assert_eq!(written(&hero.to_json(1_700_000_004, &sections)), said);
    }
}
