//! The documents for people, held to the program and to their form: the example of a batch is
//! one that the program would send, every command they name is one it has, their links lead to
//! files, and what a player has to know first stands near the top.

use ccomem_app::address::{site_address, upload_address};
use ccomem_app::batch::{self, BODY_MOST};
use ccomem_app::commands::parse;
use ccomem_app::kept::Last;
use ccomem_app::reader::{Book, Character};
use ccomem_app::state::Link;
use ccomem_win_user::sha256;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// What a player may read first.
const READ_FIRST: [&str; 3] = [
    "docs/PRIVACY.md",
    "docs/WHAT-IT-READS.md",
    "docs/WHAT-IT-SENDS.md",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn text(path: &str) -> String {
    let read = fs::read_to_string(root().join(path)).map(|text| text.replace("\r\n", "\n"));
    read.unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// README.md and every document in docs/, by their paths from the root.
fn documents() -> Vec<String> {
    let mut paths = vec![String::from("README.md")];
    for entry in fs::read_dir(root().join("docs")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".md") {
            paths.push(format!("docs/{name}"));
        }
    }
    paths.sort();
    paths
}

/// The text with every run of blanks and line ends as one blank.
fn on_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether each line belongs to a code block that is set in by spaces. In a list the text of a
/// point is set in too, by up to four spaces, and its code blocks further.
fn set_in(text: &str) -> Vec<bool> {
    let mut in_point = false;
    let mut found = Vec::new();
    for line in text.lines() {
        let rest = line.trim_start_matches(|letter: char| letter.is_ascii_digit());
        if rest.starts_with("- ") || (rest.len() < line.len() && rest.starts_with(". ")) {
            in_point = true;
        } else if !line.is_empty() && !line.starts_with(' ') {
            in_point = false;
        }
        let spaces = line.len() - line.trim_start_matches(' ').len();
        found.push(spaces > 4 || (spaces == 4 && !in_point));
    }
    found
}

/// What stands between backticks in the lines that are no code block.
fn code_words(text: &str) -> Vec<String> {
    let mut in_block = false;
    let mut prose = String::new();
    for (line, set_in) in text.lines().zip(set_in(text)) {
        let fence = line.starts_with("```");
        in_block ^= fence;
        if !in_block && !fence && !set_in {
            prose.push_str(line);
            prose.push(' ');
        }
    }
    prose
        .split('`')
        .skip(1)
        .step_by(2)
        .map(on_one_line)
        .collect()
}

/// The keys of every object in it that is not a list of ids or of amounts.
fn keys(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(members) => {
            for (key, value) in members {
                found.insert(key.clone());
                if key != "amounts" {
                    keys(value, found);
                }
            }
        }
        Value::Array(values) => values.iter().for_each(|value| keys(value, found)),
        _ => {}
    }
}

/// The example batch of docs/WHAT-IT-SENDS.md.
fn example() -> Value {
    let document = text("docs/WHAT-IT-SENDS.md");
    let (_, rest) = document.split_once("```json\n").expect("an example");
    let (json, _) = rest.split_once("```").unwrap();
    serde_json::from_str(json).unwrap()
}

#[test]
fn the_example_batch_is_one_it_sends() {
    let example = example();
    let whole = |value: &Value| value.as_u64().unwrap();
    let characters: Vec<Character> = example["characters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| Character {
            uid: whole(&one["uid"]),
            name: one["name"].as_str().unwrap().to_owned(),
            level: whole(&one["level"]),
            seen: whole(&one["seen"]),
            sections: one["sections"]
                .as_object()
                .unwrap()
                .clone()
                .into_iter()
                .collect(),
        })
        .collect();
    let site = site_address("https://example.com").unwrap();
    let link = Link {
        upload: upload_address("https://example.com", &site).unwrap(),
        site,
        site_name: String::from("Example"),
        key_name: String::new(),
        key_id: String::new(),
        account: String::from("alpha"),
        number: 0,
        resend: String::new(),
        skip: vec![],
        allowed: characters.iter().map(|one| one.uid).collect(),
        refused: vec![],
        sightings: false,
        linked_at: None,
        send_new: false,
        met: Vec::new(),
        met_all: true,
        other: Default::default(),
    };
    let book = Book {
        rev: 1,
        serial: whole(&example["builds"]["serial"]),
        online: link.allowed.clone(),
        characters,
    };
    let batch = batch::next(&book, &link, &Last::default(), true, BODY_MOST, &sha256);
    let body = batch.unwrap().unwrap().body(whole(&example["made"]));
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), example);
}

#[test]
fn the_example_shows_every_section() {
    let example = example();
    let sections = example["characters"][0]["sections"].as_object().unwrap();
    let kinds: BTreeSet<&str> = sections
        .keys()
        .map(|name| name.split(':').next().unwrap())
        .collect();
    let all = [
        "bag",
        "compose_bank",
        "silver",
        "treasure_bank",
        "warehouse",
        "warehouse_gold",
        "worn",
    ];
    assert_eq!(kinds.into_iter().collect::<Vec<_>>(), all);
}

