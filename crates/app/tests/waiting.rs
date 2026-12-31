//! `ccomem characters` right after the reader began to look: it asks again
//! for a while, and then says what the reader saw instead of a character.

mod common;

use ccomem_app::commands::Command;
use ccomem_app::reader::Counts;
use common::pc::{character, Pc, ALPHA, BRAVO};
use std::time::Duration;

const LOOKING: &str = "Looking at the game. This takes 8 seconds at most.";

const NOTHING: Counts = Counts {
    seen: 0,
    read: 0,
    no_character: 0,
    unknown_build: 0,
    stopped: 0,
    refused: 0,
    elevated: 0,
    own_message: 0,
};

/// A linked PC whose reader knows nobody yet and counts this.
fn cold(counts: Counts) -> Pc {
    let pc = Pc::new();
    let mut has = pc.has.borrow_mut();
    has.book.characters.clear();
    has.book.online.clear();
    has.counts = Some(counts);
    drop(has);
    pc
}

fn appears(pc: &Pc) {
    let mut has = pc.has.borrow_mut();
    has.book.characters.push(character(ALPHA, "Alpha", 5));
}

#[test]
fn a_character_that_comes_later_is_waited_for() {
    let pc = cold(NOTHING);
    pc.at(1, |pc| {
        pc.has.borrow_mut().counts = Some(Counts { seen: 1, ..NOTHING });
    });
    pc.at(7, appears);
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.said("1: Alpha: send"), 1);
    assert_eq!(pc.said(LOOKING), 1);
    assert_eq!(pc.running.get(), Duration::from_secs(7));
    // All of it on one connection, twice a second.
    assert_eq!((pc.has.borrow().connects, pc.has.borrow().books), (1, 15));
}

#[test]
fn a_character_that_is_there_is_not_waited_for() {
    let pc = Pc::new();
    assert!(pc.command(Command::Characters));
    assert_eq!((pc.running.get(), pc.said(LOOKING)), (Duration::ZERO, 0));
}

#[test]
fn the_reason_is_said_as_soon_as_it_is_sure() {
    let one = Counts { seen: 1, ..NOTHING };
    for (counts, millis, text) in [
        (NOTHING, 3000, "No game client is running."),
        (one, 8000, "The reader knows no character yet."),
        (
            Counts {
                no_character: 1,
                ..one
            },
            8000,
            "no character is in the world yet",
        ),
        (
            Counts {
                unknown_build: 1,
                ..one
            },
            0,
            "does not know this build of the game",
        ),
        (Counts { refused: 1, ..one }, 0, "Windows did not let"),
        (Counts { stopped: 1, ..one }, 0, "stopped reading"),
        (
            // One of the two may still show a character.
            Counts {
                seen: 2,
                refused: 1,
                ..one
            },
            8000,
            "Windows did not let",
        ),
        (
            Counts {
                seen: 2,
                unknown_build: 1,
                no_character: 1,
                ..one
            },
            8000,
            "no character is in the world yet",
        ),
    ] {
        let pc = cold(counts);
        assert!(pc.command(Command::Characters));
        assert_eq!(
            pc.running.get(),
            Duration::from_millis(millis),
            "{counts:?}"
        );
        assert_eq!((pc.said(LOOKING), pc.said(text)), (1, 1), "{counts:?}");
        assert_eq!(pc.said.borrow().len(), 2);
    }
}

#[test]
fn no_game_client_must_be_seen_twice_in_a_row() {
    // A client that is seen in between starts the three seconds anew.
    let pc = cold(NOTHING);
    pc.at(2, |pc| {
        pc.has.borrow_mut().counts = Some(Counts { seen: 1, ..NOTHING });
    });
    pc.at(3, |pc| pc.has.borrow_mut().counts = Some(NOTHING));
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.running.get(), Duration::from_secs(6));
}

#[test]
fn a_reader_that_counts_nothing_is_waited_for_too() {
    let pc = cold(NOTHING);
    pc.has.borrow_mut().counts = None;
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.running.get(), Duration::from_secs(8));
    assert_eq!(pc.said("The reader knows no character yet."), 1);
}

#[test]
fn a_skipped_character_in_the_world_is_enough() {
    // The reader keeps nothing of a skipped one, so it will never be in the book.
    let pc = cold(Counts {
        seen: 1,
        read: 1,
        ..NOTHING
    });
    pc.change(|link| link.remember_skip(&[ALPHA]));
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.running.get(), Duration::ZERO);
    assert_eq!(pc.said("skipped, as the site said"), 1);

    let pc = cold(NOTHING);
    pc.change(|link| link.remember_skip(&[BRAVO]));
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.said("No game client is running."), 1);
    assert_eq!(pc.said("skipped, as the site said"), 1);
}

#[test]
fn the_other_commands_do_not_wait_and_say_the_same() {
    for command in [Command::Status, Command::Overview, Command::Preview] {
        let pc = cold(Counts {
            seen: 1,
            unknown_build: 1,
            ..NOTHING
        });
        let shows = command != Command::Preview;
        assert!(pc.command(command));
        assert_eq!(pc.running.get(), Duration::ZERO);
        let text = "This version of CCOmem does not know this build of the game";
        assert_eq!(pc.said(text), usize::from(shows));
    }
    // A reader that began to look a moment ago has not looked for clients yet.
    for command in [Command::Status, Command::Overview] {
        let pc = cold(NOTHING);
        assert!(pc.command(command));
        assert_eq!(pc.said("No game client is running."), 0);
    }
}
