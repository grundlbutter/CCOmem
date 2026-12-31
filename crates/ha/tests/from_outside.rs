//! The crate as another crate uses it: through what it makes public, and nothing else.

use ccomem_ha::{
    build, content_key, pasted, test_message, verdict, webhook, BadAddress, BadKey, ContentKey,
    HaAddress, HaKey, Target, Verdict,
};
use ccomem_ports::testkit::FakeWeb;
use ccomem_ports::{Web, WebFailure};
use serde_json::{json, Value};

/// A made-up time.
const NOW: u64 = 1_767_225_660;

/// What the integration answers when it took a message.
const TAKEN: &[u8] = br#"{"ok": true, "integration": "cco", "format": 1}"#;

/// A made-up key of 64 characters, as long as the ones the integration makes. It is put
/// together when a test runs, so it is written out nowhere.
fn secret() -> String {
    "0a1b2c3d".repeat(8)
}

/// A made-up book with two characters, of which Alpha is in the game now.
fn book(silver_of_alpha: u64) -> Value {
    json!({
        "ok": true,
        "rev": 4,
        "builds": {"serial": 3},
        "online": [1001],
        "characters": [
            {
                "uid": 1001,
                "name": "Alpha",
                "level": 130,
                "seen": NOW,
                "sections": {"silver": {"ts": NOW, "amount": silver_of_alpha}},
            },
            {
                "uid": 1002,
                "name": "Bravo",
                "level": 77,
                "seen": NOW - 3600,
                "sections": {"silver": {"ts": NOW - 3600, "amount": 250}},
            },
        ],
    })
}

/// Sends a message as a program would: to the address that the target gives out, through
/// something that can send.
fn send(web: &dyn Web, target: &Target, message: &[u8]) -> Result<Verdict, WebFailure> {
    let (status, body) = web.post_json(target.expose(), message, 10_000)?;
    Ok(verdict(status, &body))
}

/// Setting up: a person pastes the webhook address, the test message goes there, and only
/// the answer of the integration counts as a success.
#[test]
fn a_pasted_address_and_the_test_message() {
    let secret = secret();
    // As it may be copied: with blanks around it, a slash at its end and capital letters.
    let typed = format!(
        " {}/api/webhook/{secret}/ ",
        "http://homeassistant.local:8123".to_uppercase()
    );
    let (address, key) = pasted(&typed).expect("a whole webhook address");
    let target = webhook(&address, &key);
    let web = FakeWeb::new();
    web.answer(200, TAKEN);

    let answer = send(&web, &target, &test_message());

    assert_eq!(answer, Ok(Verdict::Taken));
    let calls = web.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].address,
        format!("http://homeassistant.local:8123/api/webhook/{secret}")
    );
    assert_eq!(calls[0].body, br#"{"format":1,"test":true}"#);
    assert_eq!(address.as_str(), "http://homeassistant.local:8123");
}

/// The same when the address and the key are typed one after the other.
#[test]
fn an_address_and_a_key_typed_apart() {
    let secret = secret();
    let address = HaAddress::parse("http://homeassistant.local:8123").expect("a good address");
    let key = HaKey::parse(&format!("{secret}\r\n")).expect("a good key");
    let web = FakeWeb::new();
    web.answer(200, TAKEN);

    let answer = send(&web, &webhook(&address, &key), &test_message());

    assert_eq!(answer, Ok(Verdict::Taken));
    assert_eq!(
        web.calls()[0].address,
        format!("http://homeassistant.local:8123/api/webhook/{secret}")
    );
}

