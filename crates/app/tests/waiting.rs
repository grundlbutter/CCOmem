//! `ccomem characters` and `ccomem status` right after the reader began to
//! look: they ask again for a while, and then say what the reader saw.

mod common;

use ccomem_app::commands::Command;
use ccomem_app::reader::Counts;
use common::pc::{character, hold_as_app, Pc, ALPHA, BRAVO};
use serde_json::json;
use std::time::Duration;

const LOOKING: &str = "Looking at the game. This can take about 8 seconds.";

const NOTHING: Counts = Counts {
    seen: 0,
    read: 0,
    no_character: 0,
    unknown_build: 0,
    unreadable: 0,
    listening: 0,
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
fn a_late_character_is_waited_for() {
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
fn a_character_at_hand_is_not_waited_for() {
    let pc = Pc::new();
    assert!(pc.command(Command::Characters));
    assert_eq!((pc.running.get(), pc.said(LOOKING)), (Duration::ZERO, 0));
}

#[test]
fn a_reason_is_said_once_it_is_sure() {
    let one = Counts { seen: 1, ..NOTHING };
    for (counts, millis, text) in [
        (NOTHING, 3000, "No game client is running."),
        (one, 8000, "The reader cannot read the game client yet."),
        (
            Counts {
                unreadable: 1,
                ..one
            },
            8000,
            "The reader cannot read the game client yet.",
        ),
        (
            Counts { read: 1, ..one },
            8000,
            "The reader knows no character yet.",
        ),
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
fn no_game_client_must_be_seen_twice() {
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
fn without_counts_it_waits_too() {
    let pc = cold(NOTHING);
    pc.has.borrow_mut().counts = None;
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.running.get(), Duration::from_secs(8));
    assert_eq!(pc.said("The reader knows no character yet."), 1);
}

#[test]
fn a_skipped_character_is_enough() {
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
fn status_waits_for_the_first_look() {
    let pc = cold(NOTHING);
    pc.at(1, |pc| {
        pc.has.borrow_mut().counts = Some(Counts { seen: 1, ..NOTHING });
    });
    // It is read before the reader has found the game's messages.
    pc.at(3, |pc| {
        appears(pc);
        pc.has.borrow_mut().counts = Some(Counts {
            seen: 1,
            read: 1,
            ..NOTHING
        });
    });
    assert!(pc.command(Command::Status));
    assert_eq!(pc.running.get(), Duration::from_secs(3));
    assert_eq!((pc.has.borrow().connects, pc.said(LOOKING)), (1, 1));
    let not_heard = "The reader hears the game's messages only while CCOmem runs.";
    let to_start = "the Treasure Bank and the Compose Bank. To start it: ccomem start";
    for text in [
        "The reader counts: seen: 1, read: 1, without a character in the world: 0,",
        "whose messages it hears: 0, confirmed by the server",
        not_heard,
        to_start,
        "Characters: sent: 1, never sent: 0, waiting for your answer: 0.",
    ] {
        assert_eq!(pc.said(text), 1, "{text}: {:?}", pc.said.borrow());
    }

    // While the app runs, the reader goes on looking for them.
    let yet = "The reader does not hear every game client yet, which can take a minute or two.";
    let app = hold_as_app(&pc.home());
    pc.said.borrow_mut().clear();
    assert!(pc.command(Command::Status));
    assert_eq!((pc.said(not_heard), pc.said(yet)), (0, 1));
    drop(app);

    // Who has nothing to send yet is not told to start the app.
    let site_only = cold(Counts {
        seen: 1,
        read: 1,
        ..NOTHING
    });
    appears(&site_only);
    site_only.without_link();
    assert!(site_only.command(Command::Status));
    assert_eq!(
        (site_only.said(not_heard), site_only.said(to_start)),
        (1, 0)
    );

    // Nor is one whose link the site has ended: the app would end at once.
    let ended = Pc::new();
    ended.door().standing["linked"] = json!(false);
    assert!(!ended.run(180));
    ended.has.borrow_mut().counts = Some(Counts {
        seen: 1,
        read: 1,
        ..NOTHING
    });
    ended.said.borrow_mut().clear();
    assert!(ended.command(Command::Status));
    assert_eq!((ended.said(not_heard), ended.said(to_start)), (1, 0));

    // All that there is to know is known: nothing to wait for, and nothing missing.
    pc.has.borrow_mut().counts = Some(Counts {
        seen: 1,
        read: 1,
        listening: 1,
        own_message: 1,
        ..NOTHING
    });
    pc.said.borrow_mut().clear();
    assert!(pc.command(Command::Status));
    assert_eq!(pc.running.get(), Duration::from_secs(3));
    assert_eq!((pc.said(LOOKING), pc.said(not_heard)), (0, 0));
}

#[test]
fn status_tells_of_a_client_not_read() {
    // One is read. What is wrong with the other one is said all the same.
    let two = Counts {
        seen: 2,
        read: 1,
        listening: 1,
        ..NOTHING
    };
    for (counts, text) in [
        (Counts { refused: 1, ..two }, "Windows did not let"),
        (Counts { stopped: 1, ..two }, "stopped reading"),
        (
            Counts {
                unreadable: 1,
                ..two
            },
            "The reader cannot read the game client yet.",
        ),
        (
            Counts {
                unknown_build: 1,
                ..two
            },
            "Game clients of an unknown build: 1 of 2.",
        ),
    ] {
        let pc = cold(counts);
        appears(&pc);
        assert!(pc.command(Command::Status));
        for text in [text, "Reader: it runs. Game clients: 2, with"] {
            assert_eq!(pc.said(text), 1, "{counts:?}: {:?}", pc.said.borrow());
        }
        // `ccomem characters` would say nothing of it, for a character is known already. And it
        // needs a link.
        assert_eq!(pc.said("ccomem characters"), 0, "{counts:?}");
        let again = usize::from(counts.unknown_build == 0);
        assert_eq!(pc.said("then: ccomem status"), again, "{counts:?}");
    }
    // A client at its login screen is as it should be.
    let pc = cold(Counts {
        no_character: 1,
        ..two
    });
    appears(&pc);
    assert!(pc.command(Command::Status));
    assert_eq!(pc.said("The reader c"), 1, "{:?}", pc.said.borrow());
    assert_eq!(pc.said("no character is in the world yet"), 0);
}

#[test]
fn status_waits_only_as_long_as_it_helps() {
    let one = Counts { seen: 1, ..NOTHING };
    for (counts, seconds, text) in [
        (NOTHING, 3, "No game client is running."),
        // A client that was seen and not looked at, and one that made no sense yet.
        (one, 8, "cannot read the game client yet"),
        (
            Counts {
                unreadable: 1,
                ..one
            },
            8,
            "cannot read the game client yet",
        ),
        (
            Counts {
                no_character: 1,
                ..one
            },
            0,
            "no character is in the world yet",
        ),
        (Counts { refused: 1, ..one }, 0, "Windows did not let"),
        (Counts { stopped: 1, ..one }, 0, "stopped reading"),
    ] {
        let pc = cold(counts);
        assert!(pc.command(Command::Status));
        assert_eq!(pc.running.get(), Duration::from_secs(seconds), "{counts:?}");
        assert_eq!(pc.said(text), 1, "{counts:?}: {:?}", pc.said.borrow());
    }
}

#[test]
fn an_unknown_build_is_said_by_its_numbers() {
    let pc = cold(Counts {
        seen: 1,
        unknown_build: 1,
        ..NOTHING
    });
    assert!(pc.command(Command::Status));
    let text = "Its numbers, for a report: 00556666 00778888.";
    assert_eq!(pc.said(text), 1, "{:?}", pc.said.borrow());
    assert_eq!(pc.said("for a report"), 1, "the known one has no report");
}

#[test]
fn the_other_commands_do_not_wait() {
    for command in [Command::Overview, Command::Preview] {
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
    // A reader that began to look a moment ago has not looked for clients yet, or has not
    // read the one that it saw.
    for counts in [NOTHING, Counts { seen: 1, ..NOTHING }] {
        let pc = cold(counts);
        assert!(pc.command(Command::Overview));
        assert_eq!(pc.said("No game client is running."), 0);
        assert_eq!(pc.said("cannot read the game client yet"), 0);
        assert_eq!(pc.running.get(), Duration::ZERO);
    }
}
