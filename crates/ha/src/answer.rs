//! Reading the answer to a message.
//!
//! Home Assistant answers a key that it does not know with status 200 and an empty body, as
//! it answers every webhook. So a 200 alone means nothing: only the body in which the
//! integration says that it took the message is a success.

use serde_json::Value;

use crate::target::SHORTEST_KEY;

/// How many characters of a refusal's reason are kept.
const LONGEST_REASON: usize = 80;

/// The words of the format that are as long as a key: its largest number and the longest id
/// of a widget. The integration names them in its reasons, and they are no secret.
const LONG_WORDS_OF_THE_FORMAT: [&str; 2] = ["9007199254740991", "characters_online"];

/// What an answer to a message means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The integration took the message: status 200 with a body that is a JSON object
    /// holding `"ok": true`, `"integration": "cco"` and `"format": 1`.
    Taken,
    /// Something answered that all went well, but not as the integration does: a 200 with
    /// any other body, or another status from 200 to 299. The address may belong to
    /// something else, or the key is wrong.
    SomethingElseAnswered,
    /// The integration refused the message: status 400. This holds the reason it gave, cut
    /// and cleaned so that it can be shown as it is (see [`verdict`]). It is empty when no
    /// reason came with the refusal.
    Refused(String),
    /// A fault on the other side: status 500 to 599.
    Fault,
    /// Any other status code, as it came.
    Other(u16),
}

/// Reads the status code and the body of an answer. Any body is read: one that is no JSON
/// is no success and gives no reason, and is never an error.
///
/// The reason of a refusal is the `"error"` text of the body. Of it are kept: letters from a
/// to z in either case, digits, spaces and the four signs `-_.:`. Everything else is left
/// out, so a reason can be printed to a console as it is. Then every word that is long
/// enough to be a key is left out too, except the two such words that the format itself has, because whatever answers could repeat the address it
/// was asked at, and that address holds the key. What is left is cut after 80 characters.
pub fn verdict(status: u16, body: &[u8]) -> Verdict {
    let answer = || serde_json::from_slice::<Value>(body).ok();
    match status {
        200 if answer().is_some_and(|answer| says_taken(&answer)) => Verdict::Taken,
        200..=299 => Verdict::SomethingElseAnswered,
        400 => {
            let answer = answer();
            let reason = answer.as_ref().and_then(|answer| answer.get("error"));
            Verdict::Refused(
                reason
                    .and_then(Value::as_str)
                    .map(shown)
                    .unwrap_or_default(),
            )
        }
        500..=599 => Verdict::Fault,
        other => Verdict::Other(other),
    }
}

/// Whether an answer holds the three values with which the integration says that it took a
/// message. An answer that is no JSON object holds none of them.
fn says_taken(answer: &Value) -> bool {
    answer.get("ok") == Some(&Value::Bool(true))
        && answer.get("integration").and_then(Value::as_str) == Some("cco")
        && answer.get("format").and_then(Value::as_u64) == Some(1)
}

