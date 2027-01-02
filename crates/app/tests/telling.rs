//! What the loop tells of its work and writes down, and whom it sends without a question once
//! the person ticked that box.

mod common;

use ccomem_app::reader::{Counts, ReaderError};
use ccomem_app::run::Over;
use ccomem_app::send::End;
use ccomem_app::shown::{Came, Facts, GameReader, LinkEnd};
use ccomem_app::state::Link;
use common::pc::{character, Pc, ALPHA, AWAY, BRAVO, CHARLIE};
use common::{names, NOW};
use serde_json::json;
use std::cell::RefCell;

/// Runs the loop until this second, and gives what it told, each thing once: a program that
/// shows something wakes only for these.
fn told(pc: &Pc, until: u64) -> (Over, Vec<Facts>) {
    let all: RefCell<Vec<Facts>> = RefCell::default();
    let over = pc.run_and_tell(until, &|facts| {
        let mut all = all.borrow_mut();
        if all.last() != Some(&facts) {
            all.push(facts);
        }
    });
    (over, all.into_inner())
}

/// Puts a character into the reader's book, as one that begins to play.
fn comes(pc: &Pc, uid: u64, name: &str) {
    let book = &mut pc.has.borrow_mut().book;
    book.characters.push(character(uid, name, 5));
    book.online.push(uid);
    book.rev += 1;
}

/// Ticks the box as the window does: whoever is known then is met first.
fn tick(link: &mut Link, known: &[u64]) {
    link.meet(known, &[], true);
    link.send_new = true;
}

/// Whether anything was sent of a character with this name.
fn was_sent(pc: &Pc, name: &str) -> bool {
    pc.bodies().iter().any(|body| names(body).contains(&name))
}

// ---- New characters ----

#[test]
fn after_the_tick_a_new_one_goes_at_once() {
    let pc = Pc::new();
    pc.change(|link| tick(link, &[ALPHA]));
    pc.at(200, |pc| comes(pc, BRAVO, "Bravo"));
    let (over, told) = told(&pc, 290);
    assert_eq!(over, Over::Asked);
    // It is in the first batch after that, and the yes is kept like one to a question.
    assert_eq!(pc.times(), [0, 200]);
    assert_eq!(names(&pc.bodies()[1]), ["Bravo"]);
    assert_eq!(pc.link().allowed, [ALPHA, BRAVO]);
    assert_eq!(pc.log().matches(" new sent 1\n").count(), 1);
    assert!(!pc.log().contains(" waiting "), "{}", pc.log());
    assert_eq!(pc.said("waits for your answer"), 0);
    assert_eq!(told.last().unwrap().characters.len(), 2);
}

/// Who was there before the tick goes on waiting, also one that comes back later.
#[test]
fn who_waited_before_the_tick_still_waits() {
    let pc = Pc::new();
    comes(&pc, BRAVO, "Bravo");
    pc.at(50, |pc| pc.change(|link| tick(link, &[ALPHA, BRAVO])));
    pc.at(100, |pc| {
        let book = &mut pc.has.borrow_mut().book;
        book.characters.retain(|one| one.uid != BRAVO);
        book.rev += 1;
    });
    pc.at(200, |pc| {
        comes(pc, BRAVO, "Bravo");
        pc.set_silver(6);
    });
    told(&pc, 400);
    assert_eq!(pc.times(), [0, 200]);
    assert!(!was_sent(&pc, "Bravo"));
    assert_eq!(pc.link().allowed, [ALPHA]);
    assert!(!pc.log().contains(" new sent "));
}

/// The loop notes whom it sees also while the box is not ticked. So a tick that comes without
/// any list of them, as by a hand in the file, is no yes to one that was seen before.
#[test]
fn who_was_seen_before_is_known() {
    let pc = Pc::new();
    comes(&pc, BRAVO, "Bravo");
    pc.at(50, |pc| pc.change(|link| link.send_new = true));
    pc.at(200, |pc| pc.set_silver(6));
    told(&pc, 400);
    assert_eq!(pc.link().met, [BRAVO]);
    assert!(!was_sent(&pc, "Bravo"));
}

