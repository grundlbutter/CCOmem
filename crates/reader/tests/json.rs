//! Writing JSON: every kind of value, and text that takes care.

use ccomem_reader::json::{error, ErrorWord, Json};

/// A text as the writer writes it.
fn written(text: &str) -> String {
    Json::Text(text.to_string()).to_string()
}

/// Reads one JSON text back, by the rules of JSON and with nothing let pass. It is a
/// check on the writer, and so it is test code: the reader itself reads no JSON.
fn read_back(json: &str) -> String {
    let inner = json
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or_else(|| panic!("no quotes around {json:?}"));
    let mut text = String::new();
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        match character {
            '"' => panic!("a bare quote inside {json:?}"),
            '\\' => text.push(
                match characters.next().expect("something after a backslash") {
                    '"' => '"',
                    '\\' => '\\',
                    '/' => '/',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' => {
                        let digits: String = characters.by_ref().take(4).collect();
                        assert_eq!(digits.len(), 4, "a short escape in {json:?}");
                        assert!(digits.chars().all(|digit| digit.is_ascii_hexdigit()));
                        let number = u32::from_str_radix(&digits, 16).unwrap();
                        char::from_u32(number).expect("half of a pair is not a character")
                    }
                    other => panic!("\\{other} is no escape of JSON"),
                },
            ),
            control if control < ' ' => panic!("a bare control character in {json:?}"),
            other => text.push(other),
        }
    }
    text
}

#[test]
fn the_fixed_values() {
    assert_eq!(Json::Null.to_string(), "null");
    assert_eq!(Json::Bool(true).to_string(), "true");
    assert_eq!(Json::Bool(false).to_string(), "false");
}

#[test]
fn whole_numbers() {
    assert_eq!(Json::Number(0).to_string(), "0");
    assert_eq!(Json::Number(1).to_string(), "1");
    assert_eq!(Json::Number(1_000_001).to_string(), "1000001");
    assert_eq!(
        Json::Number(140_698_833_649_664).to_string(),
        "140698833649664"
    );
    assert_eq!(Json::Number(u64::MAX).to_string(), "18446744073709551615");
}

