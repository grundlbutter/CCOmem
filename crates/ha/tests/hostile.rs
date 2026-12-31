//! Attacks on the sender to Home Assistant, from outside the crate.

use ccomem_ha::{build, ha_setup, load, verdict, HaAddress, Sender, Verdict};
use ccomem_ports::testkit::{FakeConsole, FakeKeyFile, FakeStore, FakeWeb};
use ccomem_ports::Store;
use serde_json::{json, Value};

const TAKEN: &[u8] = br#"{"ok": true, "integration": "cco", "format": 1}"#;

/// A made-up key.
fn secret() -> String {
    "made-up-".repeat(4)
}

fn message(book: &Value) -> Value {
    serde_json::from_slice(&build(book, "0.1.0", 1_000, true)).expect("a message is JSON")
}

/// A clock that is set back and then put right again gives the same second twice. Whatever
/// way the seconds are counted, no 30 of them have passed.
#[test]
fn a_clock_back_and_right_again() {
    let mut store = FakeStore::new();
    let setting = json!({"address": "http://homeassistant.local:8123", "on": true});
    store.set("ha", Some(setting)).expect("the store works");
    let target = load(&store, &FakeKeyFile::holding(secret().as_bytes())).expect("set up");
    let web = FakeWeb::new();
    let mut sender = Sender::new();
    for now in [10_000, 10_001, 6_401, 6_402, 10_004, 6_404, 10_006] {
        web.answer(200, TAKEN);
        let book = json!({"online": [], "characters": [{"uid": now, "name": "Alpha"}]});
        let _ = sender.step(now, &book, "0.1.0", &web, &target);
    }
    assert_eq!(web.calls().len(), 1, "messages within 7 seconds");
}

/// An id is one character, however often a book lists it.
#[test]
fn an_id_listed_twice_is_one_character() {
    let entry = |name: &str, seen: u64| {
        json!({"uid": 7, "name": name, "level": 100, "seen": seen,
               "sections": {"silver": {"amount": 500}}})
    };
    let book = json!({"online": [7], "characters": [entry("Alpha", 1), entry("Bravo", 2)]});
    let message = message(&book);
    let listed = message["characters"].as_array().map(Vec::len);
    let silver = &message["widgets"][0]["value"];
    let online = &message["widgets"][4]["value"];
    assert_eq!(
        (listed, silver, online),
        (Some(1), &json!(500), &json!(1)),
        "characters listed, total silver, characters online"
    );
}

/// The largest number of the format has 16 digits. It is no key, and a reason without it
/// makes no sense.
#[test]
fn a_reason_keeps_the_number_it_names() {
    let reason = "level is not a whole number from 0 to 9007199254740991";
    let body = json!({"ok": false, "error": reason}).to_string();
    assert_eq!(
        verdict(400, body.as_bytes()),
        Verdict::Refused(reason.to_string())
    );
}

/// A pasted webhook address with plain http to a host far away is refused, and the person is
/// told that it is the http that is wrong.
#[test]
fn a_pasted_http_address_says_https() {
    let typed = format!("http://example.com/api/webhook/{}", secret());
    let mut console = FakeConsole::new(&["", &typed]);
    let (web, mut store, mut file) = (FakeWeb::new(), FakeStore::new(), FakeKeyFile::new());
    let _ = ha_setup(&mut console, &web, &mut store, &mut file);
    assert!(web.calls().is_empty(), "nothing is sent there");
    assert!(file.kept().is_none());
    let said = console.said().join("\n");
    assert!(said.contains("https://"), "{said}");
}

/// Hosts that only look local. With plain http none of them may be taken.
#[test]
fn hosts_that_only_look_local() {
    let hex = format!("0x{:08x}", 0x0808_0808);
    let mapped = |last: [u8; 4]| std::net::Ipv4Addr::from(last).to_ipv6_mapped();
    let this_pc = std::net::Ipv6Addr::LOCALHOST;
    let near = |first: u16| std::net::Ipv6Addr::new(first, 0, 0, 0, 0, 0, 0, 1);
    let hosts = [
        "10.example.com".to_string(),
        "192.168.example.com".to_string(),
        "local.example.com".to_string(),
        "homeassistant.local.example.com".to_string(),
        "homeassistant.local.".to_string(),
        "HOMEASSISTANT.LOCAL.".to_string(),
        "example.com\\.local".to_string(),
        "example.com\\@homeassistant.local".to_string(),
        "homeassistant.local@example.com".to_string(),
        "example.com%2f.local".to_string(),
        "example.com%00.local".to_string(),
        "example.com\t.local".to_string(),
        "example.com#.local".to_string(),
        "example.com?.local".to_string(),
        "example.com:80:.local".to_string(),
        "\u{ff11}\u{ff10}.local".to_string(),
        "example\u{3002}com".to_string(),
        0x0808_0808_u32.to_string(),
        hex.to_uppercase(),
        hex,
        "0x".to_string(),
        "8.8".to_string(),
        "010.8".to_string(),
        "10.0x8".to_string(),
        "10".to_string(),
        format!("[{}]", std::net::Ipv6Addr::UNSPECIFIED),
        format!("[{}]", mapped([8; 4])),
        format!("[{}]", mapped([10, 0, 0, 1])),
        format!("[{this_pc}%1]"),
        format!("[{this_pc}%251]"),
        format!("[{this_pc}].example.com"),
        format!("[{}]", near(0xfec0)),
        format!("[{}]", near(0xfe7f)),
    ];
    for host in hosts {
        for text in [format!("http://{host}"), format!("HTTP://{host}:8123/")] {
            assert!(HaAddress::parse(&text).is_err(), "{text:?} was taken");
        }
    }
}