/// The person ticks the box right after they linked this PC, before the window shows anybody. A
/// reader that was just started knows no game yet, then one that it has not looked at, and only
/// then who plays there. That one may be a friend, so it waits for an answer.
#[test]
fn who_plays_when_the_link_is_new_waits() {
    let counted_at_first = [
        (0, counted(0, 0, 0)),
        (2, counted(2, 0, 0)),
        (6, counted(2, 1, 0)),
    ];
    let pc = Pc::new();
    pc.change(|link| (link.met_all, link.send_new) = (false, true));
    for (second, counts) in counted_at_first {
        pc.at(second, move |pc| pc.has.borrow_mut().counts = Some(counts));
    }
    // The first list of a reader has who played here on another day.
    comes(&pc, BRAVO, "Bravo");
    pc.at(6, |pc| comes(pc, CHARLIE, "Charlie"));
    pc.at(9, |pc| comes(pc, CHARLIE + 1, "Delta"));
    pc.at(9, |pc| pc.has.borrow_mut().counts = Some(counted(2, 2, 0)));
    pc.at(200, |pc| comes(pc, CHARLIE + 2, "Echo"));
    told(&pc, 400);
    for name in ["Bravo", "Charlie", "Delta"] {
        assert!(!was_sent(&pc, name), "{name}");
    }
    // Who comes after that is new.
    assert!(was_sent(&pc, "Echo"));
    let link = pc.link();
    assert_eq!(link.met, [BRAVO, CHARLIE, CHARLIE + 1, CHARLIE + 2]);
    assert_eq!(link.allowed, [ALPHA, CHARLIE + 2]);
}

/// Without a game on this PC the list is whole as soon as that is sure.
#[test]
fn who_comes_after_an_empty_look_is_new() {
    let pc = Pc::new();
    pc.change(|link| (link.met_all, link.send_new) = (false, true));
    pc.has.borrow_mut().counts = Some(counted(0, 0, 0));
    pc.at(20, |pc| {
        pc.has.borrow_mut().counts = Some(counted(1, 1, 0));
        comes(pc, BRAVO, "Bravo");
    });
    told(&pc, 200);
    assert!(was_sent(&pc, "Bravo") && pc.link().met_all);
}

/// A reader that does not say what it has looked at gives no whole list.
#[test]
fn a_reader_without_counts_gives_no_yes() {
    let pc = Pc::new();
    pc.change(|link| (link.met_all, link.send_new) = (false, true));
    pc.at(100, |pc| comes(pc, BRAVO, "Bravo"));
    told(&pc, 200);
    assert!(!was_sent(&pc, "Bravo") && !pc.link().met_all);
}

#[test]
fn the_tick_is_no_yes_to_one_kept_away() {
    for how in ["refused", "skipped", "skipped before"] {
        let pc = Pc::new();
        pc.change(|link| {
            tick(link, &[ALPHA]);
            match how {
                "refused" => link.choose(BRAVO, false),
                "skipped" => link.skip.push(BRAVO),
                _ => {}
            }
        });
        if how == "skipped before" {
            let list = json!({"skip": [BRAVO]}).to_string();
            std::fs::write(pc.folder.join("skipped.json"), list).unwrap();
        }
        pc.at(200, |pc| {
            comes(pc, BRAVO, "Bravo");
            pc.set_silver(6);
        });
        told(&pc, 400);
        assert_eq!(pc.times(), [0, 200], "{how}");
        assert!(!was_sent(&pc, "Bravo"), "{how}");
        assert_eq!(pc.link().allowed, [ALPHA], "{how}");
    }
}

/// Without the list of those that were kept away nobody can say who is new.
#[test]
fn an_unreadable_list_allows_nobody() {
    let pc = Pc::new();
    pc.change(|link| tick(link, &[ALPHA]));
    std::fs::write(pc.folder.join("skipped.json"), "{").unwrap();
    pc.at(200, |pc| {
        comes(pc, BRAVO, "Bravo");
        pc.set_silver(6);
    });
    let (_, told) = told(&pc, 400);
    assert!(!was_sent(&pc, "Bravo"));
    assert_eq!(pc.link().allowed, [ALPHA]);
    let trouble = told.last().unwrap().trouble.unwrap();
    assert_eq!(trouble.name, "skipped.json");
    let log = pc.log();
    assert_eq!(log.matches(" file-trouble skipped.json ").count(), 1);
}

// ---- What is told ----

#[test]
fn nothing_is_told_without_a_change() {
    let pc = Pc::new();
    comes(&pc, BRAVO, "Bravo");
    // The reader reads all the time: its times and its count rise, and that is all.
    for second in (1..60).map(|ten| ten * 10) {
        pc.at(second, |pc| {
            let book = &mut pc.has.borrow_mut().book;
            book.characters.iter_mut().for_each(|one| one.seen += 10);
            book.rev += 1;
        });
    }
    let (_, told) = told(&pc, 600);
    let after = told.len();
    // The start, the first look, and what became of the first batch.
    assert!(after <= 3, "{told:#?}");
    let last = told.last().unwrap();
    assert_eq!(last.reader, GameReader::Running);
    assert_eq!((last.upload.came, last.upload.characters), (Came::Taken, 1));
    assert_eq!(last.upload.taken, Some(NOW));
    assert_eq!(pc.log().matches(" waiting  1\n").count(), 1);
}

fn counted(seen: u64, read: u64, no_character: u64) -> Counts {
    Counts {
        seen,
        read,
        no_character,
        unknown_build: 0,
        unreadable: 0,
        stopped: 0,
        refused: 0,
        elevated: 0,
        listening: read,
        own_message: read,
    }
}