/// Home Assistant answers a wrong key with 200 and an empty body. That is not a success.
#[test]
fn a_wrong_key_is_not_a_success() {
    let (address, key) = pasted(&format!(
        "http://homeassistant.local:8123/api/webhook/{}",
        secret()
    ))
    .expect("a whole webhook address");
    let target = webhook(&address, &key);
    let web = FakeWeb::new();
    web.answer(200, b"");
    web.answer(400, br#"{"ok": false, "error": "format is not 1"}"#);
    web.answer(502, b"<html>Bad Gateway</html>");
    web.answer(404, b"");
    web.fail(WebFailure::TimedOut);

    let message = test_message();

    assert_eq!(
        send(&web, &target, &message),
        Ok(Verdict::SomethingElseAnswered)
    );
    assert_eq!(
        send(&web, &target, &message),
        Ok(Verdict::Refused("format is not 1".to_string()))
    );
    assert_eq!(send(&web, &target, &message), Ok(Verdict::Fault));
    assert_eq!(send(&web, &target, &message), Ok(Verdict::Other(404)));
    assert_eq!(send(&web, &target, &message), Err(WebFailure::TimedOut));
}

/// While the program runs: a message says the same as the one before it as long as only
/// the time went on, and something else as soon as the book changed or the program closes.
#[test]
fn a_change_is_told_by_the_content_key() {
    let first = build(&book(1500), "0.1.0", NOW, true);
    let a_minute_later = build(&book(1500), "0.1.0", NOW + 60, true);
    let with_more_silver = build(&book(1501), "0.1.0", NOW + 120, true);
    let closing = build(&book(1501), "0.1.0", NOW + 180, false);

    // A sender keeps the key of what it sent last, to hold the next message against it.
    let sent = content_key(&first);
    let last_sent: ContentKey = sent.clone();
    assert_eq!(last_sent, sent);

    assert_eq!(content_key(&a_minute_later), last_sent);
    assert_ne!(content_key(&with_more_silver), last_sent);
    assert_ne!(content_key(&closing), content_key(&with_more_silver));

    let message: Value = serde_json::from_slice(&closing).expect("a message is JSON");
    assert_eq!(message["running"], json!(false));
    assert_eq!(message["sent"], json!(NOW + 180));
    assert_eq!(
        message["characters"],
        json!([
            {"name": "Alpha", "online": false, "level": 130, "silver": 1501},
            {"name": "Bravo", "online": false, "level": 77, "silver": 250},
        ])
    );
}

/// When the reader cannot be asked, nothing is known. The message for that says so, and
/// holds no list of characters, so nothing is removed from Home Assistant.
#[test]
fn nothing_known_removes_nothing() {
    let message: Value =
        serde_json::from_slice(&build(&Value::Null, "0.1.0", NOW, false)).expect("JSON");

    assert_eq!(message["running"], json!(false));
    assert!(message.get("characters").is_none());
    let values: Vec<&Value> = message["widgets"]
        .as_array()
        .expect("widgets is a list")
        .iter()
        .map(|widget| &widget["value"])
        .collect();
    assert_eq!(
        values,
        [
            &Value::Null,
            &Value::Null,
            &Value::Null,
            &Value::Null,
            &json!(0)
        ]
    );
}

/// Plain http is taken for an address at home, and refused for one that is not: the key
/// must not cross the internet unencrypted.
#[test]
fn plain_http_only_at_home() {
    assert!(HaAddress::parse("http://homeassistant.local:8123").is_ok());
    assert!(HaAddress::parse("https://example.com").is_ok());
    assert_eq!(
        HaAddress::parse("http://example.com"),
        Err(BadAddress::NeedsHttps)
    );
    assert!(pasted(&format!("http://example.com/api/webhook/{}", secret())).is_none());
    assert!(pasted(&format!("https://example.com/api/webhook/{}", secret())).is_some());
}

/// Nothing that a program could print or log by accident holds the key: not the key, not
/// the target, not a refusal, not a verdict on an answer that repeats it, and not the
/// record of what was sent.
#[test]
fn the_key_is_in_nothing_that_is_printed() {
    let secret = secret();
    let whole = format!("http://homeassistant.local:8123/api/webhook/{secret}");
    let taken_apart = pasted(&whole);
    let (address, key) = pasted(&whole).expect("a whole webhook address");
    let target = webhook(&address, &key);
    let web = FakeWeb::new();
    let echo = json!({"ok": false, "error": format!("no entry for {whole}"), "key": secret});
    web.answer(400, echo.to_string().as_bytes());
    let refused = send(&web, &target, &test_message());
    assert_eq!(
        refused,
        Ok(Verdict::Refused(
            "no entry for http:homeassistant.local:".to_string()
        ))
    );
    let bad_key: Result<HaKey, BadKey> = HaKey::parse(&whole);
    let bad_address = HaAddress::parse(&whole);

    let printed = [
        format!("{key} {key:?} {key:#?}"),
        format!("{target} {target:?} {target:#?}"),
        format!("{address} {address:?}"),
        format!("{taken_apart:?} {taken_apart:#?}"),
        format!("{refused:?} {refused:#?}"),
        format!("{bad_key:?} {bad_address:?}"),
        format!("{BadKey} {}", BadAddress::Path),
        format!("{web:?} {:?}", web.calls()),
    ];

    for text in printed {
        for start in [0, 3, 30, 56] {
            assert!(!text.contains(&secret[start..start + 8]), "{text}");
        }
    }
    assert_eq!(target.expose(), whole);
    assert_eq!(key.expose(), secret);
}
