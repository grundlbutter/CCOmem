//! The answers of a person who sits in front of the window: about the notice, about one
//! character, and what they look at before they answer.

mod common;

use ccomem_app::ensure::NoReader;
use ccomem_app::gate::{answered, is_open, set_share};
use ccomem_app::reader::ReaderError;
use ccomem_app::show::{choose, last_sent, preview_of, Chosen, NoPreview};
use ccomem_app::state::{Choice, StateError, Trouble};
use ccomem_notice::Answer;
use ccomem_ports::Store;
use common::pc::{character, Pc, ALPHA, AWAY, BRAVO, CHARLIE};
use serde_json::{json, Value};
use std::cell::Cell;

/// The names and the bytes of all files of the program's folder.
fn files(pc: &Pc) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(&pc.folder)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.path().is_file())
        .map(|entry| {
            let name = entry.file_name().into_string().unwrap();
            (name, std::fs::read(entry.path()).unwrap())
        })
        .collect();
    files.sort();
    files
}

/// A PC whose reader also knows Bravo, whom nobody was asked about.
fn with_bravo() -> Pc {
    let pc = Pc::new();
    let bravo = character(BRAVO, "Bravo", 9);
    pc.has.borrow_mut().book.characters.push(bravo);
    pc
}

fn names(body: &[u8]) -> Vec<String> {
    let body: Value = serde_json::from_slice(body).unwrap();
    let characters = body["characters"].as_array().unwrap().iter();
    characters
        .map(|one| one["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn one_character_is_seen_before_the_answer() {
    let pc = with_bravo();
    let before = files(&pc);
    let (outside, home) = (pc.outside(), pc.home());
    let body = preview_of(&outside, &home, Some(BRAVO)).unwrap().unwrap();
    assert_eq!(names(&body), ["Bravo"]);
    assert!(String::from_utf8(body).unwrap().contains("silver"));
    let all = preview_of(&outside, &home, None).unwrap().unwrap();
    assert_eq!(names(&all), ["Alpha"]);
    // Not a byte of any file is another one.
    assert_eq!(files(&pc), before);
    // Also one that the person said never to can be looked at, and it stays at that.
    pc.change(|link| link.choose(BRAVO, false));
    let before = files(&pc);
    assert!(preview_of(&outside, &home, Some(BRAVO)).unwrap().is_some());
    assert_eq!(pc.link().choice(BRAVO), Choice::Never);
    assert_eq!(files(&pc), before);
    assert!(pc.bodies().is_empty() && pc.door().paths.is_empty());
    assert!(!pc.home().sent().exists());
}

/// What a preview shows is what the site then gets, but for the time.
#[test]
fn what_is_shown_is_what_is_sent() {
    let pc = Pc::new();
    let shown = preview_of(&pc.outside(), &pc.home(), None)
        .unwrap()
        .unwrap();
    assert_eq!(last_sent(&pc.home()), Ok(None));
    assert!(pc.run(5));
    let sent = last_sent(&pc.home()).unwrap().unwrap();
    assert_eq!(pc.door().batches[0].2, sent);
    assert_eq!(names(&sent), names(&shown));
    // Nothing changed since, so the next one would bring nothing of the kind.
    let next = preview_of(&pc.outside(), &pc.home(), None).unwrap();
    assert!(next.is_none_or(|body| !String::from_utf8(body).unwrap().contains("silver")));
    // One character alone is shown as if nothing of it was sent before.
    let alone = preview_of(&pc.outside(), &pc.home(), Some(ALPHA)).unwrap();
    assert!(String::from_utf8(alone.unwrap())
        .unwrap()
        .contains("silver"));
}

#[test]
fn a_preview_says_why_there_is_none() {
    let pc = Pc::new();
    let preview = |uid| preview_of(&pc.outside(), &pc.home(), uid);
    assert_eq!(preview(Some(CHARLIE)), Err(NoPreview::NotKnown));
    pc.has.borrow_mut().error = Some(AWAY);
    let not_running = NoPreview::Reader(NoReader::NotRunning);
    assert_eq!(preview(None), Err(not_running));
    pc.has.borrow_mut().error = None;
    // Without a yes to the notice nobody is asked.
    let connects = pc.has.borrow().connects;
    pc.answer_notice(json!({"agreed": false}));
    let not_agreed = NoPreview::Reader(NoReader::Failed(ReaderError::NotAgreed));
    assert_eq!(preview(None), Err(not_agreed));
    assert_eq!(pc.has.borrow().connects, connects);
    pc.without_link();
    assert_eq!(preview(None), Err(NoPreview::NotLinked));
}

const ALWAYS: &dyn Fn() -> bool = &|| true;

#[test]
fn an_answer_counts_for_its_own_link_only() {
    let pc = with_bravo();
    let (outside, home) = (pc.outside(), pc.home());
    let id = pc.link().key_id;
    let of = |key_id: &str, uid, send| choose(&outside, &home, key_id, uid, send, ALWAYS);
    assert_eq!(of(&id, BRAVO, true), Ok(Chosen::Kept));
    assert_eq!(pc.link().choice(BRAVO), Choice::Send);
    assert_eq!(of(&id, ALPHA, false), Ok(Chosen::Kept));
    assert_eq!(pc.link().choice(ALPHA), Choice::Never);
    let before = files(&pc);
    assert_eq!(of("another", ALPHA, true), Ok(Chosen::OtherLink));
    assert_eq!(files(&pc), before);
    // For those nobody had to ask the reader.
    assert_eq!(pc.has.borrow().connects, 0);
    pc.without_link();
    assert_eq!(of(&id, ALPHA, true), Ok(Chosen::OtherLink));
}

/// A site said to skip Bravo. Only a yes brings Bravo back, and only when the reader hears of it.
#[test]
fn one_kept_away_comes_back_with_a_yes() {
    for old in [false, true] {
        let pc = Pc::new();
        if old {
            std::fs::write(
                pc.folder.join("skipped.json"),
                json!({ "skip": [BRAVO] }).to_string(),
            )
            .unwrap();
        } else {
            pc.change(|link| link.remember_skip(&[BRAVO]));
        }
        let (outside, home) = (pc.outside(), pc.home());
        let id = pc.link().key_id;
        let of = |send| choose(&outside, &home, &id, BRAVO, send, ALWAYS);
        let kept_away = if old {
            Choice::NotAsked
        } else {
            Choice::Skipped
        };
        pc.has.borrow_mut().error = Some(AWAY);
        assert_eq!(of(true), Ok(Chosen::NoReader(NoReader::NotRunning)));
        assert_eq!(pc.link().choice(BRAVO), kept_away);
        pc.has.borrow_mut().error = None;
        assert_eq!(of(false), Ok(Chosen::Kept));
        assert_ne!(pc.link().choice(BRAVO), Choice::Send);
        assert!(pc.has.borrow().unskipped.is_empty());
        assert_eq!(of(true), Ok(Chosen::Kept));
        assert_eq!(pc.link().choice(BRAVO), Choice::Send);
        assert_eq!(pc.has.borrow().unskipped, [BRAVO]);
        assert!(!pc.folder.join("skipped.json").exists());
    }
}

/// While a yes still waits for the reader, the person says never.
#[test]
fn a_later_never_is_not_undone_by_a_yes() {
    let pc = Pc::new();
    pc.change(|link| link.remember_skip(&[BRAVO]));
    let id = pc.link().key_id;
    let asked = Cell::new(0);
    let outdated = || {
        asked.set(asked.get() + 1);
        false
    };
    let came = choose(&pc.outside(), &pc.home(), &id, BRAVO, true, &outdated);
    assert_eq!(came, Ok(Chosen::Outdated));
    assert_eq!((pc.link().choice(BRAVO), asked.get()), (Choice::Skipped, 1));
}

#[test]
fn known_players_makes_no_answer() {
    let pc = Pc::new();
    let home = pc.home();
    let consent = || home.store().unwrap().get("consent").unwrap();
    let before = consent();
    assert_eq!(before["share"], false);
    assert_eq!(set_share(&home, true), Ok(true));
    let mut after = before.clone();
    after["share"] = json!(true);
    // The time and the site of the answer stay what they were.
    assert_eq!(consent(), after);
    assert!(pc.link().sightings && is_open(&home));
    assert_eq!(set_share(&home, false), Ok(true));
    assert_eq!(consent(), before);
    assert!(!pc.link().sightings);
    // It never makes an answer, and wakes none that does not stand.
    for stands_not in [
        json!({"agreed": false, "share": false}),
        common::agreed_to("example.com"),
    ] {
        pc.answer_notice(stands_not.clone());
        assert_eq!(set_share(&home, true), Ok(false));
        assert_eq!(consent(), stands_not);
        assert!(!pc.link().sightings);
    }
    std::fs::write(pc.folder.join("settings.json"), "{").unwrap();
    let broken = |error: StateError| (error.name, error.trouble);
    assert_eq!(
        set_share(&home, true).map_err(broken),
        Err(("settings.json", Trouble::Broken))
    );
}

#[test]
fn an_answer_counts_for_the_site_it_named() {
    let pc = Pc::new();
    let (outside, home) = (pc.outside(), pc.home());
    pc.answer_notice(json!({}));
    let host = pc.link().site.host().to_owned();
    let says =
        |host: &str, agreed, share| answered(&outside, &home, host, Answer { agreed, share });
    assert_eq!(says(&host, false, true), Ok(Some(false)));
    assert!(!is_open(&home));
    assert_eq!(says("example.com", true, true), Ok(None));
    assert!(!is_open(&home) && !pc.link().sightings);
    assert_eq!(says(&host, true, true), Ok(Some(true)));
    assert!(is_open(&home) && pc.link().sightings);
    // A cancel later changes nothing.
    assert_eq!(says(&host, false, false), Ok(Some(false)));
    assert!(is_open(&home) && pc.link().sightings);
}