/// A reason as it can be shown.
///
/// A sign that is left out does not end a word: a key with such signs put into it is still
/// one word, and is left out whole. Several blanks in a row become one, and there is none at
/// either end.
fn shown(reason: &str) -> String {
    let plain = reason
        .chars()
        .filter(|sign| sign.is_ascii_alphanumeric() || " -_.:".contains(*sign));
    let mut kept = String::new();
    let mut word = String::new();
    // The blank at the end closes the last word.
    for sign in plain.chain([' ']) {
        if sign.is_ascii_alphanumeric() || sign == '-' || sign == '_' {
            word.push(sign);
            continue;
        }
        if word.len() < SHORTEST_KEY || LONG_WORDS_OF_THE_FORMAT.contains(&word.as_str()) {
            kept.push_str(&word);
        }
        word.clear();
        if sign != ' ' || !(kept.is_empty() || kept.ends_with(' ')) {
            kept.push(sign);
        }
    }
    let cut: String = kept.chars().take(LONGEST_REASON).collect();
    cut.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::{verdict, Verdict};
    use crate::arbitrary::Source;

    /// The body with which the integration says that it took a message.
    const TAKEN: &[u8] = br#"{"ok": true, "integration": "cco", "format": 1}"#;

    /// A made-up key of 32 characters, put together when a test runs.
    fn secret() -> String {
        "Zq7-xK_2".repeat(4)
    }

    /// The text of a refusal whose body gives this error.
    fn refusal_for(error: &Value) -> String {
        let body = json!({"ok": false, "error": error}).to_string();
        match verdict(400, body.as_bytes()) {
            Verdict::Refused(text) => text,
            other => panic!("not refused but {other:?}"),
        }
    }

    /// Whether a text of a refusal can be shown as it is: short, of plain signs only, with
    /// no blank at either end, no two blanks in a row, and no word that could be a key.
    fn can_be_shown(text: &str) -> bool {
        let plain = |c: char| c.is_ascii_alphanumeric() || " -_.:".contains(c);
        let long_word = text
            .split([' ', '.', ':'])
            .any(|word| word.chars().count() >= 16);
        text.chars().count() <= 80
            && text.chars().all(plain)
            && text.trim() == text
            && !text.contains("  ")
            && !long_word
    }

    #[test]
    fn the_exact_answer_is_taken() {
        assert_eq!(verdict(200, TAKEN), Verdict::Taken);
        assert_eq!(
            verdict(200, br#"{"ok":true,"integration":"cco","format":1}"#),
            Verdict::Taken
        );
    }

    /// The three parts may stand in any order, with other keys among them and with blanks
    /// around them.
    #[test]
    fn other_order_and_more_keys_are_taken() {
        let taken: &[&[u8]] = &[
            br#"{"format": 1, "integration": "cco", "ok": true}"#,
            br#"{"integration": "cco", "ok": true, "format": 1}"#,
            br#"{"ok": true, "integration": "cco", "format": 1, "version": "1.2.3"}"#,
            br#"{"in": {"ok": false}, "format": 1, "x": null, "ok": true, "integration": "cco"}"#,
            b" \r\n\t{\n  \"ok\" : true ,\n  \"integration\" : \"cco\" ,\n  \"format\" : 1\n}\n",
            br#"{"ok": true, "integration": "\u0063co", "format": 1}"#,
        ];

        for body in taken {
            assert_eq!(
                verdict(200, body),
                Verdict::Taken,
                "{}",
                String::from_utf8_lossy(body)
            );
        }
    }

    /// Home Assistant answers a wrong key with 200 and nothing else. So a 200 alone means
    /// nothing: each of the three parts must be there and right.
    #[test]
    fn a_200_that_is_not_the_answer() {
        let not_it: &[&[u8]] = &[
            b"",
            b" ",
            b"\n",
            b"OK",
            b"ok",
            b"true",
            b"null",
            b"1",
            b"\"ok\"",
            b"[]",
            b"{}",
            b"<!DOCTYPE html><html><body>Home Assistant</body></html>",
            b"<html><head><title>200 OK</title></head></html>",
            br#"{"ok": false, "integration": "cco", "format": 1}"#,
            br#"{"ok": "true", "integration": "cco", "format": 1}"#,
            br#"{"ok": 1, "integration": "cco", "format": 1}"#,
            br#"{"ok": null, "integration": "cco", "format": 1}"#,
            br#"{"ok": [true], "integration": "cco", "format": 1}"#,
            br#"{"integration": "cco", "format": 1}"#,
            br#"{"ok": true, "integration": "mqtt", "format": 1}"#,
            br#"{"ok": true, "integration": "CCO", "format": 1}"#,
            br#"{"ok": true, "integration": " cco", "format": 1}"#,
            br#"{"ok": true, "integration": "cco2", "format": 1}"#,
            br#"{"ok": true, "integration": "", "format": 1}"#,
            br#"{"ok": true, "integration": null, "format": 1}"#,
            br#"{"ok": true, "integration": ["cco"], "format": 1}"#,
            br#"{"ok": true, "format": 1}"#,
            br#"{"ok": true, "integration": "cco", "format": 2}"#,
            br#"{"ok": true, "integration": "cco", "format": 0}"#,
            br#"{"ok": true, "integration": "cco", "format": "1"}"#,
            br#"{"ok": true, "integration": "cco", "format": 1.0}"#,
            br#"{"ok": true, "integration": "cco", "format": 1.5}"#,
            br#"{"ok": true, "integration": "cco", "format": -1}"#,
            br#"{"ok": true, "integration": "cco", "format": true}"#,
            br#"{"ok": true, "integration": "cco", "format": null}"#,
            br#"{"ok": true, "integration": "cco", "format": [1]}"#,
            br#"{"ok": true, "integration": "cco"}"#,
            br#"{"Ok": true, "Integration": "cco", "Format": 1}"#,
            br#"[{"ok": true, "integration": "cco", "format": 1}]"#,
            br#"{"result": {"ok": true, "integration": "cco", "format": 1}}"#,
            br#""{\"ok\": true, \"integration\": \"cco\", \"format\": 1}""#,
            br#"{"ok": true, "integration": "cco", "format": 1}{"ok": true}"#,
            br#"{"ok": true, "integration": "cco", "format": 1} and more"#,
            br#"{"ok": true, "integration": "cco", "format": 1"#,
        ];

        for body in not_it {
            assert_eq!(
                verdict(200, body),
                Verdict::SomethingElseAnswered,
                "{}",
                String::from_utf8_lossy(body)
            );
        }
        assert_eq!(
            verdict(
                200,
                b"\xef\xbb\xbf{\"ok\": true, \"integration\": \"cco\", \"format\": 1}"
            ),
            Verdict::SomethingElseAnswered
        );
        assert_eq!(
            verdict(200, b"\xff\xfe{\x00\"\x00o\x00k\x00\"\x00"),
            Verdict::SomethingElseAnswered
        );
    }

    /// Only 200 is a success. Every other status from 200 to 299 says that something else
    /// answered, whatever its body.
    #[test]
    fn every_other_2xx_is_something_else() {
        let bodies: [&[u8]; 3] = [TAKEN, b"", b"<html></html>"];
        for status in 201..=299 {
            for body in bodies {
                assert_eq!(
                    verdict(status, body),
                    Verdict::SomethingElseAnswered,
                    "{status}"
                );
            }
        }
        assert_eq!(verdict(204, b""), Verdict::SomethingElseAnswered);
    }

    /// 400 is a refusal, and the reason that the integration gives is kept.
    #[test]
    fn a_400_is_a_refusal_with_its_reason() {
        let body = br#"{"ok": false, "error": "format is not 1"}"#;
        assert_eq!(
            verdict(400, body),
            Verdict::Refused("format is not 1".to_string())
        );

        let reasons = [
            ("the message is not JSON", "the message is not JSON"),
            ("characters has a name twice", "characters has a name twice"),
            (
                "the message is too large (more than 65536 bytes)",
                "the message is too large more than 65536 bytes",
            ),
            (
                "widgets[3].id is not 1 to 40 of a-z, 0-9 and _",
                "widgets3.id is not 1 to 40 of a-z 0-9 and _",
            ),
            (
                "characters[12].online is not true or false",
                "characters12.online is not true or false",
            ),
            ("Running: no", "Running: no"),
        ];
        for (error, shown) in reasons {
            assert_eq!(refusal_for(&json!(error)), shown);
        }
    }

    /// It is a refusal also when no reason comes with it.
    #[test]
    fn a_400_without_a_reason_is_a_refusal() {
        let no_reason: &[&[u8]] = &[
            b"",
            b"Bad Request",
            b"<html><body><h1>400 Bad Request</h1></body></html>",
            b"null",
            b"[]",
            b"\"format is not 1\"",
            br#"{}"#,
            br#"{"ok": false}"#,
            br#"{"ok": false, "error": null}"#,
            br#"{"ok": false, "error": 400}"#,
            br#"{"ok": false, "error": ["format is not 1"]}"#,
            br#"{"ok": false, "error": {"text": "format is not 1"}}"#,
            br#"{"ok": false, "Error": "format is not 1"}"#,
            br#"[{"ok": false, "error": "format is not 1"}]"#,
        ];

        for body in no_reason {
            assert_eq!(
                verdict(400, body),
                Verdict::Refused(String::new()),
                "{}",
                String::from_utf8_lossy(body)
            );
        }
        // The answer that says "taken" does not make a 400 a success.
        assert_eq!(verdict(400, TAKEN), Verdict::Refused(String::new()));
    }

    /// A reason is cut to 80 characters.
    #[test]
    fn a_long_reason_is_cut_to_80_characters() {
        let long = "format is not 1 ".repeat(625);
        assert_eq!(long.chars().count(), 10_000);

        let shown = refusal_for(&json!(long));

        assert_eq!(shown, "format is not 1 ".repeat(5).trim_end());
        assert_eq!(shown.chars().count(), 79);

        let exactly = "ab ".repeat(26) + "cd";
        assert_eq!(exactly.chars().count(), 80);
        assert_eq!(refusal_for(&json!(exactly)), exactly);
        let one_more = "ab ".repeat(26) + "cde";
        assert_eq!(refusal_for(&json!(one_more)), exactly);

        let dots = ".".repeat(10_000);
        assert_eq!(refusal_for(&json!(dots)), ".".repeat(80));
    }

    /// Only letters and digits of ASCII, spaces and the four signs `-_.:` are kept, so that
    /// the reason can be shown in a console: no control character, nothing that steers how
    /// text is laid out, and no letter that looks like another.
    #[test]
    fn a_reason_is_cleaned_to_plain_signs() {
        let reasons = [
            ("a\u{0}b\u{7}c\u{8}d\u{1b}[2Je\u{7f}f", "abcd2Jef"),
            (
                "line one\nline two\r\nline three\ttab",
                "line oneline twoline threetab",
            ),
            ("it is \"quoted\" and 'quoted'", "it is quoted and quoted"),
            ("<b>bold</b> & <i>more</i>", "bboldb imorei"),
            (
                "100% {sure} [really] (yes) #1 @home",
                "100 sure really yes 1 home",
            ),
            ("a/b\\c|d", "abcd"),
            (
                "gr\u{fc}n, \u{433}\u{440}\u{435}\u{435}n, green",
                "grn n green",
            ),
            ("\u{202e}txet desrever\u{202c}", "txet desrever"),
            ("zero\u{200b}width\u{feff}", "zerowidth"),
            ("wide\u{3000}blank\u{a0}here", "wideblankhere"),
            ("full\u{ff41}width \u{ff11}", "fullwidth"),
            ("\u{1f600} smile", "smile"),
            ("keeps - _ . : these", "keeps - _ . : these"),
            ("a: b.c-d_e", "a: b.c-d_e"),
        ];

        for (error, shown) in reasons {
            assert_eq!(refusal_for(&json!(error)), shown, "{error:?}");
        }
    }

    /// Blanks at the ends are cut off, and several in a row become one.
    #[test]
    fn a_reason_is_tidy() {
        let reasons = [
            ("  format is not 1  ", "format is not 1"),
            ("format    is   not  1", "format is not 1"),
            ("format \u{0} is \n not 1", "format is not 1"),
            ("   ", ""),
            ("", ""),
            ("\u{0}\u{1}\u{2}", ""),
            ("!!! ??? !!!", ""),
            (" . ", "."),
        ];

        for (error, shown) in reasons {
            assert_eq!(refusal_for(&json!(error)), shown, "{error:?}");
        }
        let blanks = " ".repeat(10_000) + "format is not 1";
        assert_eq!(refusal_for(&json!(blanks)), "format is not 1");
    }

    /// A server could repeat the key in its answer, and a key is made of signs that are all
    /// kept. So a word that is long enough to be a key is left out of the reason: whole,
    /// before the reason is cut, and also when other signs stand inside it.
    #[test]
    fn a_reason_never_holds_a_key() {
        let secret = secret();
        let longest: String = "Zq7-xK_2".repeat(16);
        let shortest = &secret[..16];
        let pieces = [&secret[..8], &secret[8..16], &secret[16..24], &secret[24..]];
        let spaced = "x ".repeat(35);
        let reasons = [
            (format!("no handler for {secret}"), "no handler for"),
            (
                format!("no handler for /api/webhook/{secret}"),
                "no handler for",
            ),
            (format!("{secret} is not known"), "is not known"),
            (format!("key {secret}, twice: {secret}!"), "key twice:"),
            (format!("key {shortest} here"), "key here"),
            (format!("key {longest} here"), "key here"),
            (format!("{spaced}{secret}"), spaced.trim_end()),
            (format!("{}{secret}", "x".repeat(70)), ""),
            (format!("key \"{secret}\""), "key"),
            (format!("key={secret};"), ""),
            (format!("key: {}", pieces.join("/")), "key:"),
            (format!("key: {}", pieces.join("\u{200b}")), "key:"),
            (format!("key: {}", pieces.join("\n")), "key:"),
            (secret.clone(), ""),
        ];

        for (error, shown) in reasons {
            let text = refusal_for(&json!(error));
            assert_eq!(text, shown, "{error:?}");
            let printed = format!(
                "{:?}",
                verdict(400, json!({"error": error}).to_string().as_bytes())
            );
            assert!(!printed.contains(&secret[..8]), "{printed}");
            assert!(!printed.contains(&secret[20..28]), "{printed}");
        }

        // A word of 15 such signs is too short to be a key, and it stays. One of 16 goes.
        assert_eq!(
            refusal_for(&json!("abcde-fghi_1234 stays")),
            "abcde-fghi_1234 stays"
        );
        assert_eq!(refusal_for(&json!("abcde-fghi_12345 goes")), "goes");
        // The two long words of the format stay. What only looks like them goes.
        assert_eq!(
            refusal_for(&json!(
                "silver is not a whole number from 0 to 9007199254740991"
            )),
            "silver is not a whole number from 0 to 9007199254740991"
        );
        assert_eq!(
            refusal_for(&json!("characters_online: not known")),
            "characters_online: not known"
        );
        for near in [
            "9007199254740992",
            "x9007199254740991",
            "characters_online-",
        ] {
            assert_eq!(refusal_for(&json!(format!("{near} goes"))), "goes");
        }
    }

    /// 500 to 599 are a fault on the other side, whatever the body.
    #[test]
    fn a_5xx_is_a_fault() {
        let bodies: [&[u8]; 4] = [
            TAKEN,
            b"",
            br#"{"ok": false, "error": "a fault of the integration (KeyError)"}"#,
            b"<html>Bad Gateway</html>",
        ];
        for status in 500..=599 {
            for body in bodies {
                assert_eq!(verdict(status, body), Verdict::Fault, "{status}");
            }
        }
    }

    /// Every other status is given as it is: a redirect, a refusal of another kind, or a
    /// number that is no status at all.
    #[test]
    fn any_other_status_is_given_as_it_is() {
        let others = [
            0, 1, 99, 100, 101, 199, 300, 301, 302, 304, 307, 308, 399, 401, 403, 404, 405, 413,
            429, 499, 600, 601, 999, 1000, 9999, 65535,
        ];

        let bodies: [&[u8]; 3] = [TAKEN, b"", br#"{"ok": false, "error": "made up"}"#];
        for status in others {
            for body in bodies {
                assert_eq!(verdict(status, body), Verdict::Other(status), "{status}");
            }
        }
    }

    /// Every status there can be has a verdict, and only 200 can be a success.
    #[test]
    fn every_status_has_a_verdict() {
        for status in 0..=u16::MAX {
            let expected = match status {
                200 => Verdict::Taken,
                201..=299 => Verdict::SomethingElseAnswered,
                400 => Verdict::Refused(String::new()),
                500..=599 => Verdict::Fault,
                other => Verdict::Other(other),
            };
            assert_eq!(verdict(status, TAKEN), expected, "{status}");

            let without_a_body = match status {
                200 => Verdict::SomethingElseAnswered,
                _ => expected,
            };
            assert_eq!(verdict(status, b""), without_a_body, "{status}");
        }
    }

    /// Whether a body is the answer that says "taken", found out in another way than the
    /// code under test does it.
    fn says_taken(body: &[u8]) -> bool {
        let Ok(answer) = serde_json::from_slice::<Value>(body) else {
            return false;
        };
        answer.is_object()
            && answer["ok"] == json!(true)
            && answer["integration"] == json!("cco")
            && answer["format"] == json!(1)
    }

    /// 5,000 made-up bodies: none makes anything fail, and none is taken for a success
    /// unless it holds the three right values.
    #[test]
    fn made_up_bodies_never_pass_for_taken() {
        let mut source = Source::new(2026);
        let mut taken = 0;

        for round in 0..5_000 {
            let body = source.body();
            let right = says_taken(&body);
            taken += usize::from(right);

            let expected = if right {
                Verdict::Taken
            } else {
                Verdict::SomethingElseAnswered
            };
            assert_eq!(verdict(200, &body), expected, "round {round}");

            let any_status = source.below(700) as u16;
            for status in [201, 204, 301, 400, 404, 500, any_status] {
                let read = verdict(status, &body);
                assert_eq!(
                    read == Verdict::Taken,
                    status == 200 && right,
                    "round {round}, status {status}"
                );
                if let Verdict::Refused(text) = &read {
                    assert!(can_be_shown(text), "round {round}: {text:?}");
                }
            }
        }
        assert!(taken > 1_000, "{taken}");
    }

    /// 5,000 made-up reasons: what is kept of each can be shown.
    #[test]
    fn made_up_reasons_can_always_be_shown() {
        let mut source = Source::new(400);
        let mut with_text = 0;

        for round in 0..5_000 {
            let error = match source.below(4) {
                0 => source.value(2),
                1 => json!(source.text(2_000)),
                _ => json!(source.text(100)),
            };
            let body = json!({"ok": false, "error": error}).to_string();

            match verdict(400, body.as_bytes()) {
                Verdict::Refused(text) => {
                    assert!(can_be_shown(&text), "round {round}: {text:?}");
                    with_text += usize::from(!text.is_empty());
                }
                other => panic!("round {round}: not refused but {other:?}"),
            }
        }
        assert!(with_text > 2_500, "{with_text}");
    }

    #[test]
    fn the_check_of_a_reason_can_fail() {
        assert!(can_be_shown("format is not 1"));
        assert!(can_be_shown(""));
        assert!(can_be_shown(&"ab ".repeat(26)[..77]));
        assert!(!can_be_shown(&"ab ".repeat(27)));
        assert!(!can_be_shown(" format"));
        assert!(!can_be_shown("format "));
        assert!(!can_be_shown("format  is"));
        assert!(!can_be_shown("format\nis"));
        assert!(!can_be_shown("form\u{e4}t"));
        assert!(!can_be_shown("format (is)"));
        assert!(!can_be_shown("abcde-fghi_12345"));
        assert!(can_be_shown("abcde-fghi_1234"));
    }
}
