//! The long texts: what would be sent, and what was sent last. What stands there is what goes to
//! the site, sign for sign, but for the line breaks and blanks that make it readable.

use super::ids::*;
use super::parts::{button, dim, main_button, plain, row, title, waits};
use super::words::count;
use crate::proto;
use ccomem_win_ui::{Id, Part};
use serde_json::Value;

/// Something in braces that holds no other braces is kept together in lines of about this
/// length: a thing of the game has ten numbers, and a bag has forty things.
const LINE: usize = 76;

/// What is longer than this is not looked through for that.
const SHORT: usize = 400;

/// How many characters get a line in plain words.
const IN_WORDS: usize = 3;

/// What a long text is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum About {
    /// What would be sent of this character.
    Next(u64),
    /// What was sent last.
    Last,
}

/// A long text in the place of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Long {
    pub about: About,
    /// The bytes. `None` until they are there.
    pub body: Option<Vec<u8>>,
}

pub fn page(long: &Long) -> Vec<Part> {
    let (head, says) = match long.about {
        About::Next(_) => (
            "What would be sent",
            "This is what would be sent of this character. Nothing of it was sent now.",
        ),
        About::Last => (
            "What was sent last",
            "This is what CCOmem sent to the site.",
        ),
    };
    let mut parts = vec![title(head)];
    let back = vec![main_button(BACK, "Back")];
    let Some(body) = &long.body else {
        parts.push(row(waits(), "One moment\u{2026}", None));
        parts.push(Part::Buttons(vec![button(BACK, "Back")]));
        return parts;
    };
    parts.extend(in_words(body).into_iter().map(plain));
    parts.push(dim(format!(
        "{says} Only line breaks and blanks are added."
    )));
    parts.push(Part::Sheet {
        id: Id::new(SHEET),
        text: broken(body),
    });
    parts.push(Part::Buttons(back));
    parts
}

/// What a body holds, one line for each character: "Alpha, level 130: 8 worn pieces, 13 things
/// in the bag, silver."
fn in_words(body: &[u8]) -> Vec<String> {
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return Vec::new();
    };
    let Some(all) = value.get("characters").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = all.iter().take(IN_WORDS).map(one).collect();
    let more = all.len().saturating_sub(IN_WORDS) as u64;
    if more > 0 {
        lines.push(format!("And {}.", count(more, "more", "more")));
    }
    lines
}

fn one(character: &Value) -> String {
    let name = character.get("name").and_then(Value::as_str);
    let level = character.get("level").and_then(Value::as_u64);
    let sections = character.get("sections").and_then(Value::as_object);
    let has = |name: &str| sections.and_then(|sections| sections.get(name));
    let many = |section: &str, list: &str| {
        let all = has(section)?.get(list)?.as_array()?;
        Some(all.iter().filter(|one| !one.is_null()).count() as u64)
    };
    let mut parts = Vec::new();
    if let Some(worn) = many("worn", "pieces") {
        parts.push(count(worn, "worn piece", "worn pieces"));
    }
    if let Some(bag) = many("bag", "items") {
        parts.push(format!("{} in the bag", count(bag, "thing", "things")));
    }
    if has("silver").is_some() {
        parts.push("silver".to_owned());
    }
    let keys = sections.into_iter().flat_map(|sections| sections.keys());
    let warehouses = keys.filter(|key| key.starts_with("warehouse:")).count() as u64;
    if warehouses > 0 {
        parts.push(count(warehouses, "warehouse", "warehouses"));
    }
    if has("warehouse_gold").is_some() {
        parts.push("the gold in the warehouses".to_owned());
    }
    if has("treasure_bank").is_some() {
        parts.push("the Treasure Bank".to_owned());
    }
    if has("compose_bank").is_some() {
        parts.push("the Compose Bank".to_owned());
    }
    let what = match parts.is_empty() {
        true => "nothing new".to_owned(),
        false => parts.join(", "),
    };
    format!(
        "{}, level {}: {what}.",
        proto::shown(name.unwrap_or_default()),
        level.unwrap_or_default()
    )
}

/// The same bytes with line breaks, and two blanks for each step further in. Signs that are not
/// seen, or that turn the direction of a line, are written as numbers, which means the same.
pub fn broken(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let mut out = String::with_capacity(text.len() * 2);
    let (mut deep, mut in_text, mut escaped) = (0usize, false, false);
    let mut rest = text.chars();
    while let Some(sign) = rest.next() {
        if in_text {
            push_seen(&mut out, sign);
            (in_text, escaped) = match (sign, escaped) {
                (_, true) => (true, false),
                ('\\', false) => (true, true),
                (sign, false) => (sign != '"', false),
            };
            continue;
        }
        let line = |out: &mut String, deep: usize| {
            out.push('\n');
            out.extend(std::iter::repeat_n("  ", deep));
        };
        match sign {
            '{' | '[' => {
                out.push(sign);
                if let Some(short) = holds_no_other(rest.as_str()) {
                    let inside: String = rest.by_ref().take(short).collect();
                    push_together(&mut out, &inside, deep + 1);
                } else {
                    deep += 1;
                    line(&mut out, deep);
                }
            }
            '}' | ']' => {
                deep = deep.saturating_sub(1);
                line(&mut out, deep);
                out.push(sign);
            }
            ',' => {
                out.push(sign);
                line(&mut out, deep);
            }
            _ => {
                in_text = sign == '"';
                out.push(sign);
            }
        }
    }
    out
}