#[test]
fn every_field_of_the_example_is_told() {
    let mut named = BTreeSet::new();
    keys(&example(), &mut named);
    let told = code_words(&text("docs/WHAT-IT-SENDS.md"));
    for key in named {
        let told = told.iter().any(|word| {
            *word == key || key.starts_with("warehouse:") && word == "warehouse:<map id>"
        });
        assert!(told, "{key} is not explained");
    }
}

/// Section 7 of docs/WHAT-IT-SENDS.md and its example of a message to Home Assistant.
fn message_for_home_assistant() -> (String, Value) {
    let document = text("docs/WHAT-IT-SENDS.md");
    let (_, section) = document.split_once("\n## 7. ").expect("section 7");
    let section = section.split("\n## ").next().unwrap();
    let (_, rest) = section.split_once("```json\n").expect("an example");
    let (json, _) = rest.split_once("```").unwrap();
    (section.to_owned(), serde_json::from_str(json).unwrap())
}

#[test]
fn the_example_message_is_one_it_sends() {
    // The book of the example batch, with its Alpha in the game.
    let book = json!({"online": [1_000_001], "characters": example()["characters"]});
    let (_, example) = message_for_home_assistant();
    let sent = ccomem_ha::build(&book, ccomem_app::version(), 1_900_000_060, true);
    assert_eq!(serde_json::from_slice::<Value>(&sent).unwrap(), example);
}

/// The list of its fields is what is sent, both ways round.
#[test]
fn the_fields_of_the_message_are_told() {
    let (section, example) = message_for_home_assistant();
    let mut sent = BTreeSet::new();
    keys(&example, &mut sent);
    for widget in example["widgets"].as_array().unwrap() {
        sent.insert(widget["id"].as_str().unwrap().to_owned());
    }
    let told: BTreeSet<String> = section
        .lines()
        .filter(|line| line.starts_with("| `"))
        .flat_map(|line| code_words(line.split('|').nth(1).unwrap()))
        .collect();
    assert_eq!(told, sent);
}

#[test]
fn every_command_that_is_named_exists() {
    for path in documents() {
        for word in code_words(&text(&path)) {
            let Some(words) = word.strip_prefix("ccomem ") else {
                continue;
            };
            let words = words
                .replace("[<number>]", "1")
                .replace("<number>", "1")
                .replace("<address>", "https://example.com");
            let words: Vec<&str> = words.split(' ').collect();
            // "ccomem ha ..." and the like stand for more than one.
            if words.contains(&"...") {
                continue;
            }
            assert!(parse(&words).is_ok(), "{path}: {word}");
        }
    }
}

#[test]
fn every_link_leads_to_a_file() {
    for path in documents() {
        let document = text(&path);
        let folder = root().join(&path).parent().unwrap().to_owned();
        for rest in document.split("](").skip(1) {
            let target = rest.split(')').next().unwrap();
            let file = target.split('#').next().unwrap();
            assert!(!target.contains("://"), "{path}: {target}");
            assert!(folder.join(file).is_file(), "{path}: {target}");
        }
    }
}

#[test]
fn the_lines_have_one_form() {
    for path in documents() {
        let document = text(&path);
        let mut in_block = false;
        for (at, (line, set_in)) in document.lines().zip(set_in(&document)).enumerate() {
            let at = at + 1;
            in_block ^= line.starts_with("```");
            assert!(!line.contains(['\t', '\r']), "{path}:{at}");
            assert_eq!(line, line.trim_end(), "{path}:{at}");
            let may_be_long = in_block || line.starts_with('|') || set_in;
            // This one is the same text in two repositories.
            let own = path != "docs/PROTOCOL.md";
            let length = line.chars().count();
            assert!(may_be_long || !own || length <= 110, "{path}:{at}");
        }
    }
}

#[test]
fn the_risk_stands_near_the_top() {
    for path in READ_FIRST {
        let document = text(path);
        let top: Vec<&str> = document.lines().take(25).collect();
        let top = on_one_line(&top.join(" "));
        for words in [
            "reads the memory of another program",
            "not made by, or connected with, the makers of the game",
            "operators may not allow",
            "hides from the game",
            "own risk",
        ] {
            assert!(top.contains(words), "{path}: {words}");
        }
    }
}

#[test]
fn deleting_is_told_where_data_is() {
    for path in READ_FIRST.into_iter().chain(["docs/SECURITY.md"]) {
        let document = on_one_line(&text(path));
        for words in ["My data, then Options", "nlinking"] {
            assert!(document.contains(words), "{path}: {words}");
        }
    }
}