/// A reader that started a moment ago has not found the game yet. Nobody is told that the game
/// does not run, only because the first look came too early.
#[test]
fn a_look_that_came_too_early_is_not_told() {
    let pc = Pc::new();
    pc.has.borrow_mut().counts = Some(counted(0, 0, 0));
    pc.at(2, |pc| pc.has.borrow_mut().counts = Some(counted(1, 1, 0)));
    let (_, facts) = told(&pc, 30);
    let games: Vec<_> = facts.iter().filter_map(|facts| facts.game).collect();
    assert!(!games.is_empty() && games.iter().all(|game| game.seen == 1));
    assert!(!pc.log().contains(" game no-client "), "{}", pc.log());
}

#[test]
fn the_log_says_once_how_the_game_stands() {
    let pc = Pc::new();
    pc.has.borrow_mut().counts = Some(counted(0, 0, 0));
    pc.at(100, |pc| {
        pc.has.borrow_mut().counts = Some(counted(1, 0, 1))
    });
    pc.at(200, |pc| {
        pc.has.borrow_mut().counts = Some(counted(1, 1, 0))
    });
    pc.at(300, |pc| {
        pc.has.borrow_mut().counts = Some(counted(0, 0, 0))
    });
    told(&pc, 500);
    let log = pc.log();
    let game = |line: &str| line.split_once(" game ").map(|(_, said)| said.to_owned());
    let said: Vec<String> = log.lines().filter_map(game).collect();
    assert_eq!(
        said,
        ["no-client 0", "not-in-world 1", "read 1", "no-client 0"]
    );
    assert!(!log.contains("Alpha") && !log.contains(&ALPHA.to_string()));
}

/// Two answers of the reader are only for the window. Sending went on without them before.
#[test]
fn what_the_window_needs_holds_up_nothing() {
    let pc = Pc::new();
    pc.has.borrow_mut().counts_error = Some(ReaderError::NotUnderstood);
    let (_, facts) = told(&pc, 100);
    assert_eq!(pc.times(), [0]);
    assert_eq!(facts.last().unwrap().reader, GameReader::Running);
}

#[test]
fn a_reader_that_goes_away_is_told() {
    let pc = Pc::new();
    pc.at(50, |pc| pc.has.borrow_mut().error = Some(AWAY));
    pc.at(200, |pc| pc.has.borrow_mut().error = None);
    let (_, facts) = told(&pc, 300);
    let states: Vec<GameReader> = facts.iter().map(|facts| facts.reader).collect();
    assert!(states.contains(&GameReader::NotRunning), "{states:?}");
    assert_eq!(states.last(), Some(&GameReader::Running));
    // Whom it knew is still shown, and is in no world meanwhile.
    let away = facts.iter().find(|f| f.reader == GameReader::NotRunning);
    let away = away.unwrap();
    assert_eq!((away.characters.len(), away.in_world.len()), (1, 0));
}

// ---- What is still known after a new start ----

#[test]
fn a_new_start_knows_the_last_upload() {
    let pc = Pc::new();
    told(&pc, 30);
    let (_, facts) = told(&pc, 50);
    // Before the first answer of the site, and without a new batch.
    let first = &facts[0].upload;
    assert_eq!(pc.times(), [0]);
    assert_eq!((first.came, first.taken), (Came::Taken, Some(NOW)));
    assert!(first.taken_before);
    assert_eq!(facts.last().unwrap().upload.next, Some(NOW + 60));
}

#[test]
fn a_new_start_knows_version_and_end() {
    let pc = Pc::new();
    pc.door().standing["program"]["latest"] = json!("9.8.7");
    told(&pc, 30);
    assert_eq!(told(&pc, 40).1[0].newest.as_deref(), Some("9.8.7"));
    pc.door().standing["linked"] = json!(false);
    pc.set_silver(6);
    let (over, _) = told(&pc, 300);
    assert_eq!(over, Over::Ended(End::Unlinked));
    assert_eq!(LinkEnd::of(End::Unlinked), Some(LinkEnd::OnTheSite));
    let times = pc.times();
    // It is over at once then, and asks nobody.
    let connects = pc.has.borrow().connects;
    assert_eq!(pc.run_held(600), Over::Ended(End::Unlinked));
    assert_eq!((pc.times(), pc.has.borrow().connects), (times, connects));
}

/// The clock of this PC was ahead when something was read, and was set right since.
#[test]
fn a_time_that_is_still_to_come_is_told() {
    let pc = Pc::new();
    pc.has.borrow_mut().book.characters[0].seen = NOW + 4000;
    let (_, facts) = told(&pc, 30);
    assert_eq!(facts.last().unwrap().upload.later, Some(NOW + 4000));
    // A few minutes are nothing: the site takes them.
    let pc = Pc::new();
    pc.has.borrow_mut().book.characters[0].seen = NOW + 200;
    let (_, facts) = told(&pc, 30);
    assert_eq!(facts.last().unwrap().upload.later, None);
}
