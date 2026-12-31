//! The book as JSON text, for other programs.
//!
//! [`Book::characters_json`] gives the list of the characters, each in the
//! shape that `docs/PROTOCOL.md` describes in section 5. The text has no
//! spaces and a fixed order: the characters by their ids, and the sections
//! and the keys always in the same order. So the same book always gives the
//! same bytes, and two texts can be compared to see whether something
//! changed.

use crate::book::{Amount, Bag, Book, Character, ComposeBank, Item, TreasureBank, Warehouse, Worn};

impl Book {
    /// The characters of the book as one JSON array.
    ///
    /// A section that the book has nothing for is left out. A character that
    /// the person skips is not in the book, so it is not in the text either.
    /// The book does not know the keeper of a warehouse, and writes 0 for it.
    /// The capacity is null as long as no list said it.
    pub fn characters_json(&self) -> String {
        let mut out = String::new();
        array(&mut out, self.characters(), character);
        out
    }
}

/// Writes `[...]`, each value by `write`.
fn array<T>(
    out: &mut String,
    values: impl IntoIterator<Item = T>,
    mut write: impl FnMut(&mut String, T),
) {
    out.push('[');
    for (place, value) in values.into_iter().enumerate() {
        if place > 0 {
            out.push(',');
        }
        write(out, value);
    }
    out.push(']');
}

/// Writes the parts of one JSON object, with the commas between them.
struct Object<'a> {
    out: &'a mut String,
    empty: bool,
}