#[test]
fn awkward_texts() {
    // What goes in, and what must come out, quotes included.
    let table: &[(&str, &str)] = &[
        ("", r#""""#),
        ("Alpha", r#""Alpha""#),
        (" ", r#"" ""#),
        // Quotes and backslashes.
        ("\"", r#""\"""#),
        ("say \"hi\"", r#""say \"hi\"""#),
        ("\\", r#""\\""#),
        ("a\\b", r#""a\\b""#),
        ("\\\\", r#""\\\\""#),
        ("\\\"", r#""\\\"""#),
        ("\"\\", r#""\"\\""#),
        // Text that looks like an escape already, or like JSON.
        ("\\n", r#""\\n""#),
        ("\\u0041", r#""\\u0041""#),
        ("{\"ok\": true}", r#""{\"ok\": true}""#),
        ("null", r#""null""#),
        // Control characters: the five that JSON has a short form for, and others.
        ("\n", r#""\n""#),
        ("\r", r#""\r""#),
        ("\t", r#""\t""#),
        ("\u{8}", r#""\b""#),
        ("\u{c}", r#""\f""#),
        ("\0", r#""\u0000""#),
        ("\u{1}", r#""\u0001""#),
        ("\u{b}", r#""\u000b""#),
        ("\u{1b}[0m", r#""\u001b[0m""#),
        ("\u{1f}", r#""\u001f""#),
        ("a\0b", r#""a\u0000b""#),
        ("line one\r\nline two\n", r#""line one\r\nline two\n""#),
        // What JSON lets through as it is.
        ("/", r#""/""#),
        ("</script>", r#""</script>""#),
        ("\u{7f}", "\"\u{7f}\""),
        ("'", r#""'""#),
        // Outside ASCII: kept as UTF-8, never written as an escape.
        ("\u{e9}", "\"\u{e9}\""),
        ("Bravo \u{fc}ber", "\"Bravo \u{fc}ber\""),
        ("\u{80}\u{9f}", "\"\u{80}\u{9f}\""),
        ("\u{4e2d}\u{6587}", "\"\u{4e2d}\u{6587}\""),
        ("\u{1f600}", "\"\u{1f600}\""),
        ("\u{2028}\u{2029}", "\"\u{2028}\u{2029}\""),
        ("\u{feff}", "\"\u{feff}\""),
        ("\u{fffd}", "\"\u{fffd}\""),
        ("\u{10ffff}", "\"\u{10ffff}\""),
        ("\u{e9}\"\\\n\u{1f600}", "\"\u{e9}\\\"\\\\\\n\u{1f600}\""),
    ];
    for (text, expected) in table {
        assert_eq!(written(text), *expected, "{text:?}");
        assert_eq!(read_back(&written(text)), *text, "{text:?}");
    }
}

#[test]
fn every_control_character_is_escaped() {
    for code in 0..0x20u32 {
        let character = char::from_u32(code).unwrap();
        let expected = match character {
            '\u{8}' => r"\b".to_string(),
            '\t' => r"\t".to_string(),
            '\n' => r"\n".to_string(),
            '\u{c}' => r"\f".to_string(),
            '\r' => r"\r".to_string(),
            _ => format!("\\u{code:04x}"),
        };
        let text = format!("a{character}b");
        assert_eq!(written(&text), format!("\"a{expected}b\""), "{code}");
        assert_eq!(read_back(&written(&text)), text, "{code}");
    }
}

#[test]
fn a_long_text() {
    let text = "Charlie \"\\\n\u{e9} ".repeat(4000);
    let json = written(&text);
    assert_eq!(read_back(&json), text);
    // Three of the characters grow by one byte each.
    assert_eq!(json.len(), text.len() + 2 + 3 * 4000);
}

#[test]
fn arbitrary_texts_come_back_unchanged() {
    let alphabet: Vec<char> = "\"\\/bfnrtu0123456789abcdefAB {}[]:,'\0\u{1}\u{8}\t\n\u{b}\u{c}\r\u{1b}\u{1f}\u{7f}\u{80}\u{e9}\u{4e2d}\u{2028}\u{feff}\u{fffd}\u{1f600}\u{10ffff}"
        .chars()
        .collect();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..5000 {
        let len = (next() % 40) as usize;
        let text: String = (0..len)
            .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
            .collect();
        let json = written(&text);
        assert_eq!(read_back(&json), text, "{text:?}");
        // What is written is one line of JSON.
        assert!(!json.contains(['\n', '\r']));
    }
}

#[test]
fn arrays() {
    assert_eq!(Json::Array(Vec::new()).to_string(), "[]");
    assert_eq!(Json::Array(vec![Json::Number(1)]).to_string(), "[1]");
    let three = Json::Array(vec![Json::Number(1), Json::Null, Json::from("a, b")]);
    assert_eq!(three.to_string(), r#"[1, null, "a, b"]"#);
    let nested = Json::Array(vec![
        Json::Array(Vec::new()),
        Json::Array(vec![Json::Array(vec![Json::Bool(false)])]),
        Json::Object(Vec::new()),
    ]);
    assert_eq!(nested.to_string(), "[[], [[false]], {}]");
}

#[test]
fn objects() {
    assert_eq!(Json::Object(Vec::new()).to_string(), "{}");
    assert_eq!(
        Json::object([("ok", Json::Bool(true))]).to_string(),
        r#"{"ok": true}"#
    );
    // Members stay in the order they were given in.
    let ordered = Json::object([
        ("zulu", Json::Number(1)),
        ("alpha", Json::Number(2)),
        ("mike", Json::Number(3)),
    ]);
    assert_eq!(ordered.to_string(), r#"{"zulu": 1, "alpha": 2, "mike": 3}"#);
    // A name is text like any other.
    let awkward = Json::object([
        ("a\"b", Json::Number(1)),
        ("c\\d", Json::Number(2)),
        ("e\nf", Json::Number(3)),
        ("\u{e9}", Json::Number(4)),
        ("", Json::Number(5)),
    ]);
    assert_eq!(
        awkward.to_string(),
        "{\"a\\\"b\": 1, \"c\\\\d\": 2, \"e\\nf\": 3, \"\u{e9}\": 4, \"\": 5}"
    );
    // Names may be made at run time.
    let made = Json::object([(format!("warehouse:{}", 1002), Json::Null)]);
    assert_eq!(made.to_string(), r#"{"warehouse:1002": null}"#);
    assert_eq!(
        Json::object([("ok", Json::Bool(true))]),
        Json::Object(vec![("ok".to_string(), Json::Bool(true))])
    );
}

#[test]
fn values_are_made_from_plain_ones() {
    assert_eq!(Json::from(true), Json::Bool(true));
    assert_eq!(Json::from(false), Json::Bool(false));
    assert_eq!(Json::from(7_u32), Json::Number(7));
    assert_eq!(Json::from(u32::MAX), Json::Number(4_294_967_295));
    assert_eq!(Json::from(7_u64), Json::Number(7));
    assert_eq!(Json::from("Alpha"), Json::Text("Alpha".to_string()));
    assert_eq!(
        Json::from("Alpha".to_string()),
        Json::Text("Alpha".to_string())
    );
    // Nothing is null.
    assert_eq!(Json::from(None::<u32>), Json::Null);
    assert_eq!(Json::from(Some(1_000_001_u32)), Json::Number(1_000_001));
    assert_eq!(Json::from(None::<&str>), Json::Null);
    assert_eq!(Json::from(Some("one")), Json::Text("one".to_string()));
}

#[test]
fn the_answers_of_the_document() {
    // Written with the spaces that docs/LOCAL-API.md prints them with.
    let info = Json::object([
        ("ok", Json::from(true)),
        ("api", Json::from(1_u32)),
        ("program", Json::from("0.1.0")),
        ("builds", Json::object([("serial", Json::from(7_u32))])),
        ("raw", Json::from(false)),
        ("rev", Json::from(12_u64)),
    ]);
    assert_eq!(
        info.to_string(),
        r#"{"ok": true, "api": 1, "program": "0.1.0", "builds": {"serial": 7}, "raw": false, "rev": 12}"#
    );
    let client = |pid: u32, build: Option<&str>, character: Option<u32>| {
        Json::object([
            ("pid", Json::from(pid)),
            ("build", Json::from(build)),
            ("known", Json::from(build.is_some())),
            ("character", Json::from(character)),
        ])
    };
    let clients = Json::object([
        ("ok", Json::from(true)),
        (
            "clients",
            Json::Array(vec![
                client(1234, Some("one"), Some(1_000_001)),
                client(5678, None, None),
            ]),
        ),
    ]);
    assert_eq!(
        clients.to_string(),
        concat!(
            r#"{"ok": true, "clients": ["#,
            r#"{"pid": 1234, "build": "one", "known": true, "character": 1000001}, "#,
            r#"{"pid": 5678, "build": null, "known": false, "character": null}]}"#
        )
    );
    let region = |numbers: [u64; 4]| Json::Array(numbers.map(Json::Number).to_vec());
    let regions = Json::object([
        ("ok", Json::from(true)),
        (
            "regions",
            Json::Array(vec![
                region([140_698_833_649_664, 4096, 4, 131_072]),
                region([140_698_833_653_760, 8192, 2, 16_777_216]),
            ]),
        ),
    ]);
    assert_eq!(
        regions.to_string(),
        concat!(
            r#"{"ok": true, "regions": [[140698833649664, 4096, 4, 131072], "#,
            r#"[140698833653760, 8192, 2, 16777216]]}"#
        )
    );
}

#[test]
fn the_seven_words_of_an_error() {
    let words = [
        (ErrorWord::BadRequest, "bad-request"),
        (ErrorWord::UnknownOp, "unknown-op"),
        (ErrorWord::NotAllowed, "not-allowed"),
        (ErrorWord::Gone, "gone"),
        (ErrorWord::Unreadable, "unreadable"),
        (ErrorWord::TooLarge, "too-large"),
        (ErrorWord::Busy, "busy"),
    ];
    for (word, text) in words {
        assert_eq!(word.as_str(), text);
        assert_eq!(
            error(word, "plain words").to_string(),
            format!(r#"{{"ok": false, "err": "{text}", "msg": "plain words"}}"#)
        );
    }
}

#[test]
fn an_error_is_this_object() {
    assert_eq!(
        error(ErrorWord::Gone, "the game client is no longer there"),
        Json::Object(vec![
            ("ok".to_string(), Json::Bool(false)),
            ("err".to_string(), Json::Text("gone".to_string())),
            (
                "msg".to_string(),
                Json::Text("the game client is no longer there".to_string())
            ),
        ])
    );
    // Its words are text like any other.
    assert_eq!(
        error(ErrorWord::Unreadable, "a \"word\"\n").to_string(),
        r#"{"ok": false, "err": "unreadable", "msg": "a \"word\"\n"}"#
    );
}

#[test]
fn a_written_value_goes_in_as_it_is() {
    let list = Json::Written("[{\"uid\": 1001}]".to_string());
    let whole = Json::object([("characters", list)]);
    assert_eq!(whole.to_string(), "{\"characters\": [{\"uid\": 1001}]}");
}
