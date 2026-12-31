//! Made-up input for tests: books as the reader could answer them, and bodies as a server
//! could answer with. They differ from each other, and they are the same on every run, so a
//! test that fails once fails the same way the next time.

use serde_json::{json, Map, Value};

/// The largest whole number the format takes, 2^53 - 1.
const LARGEST: u64 = 9_007_199_254_740_991;

/// Keys that mean something in a book or in an answer, and one that means nothing.
const KEYS: [&str; 16] = [
    "uid",
    "name",
    "level",
    "seen",
    "sections",
    "silver",
    "amount",
    "warehouse_gold",
    "treasure_bank",
    "meteors",
    "dragonballs",
    "online",
    "characters",
    "ok",
    "error",
    "x",
];

/// Names that are easy to take for each other.
const NAMES: [&str; 8] = [
    "Alpha",
    "Bravo",
    "Charlie",
    "alpha",
    "Alpha ",
    " Alpha",
    "Al\u{200b}pha",
    "Alpha\u{0}",
];

/// Characters that are easy to get wrong: signs with a meaning in JSON and in other places,
/// control characters, characters that cannot be seen, blanks that are not a space, and
/// letters outside ASCII.
const ODD: [char; 26] = [
    '"',
    '\\',
    '/',
    '\'',
    '<',
    '>',
    '{',
    '}',
    '%',
    '\u{0}',
    '\u{7}',
    '\u{1b}',
    '\u{7f}',
    '\u{85}',
    '\u{ad}',
    '\u{200b}',
    '\u{2028}',
    '\u{202e}',
    '\u{feff}',
    '\u{e0041}',
    '\u{a0}',
    '\u{3000}',
    '\u{e4}',
    '\u{df}',
    '\u{430}',
    '\u{1f600}',
];

/// What the answer that says "taken" holds under its three keys, as JSON text.
const RIGHT: [(&str, &str); 3] = [("ok", "true"), ("integration", "\"cco\""), ("format", "1")];

/// Other things that could stand under each of the three keys. An empty one stands for a
/// key that is missing.
const WRONG: [&[&str]; 3] = [
    &["false", "\"true\"", "1", "null", "[true]", ""],
    &["\"mqtt\"", "\"CCO\"", "\"cco \"", "\"\"", "1", "null", ""],
    &[
        "2", "0", "\"1\"", "1.0", "1.5", "1e0", "-1", "null", "true", "[1]", "",
    ],
];

/// A source of made-up input.
pub struct Source {
    state: u64,
}

impl Source {
    /// A source that gives the same input for the same seed.
    pub fn new(seed: u64) -> Self {
        // The steps below never leave zero, so the start must not be zero.
        Source { state: seed | 1 }
    }