impl<'a> Object<'a> {
    fn begin(out: &'a mut String) -> Object<'a> {
        out.push('{');
        Object { out, empty: true }
    }

    /// Writes the key, and gives the text to write the value to.
    fn key(&mut self, key: &str) -> &mut String {
        if !self.empty {
            self.out.push(',');
        }
        self.empty = false;
        text(self.out, key);
        self.out.push(':');
        self.out
    }

    fn number(&mut self, key: &str, number: u64) {
        let digits = number.to_string();
        self.key(key).push_str(&digits);
    }

    fn end(self) {
        self.out.push('}');
    }
}

/// Writes a JSON string. A control character becomes `\u00XX`. Everything
/// else but the quote and the backslash stays as it is, as UTF-8.
fn text(out: &mut String, value: &str) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            // All of them are below U+00A0.
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn character(out: &mut String, character: &Character) {
    let mut object = Object::begin(out);
    object.number("uid", character.uid());
    text(object.key("name"), character.name());
    object.number("level", u64::from(character.level()));
    object.number("seen", character.seen());
    let mut sections = Object::begin(object.key("sections"));
    if let Some(kept) = character.worn() {
        worn(sections.key("worn"), &kept);
    }
    if let Some(kept) = character.bag() {
        bag(sections.key("bag"), kept);
    }
    if let Some(kept) = character.silver() {
        amount(sections.key("silver"), kept);
    }
    for (map, kept) in character.warehouses() {
        warehouse(sections.key(&format!("warehouse:{map}")), kept);
    }
    if let Some(kept) = character.warehouse_gold() {
        amount(sections.key("warehouse_gold"), kept);
    }
    if let Some(kept) = character.treasure_bank() {
        treasure_bank(sections.key("treasure_bank"), kept);
    }
    if let Some(kept) = character.compose_bank() {
        compose_bank(sections.key("compose_bank"), &kept);
    }
    sections.end();
    object.end();
}

/// Writes an item. `last` is the key and the number that come after those
/// that every item has: the slot, or the effect of a worn piece.
fn item(out: &mut String, item: &Item, last: (&str, u64)) {
    let mut object = Object::begin(out);
    object.number("uid", item.uid);
    object.number("type", item.kind);
    object.number("plus", item.plus);
    object.number("dura", item.dura);
    object.number("max_dura", item.max_dura);
    object.number("socket1", item.socket1);
    object.number("socket2", item.socket2);
    object.number("enchant", item.enchant);
    object.number("legendary", item.legendary);
    object.number(last.0, last.1);
    object.end();
}

/// Writes the items of a list. The slot of an item is its place in the list.
fn items(out: &mut String, list: &[Item]) {
    array(out, (0..).zip(list), |out, (slot, kept)| {
        item(out, kept, ("slot", slot));
    });
}

fn worn(out: &mut String, worn: &Worn) {
    let mut object = Object::begin(out);
    object.number("ts", worn.ts);
    array(
        object.key("pieces"),
        &worn.pieces,
        |out, piece| match piece {
            Some(piece) => item(out, &piece.item, ("effect", piece.effect)),
            None => out.push_str("null"),
        },
    );
    object.end();
}

fn bag(out: &mut String, bag: &Bag) {
    let mut object = Object::begin(out);
    object.number("ts", bag.ts);
    items(object.key("items"), &bag.items);
    object.end();
}

fn amount(out: &mut String, amount: Amount) {
    let mut object = Object::begin(out);
    object.number("ts", amount.ts);
    object.number("amount", amount.amount);
    object.end();
}

fn warehouse(out: &mut String, warehouse: &Warehouse) {
    let mut object = Object::begin(out);
    object.number("ts", warehouse.ts);
    object.number("npc", warehouse.npc());
    match warehouse.capacity {
        Some(capacity) => object.number("capacity", u64::from(capacity)),
        None => object.key("capacity").push_str("null"),
    }
    object.number("listed", warehouse.listed);
    items(object.key("items"), &warehouse.items);
    object.end();
}

fn treasure_bank(out: &mut String, bank: TreasureBank) {
    let mut object = Object::begin(out);
    object.number("ts", bank.ts);
    let counts = [
        ("meteors", "meteors_ts", bank.meteors),
        ("dragonballs", "dragonballs_ts", bank.dragonballs),
    ];
    for (count, time, said) in counts {
        match said {
            Some(said) => {
                object.number(count, said.amount);
                object.number(time, said.ts);
            }
            None => {
                object.key(count).push_str("null");
                object.key(time).push_str("null");
            }
        }
    }
    object.end();
}

fn compose_bank(out: &mut String, bank: &ComposeBank) {
    let mut object = Object::begin(out);
    object.number("ts", bank.ts);
    let mut amounts = Object::begin(object.key("amounts"));
    for (category, amount) in bank.amounts {
        amounts.number(&category.to_string(), amount);
    }
    amounts.end();
    object.end();
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::book::Seen;
    use crate::kinds::{Event, ItemRec, Treasure, COMPOSE_CATEGORIES};

    pub(crate) const ALPHA: u64 = 3_300_417;
    pub(crate) const BRAVO: u64 = 3_300_985;
    pub(crate) const T: u64 = 1_900_000_000;

    pub(crate) fn who(uid: u64, name: &str) -> Seen {
        Seen {
            uid,
            name: name.to_owned(),
            level: 70,
            silver: None,
            map_id: Some(1002),
            bag: None,
            bag_holes: 0,
            worn: None,
            worn_holes: [false; 8],
        }
    }

    pub(crate) fn record(uid: u64) -> ItemRec {
        ItemRec {
            uid,
            kind: 480_000 + uid,
            plus: 6,
            dura: 700,
            max_dura: 900,
            socket1: 255,
            socket2: 13,
            enchant: 3,
            legendary: 0,
            effect: 0,
        }
    }

    pub(crate) fn enter(book: &mut Book, seen: &Seen, now: u64) {
        book.look(seen, now);
        assert!(book.look(seen, now));
    }

    /// Alpha with something in every section, and Bravo with none.
    pub(crate) fn two_characters() -> Book {
        let mut book = Book::new();
        enter(&mut book, &who(BRAVO, "Bravo"), T);
        let mut pieces = [None; 8];
        pieces[2] = Some(ItemRec {
            legendary: 17,
            effect: 203,
            ..record(1)
        });
        let alpha = Seen {
            silver: Some(250),
            bag: Some(vec![record(31), record(32)]),
            worn: Some(pieces),
            ..who(ALPHA, "Alpha")
        };
        enter(&mut book, &alpha, T + 1);
        let bank = |which, total| Event::BankSaid { which, total };
        let list = |uid| Event::WarehouseListed {
            capacity: (uid != 9).then_some(60),
            items: vec![record(uid)],
        };
        let mut hears = |event, now, map| {
            assert!(book.feed(ALPHA, &[event], now, Some(map), false));
        };
        hears(list(8), T + 2, 1020);
        hears(list(9), T + 3, 1002);
        let (uid, item) = (10, None);
        hears(Event::WarehouseDeposit { uid, item }, T + 4, 1002);
        hears(Event::WarehouseGold { amount: 81_000 }, T + 5, 1002);
        hears(bank(Treasure::DragonBalls, 46), T + 6, 1002);
        let amounts = vec![(113, 25), (900, 2)];
        hears(Event::ComposeBank { amounts }, T + 7, 1002);
        book
    }

    #[test]
    fn a_book_with_two_characters() {
        let numbers = concat!(
            r#""plus":6,"dura":700,"max_dura":900,"socket1":255,"socket2":13,"#,
            r#""enchant":3,"legendary":"#
        );
        let expected = [
            r#"[{"uid":3300417,"name":"Alpha","level":70,"seen":1900000001,"sections":{"#,
            r#""worn":{"ts":1900000001,"pieces":[null,null,"#,
            r#"{"uid":1,"type":480001,NUMBERS17,"effect":203},null,null,null,null,null]},"#,
            r#""bag":{"ts":1900000001,"items":[{"uid":31,"type":480031,NUMBERS0,"slot":0},"#,
            r#"{"uid":32,"type":480032,NUMBERS0,"slot":1}]},"#,
            r#""silver":{"ts":1900000001,"amount":250},"#,
            r#""warehouse:1002":{"ts":1900000004,"npc":0,"capacity":null,"listed":1900000003,"#,
            r#""items":[{"uid":9,"type":480009,NUMBERS0,"slot":0},"#,
            r#"{"uid":10,"type":0,"plus":0,"dura":0,"max_dura":0,"socket1":0,"socket2":0,"#,
            r#""enchant":0,"legendary":0,"slot":1}]},"#,
            r#""warehouse:1020":{"ts":1900000002,"npc":0,"capacity":60,"listed":1900000002,"#,
            r#""items":[{"uid":8,"type":480008,NUMBERS0,"slot":0}]},"#,
            r#""warehouse_gold":{"ts":1900000005,"amount":81000},"#,
            r#""treasure_bank":{"ts":1900000006,"meteors":null,"meteors_ts":null,"#,
            r#""dragonballs":46,"dragonballs_ts":1900000006},"#,
            r#""compose_bank":{"ts":1900000007,"amounts":{"111":0,"113":25,"114":0,"117":0,"#,
            r#""118":0,"120":0,"121":0,"130":0,"131":0,"132":0,"133":0,"134":0,"150":0,"#,
            r#""151":0,"152":0,"160":0,"421":0,"444":0,"500":0,"555":0,"900":2}}}},"#,
            r#"{"uid":3300985,"name":"Bravo","level":70,"seen":1900000000,"sections":{}}]"#,
        ];
        let expected = expected.concat().replace("NUMBERS", numbers);
        let book = two_characters();
        assert_eq!(book.characters_json(), expected);
        // The same again, and from a book that was made again.
        assert_eq!(book.characters_json(), expected);
        assert_eq!(two_characters().characters_json(), expected);
        assert_eq!(Book::new().characters_json(), "[]");
    }

    #[test]
    fn a_skipped_character_is_not_in_the_text() {
        let mut book = two_characters();
        assert!(book.skip(ALPHA));
        let text = book.characters_json();
        assert!(
            text.starts_with(r#"[{"uid":3300985,"name":"Bravo","#),
            "{text}"
        );
        assert!(!text.contains("Alpha"));
    }

    #[test]
    fn names_are_escaped() {
        let mut book = Book::new();
        enter(&mut book, &who(ALPHA, "Al\"p\\h\u{e9}\u{4e2d}"), T);
        let text = book.characters_json();
        assert!(text.contains("\"name\":\"Al\\\"p\\\\h\u{e9}\u{4e2d}\","));
        assert_eq!(name_of(&text), "Al\"p\\h\u{e9}\u{4e2d}");

        // No name in the book has a control character. The writer does not
        // count on it.
        let mut out = String::new();
        super::text(&mut out, "a\0b\n\u{1f}\u{7f}\u{85}/");
        assert_eq!(out, r#""a\u0000b\u000a\u001f\u007f\u0085/""#);
        assert_eq!(parse(&out), Json::Text("a\0b\n\u{1f}\u{7f}\u{85}/".into()));
    }

    fn name_of(text: &str) -> String {
        let Json::List(characters) = parse(text) else {
            panic!("the text is a list");
        };
        match &characters[0].object()[1] {
            (key, Json::Text(name)) if key == "name" => name.clone(),
            other => panic!("no name: {other:?}"),
        }
    }

    // ---- A strict reader of the JSON that this module writes ----

    #[derive(Debug, Clone, PartialEq)]
    pub(crate) enum Json {
        Null,
        Number(u64),
        Text(String),
        List(Vec<Json>),
        Object(Vec<(String, Json)>),
    }

    impl Json {
        fn object(&self) -> &[(String, Json)] {
            match self {
                Json::Object(parts) => parts,
                other => panic!("not an object: {other:?}"),
            }
        }

        fn list(&self) -> &[Json] {
            match self {
                Json::List(values) => values,
                other => panic!("not a list: {other:?}"),
            }
        }

        fn keys(&self) -> Vec<&str> {
            self.object().iter().map(|(key, _)| key.as_str()).collect()
        }

        fn at(&self, key: &str) -> &Json {
            let found = self.object().iter().find(|(name, _)| name == key);
            &found.unwrap_or_else(|| panic!("no {key}")).1
        }

        fn number(&self) -> u64 {
            match self {
                Json::Number(number) => *number,
                other => panic!("not a number: {other:?}"),
            }
        }
    }

    /// Reads one value and nothing after it. Panics on anything that is not
    /// strict JSON, on a space between the parts, on a key that comes twice
    /// and on a number that is not whole.
    pub(crate) fn parse(text: &str) -> Json {
        let mut rest = text;
        let value = value(&mut rest);
        assert_eq!(rest, "");
        value
    }

    fn take(rest: &mut &str) -> char {
        let mut chars = rest.chars();
        let c = chars.next().expect("the text goes on");
        *rest = chars.as_str();
        c
    }

    fn skip(rest: &mut &str, c: char) -> bool {
        match rest.strip_prefix(c) {
            Some(after) => {
                *rest = after;
                true
            }
            None => false,
        }
    }

    fn value(rest: &mut &str) -> Json {
        if let Some(after) = rest.strip_prefix("null") {
            *rest = after;
            return Json::Null;
        }
        if rest.starts_with('"') {
            return Json::Text(string(rest));
        }
        if skip(rest, '[') {
            let mut values = Vec::new();
            if !skip(rest, ']') {
                loop {
                    values.push(value(rest));
                    if skip(rest, ']') {
                        break;
                    }
                    assert_eq!(take(rest), ',');
                }
            }
            return Json::List(values);
        }
        if skip(rest, '{') {
            let mut parts: Vec<(String, Json)> = Vec::new();
            if !skip(rest, '}') {
                loop {
                    let key = string(rest);
                    assert!(parts.iter().all(|part| part.0 != key), "{key} twice");
                    assert_eq!(take(rest), ':');
                    parts.push((key, value(rest)));
                    if skip(rest, '}') {
                        break;
                    }
                    assert_eq!(take(rest), ',');
                }
            }
            return Json::Object(parts);
        }
        let end = rest.find(|c: char| !c.is_ascii_digit());
        let (digits, after) = rest.split_at(end.unwrap_or(rest.len()));
        assert!(digits == "0" || !digits.starts_with('0'), "{digits}");
        *rest = after;
        Json::Number(digits.parse().expect("a whole number"))
    }

    fn string(rest: &mut &str) -> String {
        assert_eq!(take(rest), '"');
        let mut out = String::new();
        loop {
            match take(rest) {
                '"' => return out,
                '\\' => match take(rest) {
                    c @ ('"' | '\\') => out.push(c),
                    'u' => {
                        let code: String = (0..4).map(|_| take(rest)).collect();
                        let code = u32::from_str_radix(&code, 16).expect("four hex digits");
                        out.push(char::from_u32(code).expect("a character"));
                    }
                    other => panic!("\\{other}"),
                },
                c => {
                    assert!(!c.is_control());
                    out.push(c);
                }
            }
        }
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

    fn check_items(list: &Json, most: usize) {
        assert!(list.list().len() <= most);
        for (slot, item) in list.list().iter().enumerate() {
            assert_eq!(item.keys(), [&ITEM[..], &["slot"]].concat());
            assert_eq!(item.at("slot").number(), slot as u64);
        }
    }

    /// Checks a text against the shape of the protocol: every key that it
    /// names, in the order of this module, and no other.
    pub(crate) fn check_shape(text: &str) {
        let parsed = parse(text);
        assert!(parsed.list().len() <= 64);
        for character in parsed.list() {
            assert_eq!(
                character.keys(),
                ["uid", "name", "level", "seen", "sections"]
            );
            for (name, section) in character.at("sections").object() {
                match name.as_str() {
                    "worn" => {
                        assert_eq!(section.keys(), ["ts", "pieces"]);
                        assert_eq!(section.at("pieces").list().len(), 8);
                        for piece in section.at("pieces").list() {
                            if *piece != Json::Null {
                                assert_eq!(piece.keys(), [&ITEM[..], &["effect"]].concat());
                            }
                        }
                    }
                    "bag" => {
                        assert_eq!(section.keys(), ["ts", "items"]);
                        check_items(section.at("items"), 64);
                    }
                    "silver" | "warehouse_gold" => assert_eq!(section.keys(), ["ts", "amount"]),
                    "treasure_bank" => assert_eq!(
                        section.keys(),
                        [
                            "ts",
                            "meteors",
                            "meteors_ts",
                            "dragonballs",
                            "dragonballs_ts"
                        ]
                    ),
                    "compose_bank" => {
                        assert_eq!(section.keys(), ["ts", "amounts"]);
                        let named = COMPOSE_CATEGORIES.map(|category| category.to_string());
                        assert_eq!(section.at("amounts").keys(), named);
                    }
                    other => {
                        let map = other.strip_prefix("warehouse:").expect("a known section");
                        assert_ne!(map.parse::<u32>().expect("a map id"), 0);
                        assert_eq!(section.keys(), ["ts", "npc", "capacity", "listed", "items"]);
                        if *section.at("capacity") != Json::Null {
                            section.at("capacity").number();
                        }
                        check_items(section.at("items"), 200);
                    }
                }
                section.at("ts").number();
            }
        }
    }

    #[test]
    fn the_text_has_the_shape_of_the_protocol() {
        check_shape("[]");
        check_shape(&two_characters().characters_json());
    }
}