/// How many signs there are up to the end of what was just opened, when nothing else is opened
/// before it and no sign in it has to be written in another way.
fn holds_no_other(rest: &str) -> Option<usize> {
    let mut in_text = false;
    for (at, sign) in rest.chars().take(SHORT).enumerate() {
        match sign {
            '\\' => return None,
            sign if !seen(sign) => return None,
            '"' => in_text = !in_text,
            '{' | '[' if !in_text => return None,
            '}' | ']' if !in_text => return Some(at + 1),
            _ => {}
        }
    }
    None
}

/// Writes what [`holds_no_other`] found, with a line break only where a line gets too long.
fn push_together(out: &mut String, inside: &str, deep: usize) {
    let mut long = out.chars().rev().take_while(|&sign| sign != '\n').count();
    let mut in_text = false;
    let parts = inside.split_inclusive(|sign| {
        in_text ^= sign == '"';
        sign == ',' && !in_text
    });
    for part in parts {
        let more = part.chars().count();
        if long + more > LINE && long > deep * 2 {
            out.push('\n');
            out.extend(std::iter::repeat_n("  ", deep));
            long = deep * 2;
        }
        out.push_str(part);
        long += more;
    }
}

/// Whether a sign is seen as what it is. All signs of plain English are, and so are the letters
/// of other languages.
fn seen(sign: char) -> bool {
    sign == ' ' || proto::printable(sign)
}

fn push_seen(out: &mut String, sign: char) {
    if seen(sign) {
        out.push(sign);
        return;
    }
    for unit in sign.encode_utf16(&mut [0; 2]) {
        out.push_str(&format!("\\u{unit:04x}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn without_blanks(text: &str) -> String {
        text.lines().map(str::trim_start).collect()
    }

    #[test]
    fn only_breaks_and_blanks_are_added() {
        let body = json!({
            "characters": [{"level": 130, "name": "Al{p},h\"a & [x] \\",
                "sections": {"bag": {"items": [{"uid": 1}, {"uid": 2}], "ts": 5}}}],
            "format": 1,
        });
        let body = body.to_string();
        let text = broken(body.as_bytes());
        assert_eq!(without_blanks(&text), body);
        assert!(text.lines().count() > 8, "{text}");
        assert!(text.contains("\n        \"bag\":{\n"), "{text}");
        assert!(text.contains("{\"uid\":1},\n"), "{text}");
        // One with many numbers fills its lines, and a comma in a text breaks none.
        let many = "\"a,b\":1,".repeat(30);
        let body = format!("{{\"items\":[{{{many}\"c\":2}}]}}");
        let text = broken(body.as_bytes());
        assert_eq!(without_blanks(&text), body);
        let lengths: Vec<usize> = text.lines().map(str::len).collect();
        assert!(lengths.iter().all(|&long| long <= LINE), "{text}");
        assert_eq!(lengths.len(), 8, "{text}");
    }

    /// A name may hold a sign that turns the line around. Then the text would not show what is
    /// sent.
    #[test]
    fn a_sign_that_is_not_seen_is_a_number() {
        let body = json!({"name": "Al\u{202e}pha"}).to_string();
        let text = broken(body.as_bytes());
        assert_eq!(text, "{\n  \"name\":\"Al\\u202epha\"\n}");
        let (sent, shown): (Value, Value) = (
            serde_json::from_str(&body).unwrap(),
            serde_json::from_str(&text).unwrap(),
        );
        assert_eq!(sent, shown);
        // What is no text at all is shown as well as it goes.
        assert_eq!(broken(b"\xff"), "\u{fffd}");
    }

    #[test]
    fn a_character_in_words() {
        let item = json!({"uid": 1});
        let body = json!({"characters": [
            {"name": "Alpha", "level": 130, "sections": {
                "worn": {"pieces": [item, null, item]},
                "bag": {"items": [item]},
                "silver": {"amount": 250},
                "warehouse:1002": {"items": []},
                "warehouse_gold": {"amount": 1},
                "treasure_bank": {}, "compose_bank": {},
            }},
            {"name": "Bravo", "level": 1, "sections": {}},
        ]});
        assert_eq!(
            in_words(body.to_string().as_bytes()),
            [
                "Alpha, level 130: 2 worn pieces, 1 thing in the bag, silver, 1 warehouse, the \
                 gold in the warehouses, the Treasure Bank, the Compose Bank.",
                "Bravo, level 1: nothing new.",
            ]
        );
        for odd in [&b""[..], b"[]", br#"{"characters": 7}"#] {
            assert_eq!(in_words(odd), Vec::<String>::new());
        }
    }
}