    /// The next number (xorshift, 64 bits).
    fn number(&mut self) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state
    }

    /// A number from 0 up to, and not including, `limit`.
    pub fn below(&mut self, limit: usize) -> usize {
        (self.number() % limit as u64) as usize
    }

    /// One of these.
    pub fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }

    /// Up to `longest` characters: signs of a keyboard, spaces, and odd ones.
    pub fn text(&mut self, longest: usize) -> String {
        let length = self.below(longest + 1);
        (0..length)
            .map(|_| match self.below(5) {
                0 => self.pick(&ODD),
                1 => ' ',
                _ => char::from(b'!' + self.below(94) as u8),
            })
            .collect()
    }

    /// Any JSON value, with lists and objects nested `depth` deep at most.
    pub fn value(&mut self, depth: usize) -> Value {
        let kinds = if depth == 0 { 6 } else { 8 };
        match self.below(kinds) {
            0 => Value::Null,
            1 => Value::Bool(self.below(2) == 0),
            2 | 3 => self.any_number(),
            4 => Value::String(self.text(12)),
            5 => Value::String(self.pick(&NAMES).to_string()),
            6 => {
                let length = self.below(4);
                Value::Array((0..length).map(|_| self.value(depth - 1)).collect())
            }
            _ => {
                let mut parts = Map::new();
                for _ in 0..self.below(4) {
                    let key = self.pick(&KEYS).to_string();
                    parts.insert(key, self.value(depth - 1));
                }
                Value::Object(parts)
            }
        }
    }

    /// A number of any kind: small, at the edge of what the format takes, negative, or not
    /// whole.
    fn any_number(&mut self) -> Value {
        match self.below(10) {
            0 => json!(0),
            1 => json!(LARGEST),
            2 => json!(LARGEST + 1),
            3 => json!(u64::MAX),
            4 => json!(-1),
            5 => json!(i64::MIN),
            6 => json!(2.5),
            7 => json!(1e300),
            _ => json!(1000 + self.below(6)),
        }
    }

    /// A book as the reader answers with it, with one part or another wrong now and then.
    /// One in 25 is no book at all.
    pub fn book(&mut self) -> Value {
        if self.below(25) == 0 {
            return self.value(3);
        }
        let count = self.pick(&[0, 1, 2, 3, 5, 10, 63, 64, 65, 70, 150]);
        let characters: Vec<Value> = (0..count).map(|index| self.character(index)).collect();
        let mut online = Vec::new();
        for index in 0..count {
            if self.below(3) == 0 {
                online.push(json!(1000 + index));
            }
        }
        for _ in 0..self.below(3) {
            online.push(self.value(1));
        }

        let mut book = Map::new();
        book.insert("ok".to_string(), json!(true));
        book.insert("rev".to_string(), json!(self.below(100)));
        book.insert("builds".to_string(), json!({"serial": 3}));
        book.insert("online".to_string(), Value::Array(online));
        book.insert("characters".to_string(), Value::Array(characters));
        match self.below(16) {
            0 => {
                book.insert("online".to_string(), self.value(2));
            }
            1 => {
                book.insert("characters".to_string(), self.value(2));
            }
            2 => {
                book.remove("online");
            }
            3 => {
                book.remove("characters");
            }
            _ => {}
        }
        Value::Object(book)
    }

    /// One character of a book. Mostly as the reader writes it; now and then with an id or a
    /// name that another one has too, with a name that is long or odd, or with a part of the
    /// wrong type.
    fn character(&mut self, index: usize) -> Value {
        if self.below(30) == 0 {
            return self.value(2);
        }
        let uid = match self.below(12) {
            0 => self.value(1),
            1 => json!(1000 + self.below(4)),
            _ => json!(1000 + index),
        };
        let name = match self.below(14) {
            0 => self.value(1),
            1 => json!(self.text(100)),
            2 | 3 => json!(self.pick(&NAMES)),
            // Longer than a message shows. These are all the same up to the cut.
            4 => json!(format!("{}{index}", "Alpha".repeat(15))),
            // Longer still, wide, and each different from its first character on.
            5 => json!(format!("{index}{}", "\u{1f600}".repeat(80))),
            _ => json!(format!("Alpha{index}")),
        };
        let level = match self.below(8) {
            0 => self.value(1),
            _ => json!(1 + self.below(140)),
        };
        let seen = match self.below(8) {
            0 => self.value(1),
            1 => json!(1_767_000_000),
            _ => json!(1_767_000_000 + self.below(200_000)),
        };
        let sections = match self.below(10) {
            0 => self.value(2),
            _ => {
                let mut sections = Map::new();
                for name in ["silver", "warehouse_gold"] {
                    if self.below(8) != 0 {
                        let section = json!({"ts": 1_767_000_000, "amount": self.amount()});
                        sections.insert(name.to_string(), section);
                    }
                }
                if self.below(8) != 0 {
                    let bank = json!({
                        "ts": 1_767_000_000,
                        "meteors": self.amount(),
                        "dragonballs": self.amount(),
                    });
                    sections.insert("treasure_bank".to_string(), bank);
                }
                Value::Object(sections)
            }
        };
        json!({"uid": uid, "name": name, "level": level, "seen": seen, "sections": sections})
    }

    /// An amount as a section holds it: mostly a whole number, now and then nothing, a
    /// number at the edge of what the format takes, or something that is no number.
    fn amount(&mut self) -> Value {
        match self.below(40) {
            0..=3 => Value::Null,
            4 | 5 => self.value(1),
            6 => json!(LARGEST),
            7 => json!(LARGEST + 1),
            _ => json!(self.below(1_000_000)),
        }
    }

    /// The body of an answer: the one that says "taken", one that almost does, or anything
    /// at all.
    pub fn body(&mut self) -> Vec<u8> {
        match self.below(12) {
            0..=2 => self.taken().into_bytes(),
            3..=5 => self.almost_taken().into_bytes(),
            6 => self.wrapped(),
            7 => self.value(3).to_string().into_bytes(),
            8 => {
                let length = self.below(200);
                (0..length).map(|_| self.below(256) as u8).collect()
            }
            9 => self.text(200).into_bytes(),
            10 => self.deep(),
            _ => self.long(),
        }
    }

    /// The answer that says a message was taken, laid out in one of many ways.
    fn taken(&mut self) -> String {
        let parts = RIGHT.map(|(key, value)| format!("\"{key}\": {value}"));
        self.laid_out(parts.to_vec())
    }

    /// The same answer with one of its three parts wrong or missing.
    fn almost_taken(&mut self) -> String {
        let changed = self.below(3);
        let mut parts = Vec::new();
        for (index, (key, right)) in RIGHT.into_iter().enumerate() {
            let value = if index == changed {
                self.pick(WRONG[index])
            } else {
                right
            };
            if !value.is_empty() {
                parts.push(format!("\"{key}\": {value}"));
            }
        }
        self.laid_out(parts)
    }

    /// These parts as a JSON object: in any order, with other keys among them, and with
    /// blanks where JSON allows them.
    fn laid_out(&mut self, mut parts: Vec<String>) -> String {
        for _ in 0..self.below(3) {
            let key = self.pick(&["note", "entry", "x"]);
            parts.push(format!("\"{key}\": {}", self.value(1)));
        }
        let first = self.below(parts.len().max(1));
        parts.rotate_left(first);
        let blank = self.pick(&["", "", " ", "\n", "\t ", "\r\n"]);
        let between = format!(",{blank}");
        format!("{blank}{{{blank}{}{blank}}}{blank}", parts.join(&between))
    }

    /// The answer that says "taken", inside something else or damaged.
    fn wrapped(&mut self) -> Vec<u8> {
        let taken = self.taken();
        let text = match self.below(7) {
            0 => format!("[{taken}]"),
            1 => format!("{{\"result\": {taken}}}"),
            2 => Value::String(taken).to_string(),
            3 => format!("{taken}{taken}"),
            4 => format!("{taken} and more"),
            5 => format!("\u{feff}{taken}"),
            _ => {
                let mut bytes = taken.into_bytes();
                let kept = self.below(bytes.len());
                bytes.truncate(kept);
                return bytes;
            }
        };
        text.into_bytes()
    }

    /// Lists in lists, or objects in objects, far deeper than anything a server sends.
    fn deep(&mut self) -> Vec<u8> {
        let depth = 1 + self.below(3_000);
        let inside = if self.below(2) == 0 {
            self.taken()
        } else {
            "1".to_string()
        };
        let (open, close) = self.pick(&[("[", "]"), ("{\"a\":", "}")]);
        format!("{}{inside}{}", open.repeat(depth), close.repeat(depth)).into_bytes()
    }

    /// The answer that says "taken", with far more around it than anything a server sends.
    fn long(&mut self) -> Vec<u8> {
        let taken = self.taken();
        let text = match self.below(3) {
            0 => format!("{}{taken}", " ".repeat(20_000)),
            1 => format!("{taken}{}", "\n".repeat(20_000)),
            _ => format!(
                "{{\"note\": \"{}\", \"ok\": true, \"integration\": \"cco\", \"format\": 1}}",
                "x".repeat(20_000)
            ),
        };
        text.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::Source;

    #[test]
    fn the_same_seed_gives_the_same_input() {
        let mut one = Source::new(7);
        let mut other = Source::new(7);

        for _ in 0..200 {
            assert_eq!(one.book(), other.book());
            assert_eq!(one.body(), other.body());
            assert_eq!(one.text(50), other.text(50));
        }
    }

    /// The books are worth testing with only if they hold what a message has to deal with.
    #[test]
    fn the_books_hold_what_must_be_dealt_with() {
        let mut source = Source::new(7);
        let books: Vec<Value> = (0..2_000).map(|_| source.book()).collect();
        let count = |wanted: &dyn Fn(&Value) -> bool| books.iter().filter(|b| wanted(b)).count();
        let with_characters = |wanted: &dyn Fn(&[Value]) -> bool| {
            count(&|book| book["characters"].as_array().is_some_and(|c| wanted(c)))
        };

        assert!(count(&|book| !book.is_object()) > 20);
        assert!(count(&|book| book.is_object() && !book["characters"].is_array()) > 100);
        assert!(count(&|book| book.is_object() && !book["online"].is_array()) > 100);
        assert!(with_characters(&|list| list.is_empty()) > 100);
        assert!(with_characters(&|list| list.len() == 64) > 100);
        assert!(with_characters(&|list| list.len() > 64) > 300);
        assert!(with_characters(&|list| list.iter().any(|c| !c.is_object())) > 300);
        assert!(with_characters(&|list| list.iter().any(|c| !c["name"].is_string())) > 300);
        assert!(with_characters(&|list| list.iter().any(|c| !c["uid"].is_u64())) > 300);
        assert!(with_characters(&|list| list.iter().any(|c| !c["sections"].is_object())) > 300);
        assert!(
            with_characters(&|list| {
                list.iter().any(|c| {
                    c["name"]
                        .as_str()
                        .is_some_and(|name| name.chars().count() > 64)
                })
            }) > 300
        );
        assert!(
            with_characters(&|list| {
                let names: Vec<&str> = list.iter().filter_map(|c| c["name"].as_str()).collect();
                names
                    .iter()
                    .enumerate()
                    .any(|(at, name)| names[..at].contains(name))
            }) > 300
        );
    }

    /// The bodies are worth testing with only if they hold what an answer has to be told
    /// apart from.
    #[test]
    fn the_bodies_hold_what_must_be_told_apart() {
        let mut source = Source::new(7);
        let bodies: Vec<Vec<u8>> = (0..5_000).map(|_| source.body()).collect();
        // Each body with what it reads as, if it is JSON at all.
        let read: Vec<(&[u8], Option<Value>)> = bodies
            .iter()
            .map(|body| (body.as_slice(), serde_json::from_slice(body).ok()))
            .collect();
        let count = |wanted: &dyn Fn(&[u8]) -> bool| read.iter().filter(|(b, _)| wanted(b)).count();
        let count_read = |wanted: &dyn Fn(&Value) -> bool| {
            let read = read.iter().filter_map(|(_, answer)| answer.as_ref());
            read.filter(|answer| wanted(answer)).count()
        };
        let says = |answer: &Value, key: &str, value: &str| {
            let value: Value = serde_json::from_str(value).expect("JSON");
            answer.is_object() && answer[key] == value
        };
        let ok = |answer: &Value| says(answer, "ok", "true");
        let integration = |answer: &Value| says(answer, "integration", "\"cco\"");
        let format = |answer: &Value| says(answer, "format", "1");
        let right = |answer: &Value| ok(answer) && integration(answer) && format(answer);

        assert!(count_read(&|answer| right(answer)) > 1_000);
        assert!(count_read(&|answer| answer.is_object() && !right(answer)) > 1_000);
        assert!(count_read(&|answer| ok(answer) && format(answer) && !right(answer)) > 200);
        assert!(count_read(&|answer| ok(answer) && integration(answer) && !right(answer)) > 200);
        assert!(
            count_read(&|answer| integration(answer) && format(answer) && !right(answer)) > 200
        );
        assert!(count_read(&|answer| !answer.is_object()) > 300);
        assert!(read.iter().filter(|(_, answer)| answer.is_none()).count() > 1_000);
        assert!(count(&|body| body.is_empty()) >= 1);
        assert!(count(&|body| std::str::from_utf8(body).is_err()) > 200);
        assert!(count(&|body| body.len() > 10_000) > 200);
    }
}
