//! Throws 5,000 made-up bodies at the two readers of answers. Whatever a
//! server says, the program must not stop with a panic, and what it does
//! read must keep to the protocol's limits.

use ccomem_app::proto::{refusal, standing, version_below, Refusal, MAX_WHOLE};
use serde_json::Value;
use std::collections::HashSet;

/// A good answer, as PROTOCOL 6 gives it.
const GOOD: &str = r#"{"ok":true,"linked":true,"interval":60,"skip":[101,102],"players":false,
    "resend":"r-1","program":{"min":"0.1.0","latest":"0.2.0"},"builds":{"serial":3}}"#;

/// The eleven refusals of PROTOCOL 6, each with its status.
const REFUSALS: [(u16, &str); 11] = [
    (
        400,
        r#"{"ok":false,"error":"bad-request","field":"characters"}"#,
    ),
    (400, r#"{"ok":false,"error":"time"}"#),
    (403, r#"{"ok":false,"error":"not-seen"}"#),
    (401, r#"{"ok":false,"error":"clock","now":1798700000}"#),
    (401, r#"{"ok":false,"error":"signature"}"#),
    (401, r#"{"ok":false,"error":"unknown-key"}"#),
    (403, r#"{"ok":false,"error":"not-confirmed"}"#),
    (409, r#"{"ok":false,"error":"number"}"#),
    (413, r#"{"ok":false,"error":"too-large"}"#),
    (429, r#"{"ok":false,"error":"slow-down","retry_after":120}"#),
    (503, r#"{"ok":false,"error":"try-later"}"#),
];

/// Values to put where another value belongs: wrong types, numbers at and
/// over every limit, and pieces that are not JSON at all.
const ODD: [&str; 44] = [
    "null",
    "true",
    "false",
    "0",
    "1",
    "59",
    "60",
    "61",
    "-1",
    "-0",
    "1.5",
    "60.0",
    "6e1",
    "1E400",
    "-1e-400",
    "9007199254740991",
    "9007199254740992",
    "18446744073709551615",
    "18446744073709551616",
    "\"\"",
    "\"text\"",
    "\"0.1.0\"",
    "\"1..2\"",
    "\"clock\"",
    "\"\\u0000\"",
    "\"\\ud800\"",
    "\"\\ud83d\\ude00\"",
    "\"\u{1b}[31m\"",
    "[]",
    "[1]",
    "[[]]",
    "[null]",
    "[-1]",
    "[1.5]",
    "[9007199254740992]",
    "{}",
    "{\"a\":1}",
    "tru",
    "",
    "\"open",
    "01",
    "NaN",
    "0x10",
    "'text'",
];

/// A small source of made-up numbers with a fixed start, so that a failure
/// shows up again in the next run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.roll() % limit as u64) as usize
    }
}

/// Brackets inside brackets, far deeper than any answer goes.
fn deep(open: &str, inside: &str, close: &str, dice: &mut Dice) -> String {
    let depth = [1, 2, 100, 127, 128, 129, 1000, 50_000][dice.below(8)];
    open.repeat(depth) + inside + &close.repeat(depth)
}

/// Something to put where a value belongs: half of the time one of the
/// fixed odd values, and the other half something made up on the spot.
fn odd(dice: &mut Dice) -> String {
    match dice.below(12) {
        0 => "9".repeat(1 + dice.below(400)),
        1 => format!("\"{}\"", "a".repeat(dice.below(5000))),
        2 => deep("[", ["", "7", "\"a\""][dice.below(3)], "]", dice),
        3 => deep("{\"a\":", "7", "}", dice),
        // A whole number of any size up to 64 bits.
        4 => (dice.roll() >> dice.below(64)).to_string(),
        // A short text of digits, dots and more, which now and then is a version.
        5 => {
            let letters = ['0', '1', '2', '9', '.', '.', 'a', '-'];
            let text: String = (0..dice.below(6)).map(|_| letters[dice.below(8)]).collect();
            format!("\"{text}\"")
        }
        _ => ODD[dice.below(ODD.len())].to_owned(),
    }
}

/// Every place of a JSON value, each as a list of keys and positions.
fn places(value: &Value, here: &mut Vec<String>, found: &mut Vec<Vec<String>>) {
    let inner: Vec<(String, &Value)> = match value {
        Value::Object(keys) => keys
            .iter()
            .map(|(key, inner)| (key.clone(), inner))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(at, v)| (at.to_string(), v))
            .collect(),
        _ => Vec::new(),
    };
    for (step, inner) in inner {
        here.push(step);
        found.push(here.clone());
        places(inner, here, found);
        here.pop();
    }
}

/// The value at a place, to change or to take out.
fn at<'a>(value: &'a mut Value, place: &[String]) -> &'a mut Value {
    place.iter().fold(value, |value, step| match value {
        Value::Array(items) => &mut items[step.parse::<usize>().unwrap()],
        other => &mut other[step.as_str()],
    })
}

/// A valid answer with one thing about it changed: a value replaced by an
/// odd one, a key or an item taken out, or a key added that may be there
/// already.
fn changed(valid: &str, dice: &mut Dice) -> String {
    let mut answer: Value = serde_json::from_str(valid).unwrap();
    let mut found = Vec::new();
    places(&answer, &mut Vec::new(), &mut found);
    let place = &found[dice.below(found.len())];
    let (last, parents) = place.split_last().unwrap();
    match dice.below(5) {
        0 => {
            match at(&mut answer, parents) {
                Value::Array(items) => drop(items.remove(last.parse().unwrap())),
                other => drop(other.as_object_mut().unwrap().remove(last)),
            }
            answer.to_string()
        }
        1 => {
            let keys = ["ok", "interval", "skip", "error", "now", "field", "new", ""];
            let added = format!(",\"{}\":{}}}", keys[dice.below(keys.len())], odd(dice));
            let whole = answer.to_string();
            whole[..whole.len() - 1].to_owned() + &added
        }
        _ => {
            *at(&mut answer, place) = Value::from("\u{1}");
            answer.to_string().replace("\"\\u0001\"", &odd(dice))
        }
    }
}

/// A valid answer as bytes with a piece cut off, changed, added or doubled.
fn broken(valid: &str, dice: &mut Dice) -> Vec<u8> {
    let mut bytes = valid.as_bytes().to_vec();
    let place = dice.below(bytes.len());
    match dice.below(4) {
        0 => bytes.truncate(place),
        1 => bytes[place] = dice.roll() as u8,
        2 => bytes.insert(place, dice.roll() as u8),
        _ => bytes.extend_from_within(place..),
    }
    bytes
}

/// One made-up body, and the status that its kind of answer comes with.
fn body(dice: &mut Dice) -> (u16, Vec<u8>) {
    let (status, refused) = REFUSALS[dice.below(REFUSALS.len())];
    match dice.below(8) {
        0 | 1 => (200, changed(GOOD, dice).into_bytes()),
        2 | 3 => (status, changed(refused, dice).into_bytes()),
        4 => (200, broken(GOOD, dice)),
        5 => (status, broken(refused, dice)),
        6 => (status, odd(dice).into_bytes()),
        _ => (
            status,
            (0..dice.below(200)).map(|_| dice.roll() as u8).collect(),
        ),
    }
}

#[test]
fn no_body_makes_a_reader_panic() {
    let mut dice = Dice(0x00c0_ffee_0000_0001);
    let mut seen = HashSet::new();
    let (mut good, mut refused, mut not_understood) = (0, 0, 0);
    for case in 0..5000 {
        let (own_status, body) = body(&mut dice);
        let statuses = [
            own_status,
            200,
            REFUSALS[dice.below(REFUSALS.len())].0,
            dice.roll() as u16,
        ];
        let read =
            std::panic::catch_unwind(|| (standing(&body), statuses.map(|s| refusal(s, &body))));
        let shown = String::from_utf8_lossy(&body[..body.len().min(300)]).into_owned();
        let Ok((as_good, as_refusals)) = read else {
            panic!("case {case}: a reader panicked on {shown:?}");
        };

        match &as_good {
            Ok(read) => {
                assert!(
                    (60..=MAX_WHOLE).contains(&read.interval),
                    "case {case}: {shown}"
                );
                assert!(
                    read.skip.iter().all(|&id| id <= MAX_WHOLE),
                    "case {case}: {shown}"
                );
                assert!(read.skip.len() <= 64, "case {case}: {shown}");
                assert!(read.resend.len() <= 64, "case {case}: {shown}");
                assert!(read.builds_serial <= MAX_WHOLE, "case {case}: {shown}");
                // No version is below 0, so this holds for dotted versions only.
                assert!(
                    !version_below(&read.program_min, "0"),
                    "case {case}: {shown}"
                );
                assert!(
                    !version_below(&read.program_latest, "0"),
                    "case {case}: {shown}"
                );
                good += 1;
            }
            Err(_) => not_understood += 1,
        }
        for (status, as_refusal) in statuses.iter().zip(&as_refusals) {
            let Ok(read) = as_refusal else { continue };
            assert!(
                as_good.is_err(),
                "case {case}: both a good answer and a refusal: {shown}"
            );
            assert_eq!(read.status(), *status, "case {case}: {shown}");
            match read {
                Refusal::BadRequest { field } => {
                    let known = ["characters", "(another field)"];
                    assert!(known.contains(field), "case {case}: {shown}");
                }
                Refusal::Clock { now } => assert!(*now <= MAX_WHOLE, "case {case}: {shown}"),
                Refusal::SlowDown { retry_after } => assert!(*retry_after <= MAX_WHOLE),
                _ => {}
            }
        }
        refused += usize::from(as_refusals.iter().any(|read| read.is_ok()));
        seen.insert(body);
    }

    // The bodies were not all alike, and each of the three outcomes happened often.
    assert_eq!(good + not_understood, 5000);
    assert!(seen.len() > 2500, "only {} different bodies", seen.len());
    assert!(good > 100, "only {good} bodies were read as a good answer");
    assert!(
        refused > 100,
        "only {refused} bodies were read as a refusal"
    );
    assert!(
        not_understood > 1000,
        "only {not_understood} bodies were not understood"
    );
}

#[test]
fn the_unchanged_answers_are_read() {
    assert!(standing(GOOD.as_bytes()).is_ok());
    for (status, body) in REFUSALS {
        assert!(refusal(status, body.as_bytes()).is_ok(), "{status} {body}");
    }
}
