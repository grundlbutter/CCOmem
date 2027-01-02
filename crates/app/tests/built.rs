//! The built programs, from end to end: what they send, to whom, and what they say. What is
//! around them is in `common/real.rs`.

#![cfg(feature = "stand-in")]

mod common;

use ccomem_app::state::Link;
use common::real::{until, without_made, Pc, ALPHA, BRAVO, CCOMEM};
use common::{agreed_to, names, set};
use serde_json::{json, Value};

#[test]
fn a_batch_is_what_the_preview_showed() {
    let mut pc = Pc::new();
    let (status, preview) = pc.ccomem(&["preview"]);
    assert_eq!(status, 0, "{preview}");
    let preview: Value = serde_json::from_str(&preview).unwrap();
    assert_eq!(names(&preview), ["Alpha"]);
    assert!(!preview.to_string().contains("Bravo"));
    assert_eq!(pc.connections(), (1, 0, 0));

    pc.start(CCOMEM);
    until("the first batch", || !pc.batches().is_empty());
    // A second one leaves the first alone.
    let (status, said) = pc.ccomem(&["run"]);
    assert_eq!(status, 0);
    assert!(said.starts_with("CCOmem is already running for this Windows account."));
    let said = pc.stop();
    assert!(said.contains("1 character waits for your answer"), "{said}");
    assert!(said.ends_with("Ended.\n"));
    let batches = pc.batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(
        without_made(batches[0].clone()),
        without_made(preview.clone())
    );
    assert_eq!(pc.ha.messages(), []);
    pc.finish();
}

#[test]
fn a_skipped_character_is_not_sent_again() {
    let mut pc = Pc::new();
    pc.server.door.lock().unwrap().standing["skip"] = json!([ALPHA]);
    pc.start(CCOMEM);
    let skip = format!("skip {ALPHA}");
    until("the skip", || pc.asked.lock().unwrap().contains(&skip));
    pc.stop();
    assert_eq!(names(&pc.batches()[0]), ["Alpha"]);
    // The person allows Bravo. A minute has to pass between two batches, so
    // the last one is made an hour old.
    pc.server.door.lock().unwrap().standing["skip"] = json!([]);
    let home = pc.home();
    let key_id = home.link().unwrap().unwrap().key_id;
    let allow = |link: &mut Link| link.choose(BRAVO, true);
    home.change_link(&key_id, allow).unwrap().unwrap();
    let mut last = home.last(&key_id).unwrap();
    last.time -= 3600;
    home.save_last(&last).unwrap();
    pc.start(CCOMEM);
    until("the second batch", || pc.batches().len() == 2);
    pc.stop();
    assert_eq!(names(&pc.batches()[1]), ["Bravo"]);
    pc.finish();
}

#[test]
fn home_assistant_hears_of_all_characters() {
    let mut pc = Pc::new();
    let path = pc.set_up_ha();
    // `ccomem start` starts the program without a window, and that one runs.
    let (status, said) = pc.ccomem(&["start"]);
    assert_eq!(status, 0, "{said}");
    assert!(said.starts_with("CCOmem is running in the background."));
    until("the first message", || !pc.ha.messages().is_empty());
    until("the first batch", || !pc.batches().is_empty());
    let (status, said) = pc.ccomem(&["stop"]);
    assert_eq!((status, said.as_str()), (0, "CCOmem has stopped.\n"));
    let messages = pc.ha.messages();
    assert_eq!(messages.len(), 2);
    assert!(messages.iter().all(|(to, _)| *to == path));
    let (first, last) = (&messages[0].1, &messages[1].1);
    assert_eq!(
        (&first["running"], &last["running"]),
        (&json!(true), &json!(false))
    );
    let widgets: Vec<&str> = first["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        widgets,
        [
            "silver",
            "warehouse_gold",
            "meteors",
            "dragonballs",
            "characters_online"
        ]
    );
    let mut both = names(first);
    both.sort_unstable();
    assert_eq!(both, ["Alpha", "Bravo"]);
    let log = pc.log();
    for line in [" run started 0", " home-assistant taken 0", " run ended 0"] {
        assert!(log.contains(line), "{log}");
    }
    assert!(!log.contains("Alpha") && !log.contains("made-up"));
    pc.finish();
}

#[test]
fn before_the_yes_nothing_is_reached() {
    let mut pc = Pc::new();
    pc.set_up_ha();
    set(&pc.home(), "consent", json!(null));
    let (status, said) = pc.ccomem(&["run"]);
    let read = String::from("Read the notice first: ccomem consent\n");
    assert_eq!((status, said), (1, read));
    assert_eq!(pc.log(), "");
    assert_eq!(pc.connections(), (0, 0, 0));
    pc.finish();
}

#[test]
fn the_overview_names_the_next_step() {
    let mut pc = Pc::new();
    let home = pc.home();
    let mut next = |step: &str| {
        let (status, said) = pc.ccomem(&[]);
        assert_eq!(status, 0, "{said}");
        assert_eq!(said.lines().last(), Some(step), "{said}");
    };
    next("Next: ccomem characters");
    set(&home, "consent", json!(null));
    next("Next: ccomem consent");
    set(&home, "consent", agreed_to("127.0.0.1"));
    home.remove_link().unwrap();
    next("Next: ccomem link");
    // This build knows no setup program, wherever one is installed.
    let (status, said) = pc.ccomem(&["install"]);
    assert_eq!(status, 1);
    assert!(said.starts_with("CCOmem is not installed on this PC. Get ccomem-setup.exe"));
    pc.finish();
}
