//! What a last reader of the program and of its documents found, kept as tests.

mod common;

use ccomem_app::commands::{self, Command};
use ccomem_app::outside::{KeyStore, Outside, PcKey};
use ccomem_app::reader::Counts;
use ccomem_win_user::Error;
use common::agreed_to;
use common::pc::{Pc, ALPHA, BRAVO};
use std::fs;
use std::path::Path;

fn text(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(path)).unwrap();
    text.replace("\r\n", "\n")
}

/// The keys of the test's PC. Its key stays, for the test links with it again.
struct Keys<'a>(&'a Pc);

impl KeyStore for Keys<'_> {
    fn create(&self, name: &str) -> Result<Box<dyn PcKey>, Error> {
        KeyStore::create(self.0, name)
    }

    fn open(&self, name: &str) -> Result<Option<Box<dyn PcKey>>, Error> {
        KeyStore::open(self.0, name)
    }

    fn delete(&self, _: &str) -> Result<bool, Error> {
        Ok(true)
    }
}

/// The person deleted Alpha on the site, so the reader was told to keep Alpha away. Then they
/// unlink the PC and link it anew. `link.json` begins anew with that, and the reader's own list
/// does not: a yes at this PC must still be able to bring Alpha back.
#[test]
fn a_new_link_can_lift_an_old_skip() {
    let pc = Pc::new();
    let mut fresh = pc.link();
    pc.change(|link| link.remember_skip(&[ALPHA]));
    {
        let mut has = pc.has.borrow_mut();
        has.book.characters.clear();
        has.book.online.clear();
        // The reader reads the game client. It only keeps nothing of Alpha.
        has.counts = Some(Counts {
            seen: 1,
            read: 1,
            no_character: 0,
            unreadable: 0,
            listening: 1,
            unknown_build: 0,
            stopped: 0,
            refused: 0,
            elevated: 0,
            own_message: 1,
        });
    }
    let keys = Keys(&pc);
    let outside = Outside {
        keys: &keys,
        ..pc.outside()
    };
    assert!(commands::run(Command::Unlink, &outside, &pc.home()));
    // What linking writes: nobody allowed, nobody refused, nobody skipped.
    fresh.allowed.clear();
    pc.home().save_link(&fresh).unwrap();
    pc.attended.set(true);
    pc.typed.borrow_mut().extend(["yes", "yes", ""]);
    pc.command(Command::Characters);
    let said = pc.said.borrow().join("\n");
    assert_eq!(pc.has.borrow().unskipped, [ALPHA], "{said}");
}

/// Each skipped character comes back by its own yes, and a no leaves it away.
#[test]
fn an_old_skip_goes_by_a_yes_only() {
    let pc = Pc::new();
    let mut fresh = pc.link();
    let skipped = pc.folder.join("skipped.json");
    pc.change(|link| link.remember_skip(&[ALPHA, BRAVO]));
    let keys = Keys(&pc);
    let outside = Outside {
        keys: &keys,
        ..pc.outside()
    };
    assert!(commands::run(Command::Unlink, &outside, &pc.home()));
    assert!(skipped.exists());
    fresh.allowed.clear();
    pc.home().save_link(&fresh).unwrap();
    pc.attended.set(true);
    pc.typed.borrow_mut().extend(["never", "yes", ""]);
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.has.borrow().unskipped, [BRAVO]);
    assert_eq!(pc.link().allowed, [BRAVO]);
    let kept = fs::read_to_string(&skipped).unwrap();
    assert!(
        kept.contains("1000001") && !kept.contains("1000002"),
        "{kept}"
    );
    // The person changes their mind about the other one, and the list is empty.
    pc.typed.borrow_mut().extend(["1", "yes", ""]);
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.has.borrow().unskipped, [BRAVO, ALPHA]);
    assert!(!skipped.exists());
}

/// Without a new link too: the reader keeps such a character from the person's own Home Assistant.
#[test]
fn an_old_skip_goes_without_a_link_too() {
    let pc = Pc::new();
    let skipped = pc.folder.join("skipped.json");
    pc.change(|link| link.remember_skip(&[ALPHA, BRAVO]));
    let keys = Keys(&pc);
    let outside = Outside {
        keys: &keys,
        ..pc.outside()
    };
    assert!(commands::run(Command::Unlink, &outside, &pc.home()));
    pc.answer_notice(agreed_to("cco.ccoverwatch.com"));
    // Nobody is there to answer: nothing changes.
    assert!(!pc.command(Command::Characters));
    assert!(pc.has.borrow().unskipped.is_empty());
    pc.attended.set(true);
    pc.typed.borrow_mut().extend(["no", "yes"]);
    assert!(pc.command(Command::Characters));
    let said = pc.said.borrow().join("\n");
    assert_eq!(pc.has.borrow().unskipped, [BRAVO], "{said}");
    let kept = fs::read_to_string(&skipped).unwrap();
    assert!(
        kept.contains("1000001") && !kept.contains("1000002"),
        "{kept}"
    );
    pc.typed.borrow_mut().extend(["yes"]);
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.has.borrow().unskipped, [BRAVO, ALPHA]);
    assert!(!skipped.exists());
    // And then there is nothing to ask about: the PC is not linked, and that is all.
    assert!(!pc.command(Command::Characters));
}

/// An address in square brackets is no name for the notice, wherever it was written.
#[test]
fn a_nameless_site_is_told_at_once() {
    for command in [Command::Link { site: None }, Command::Consent] {
        let pc = Pc::new();
        pc.home().remove_link().unwrap();
        fs::write(
            pc.folder.join("settings.json"),
            r#"{"site": "http://[::1]:8500"}"#,
        )
        .unwrap();
        assert!(!pc.command(command));
        let said = pc.said.borrow().join("\n");
        assert!(said.contains("A site has a name."), "{said}");
        assert!(!said.contains("Read the notice first"), "{said}");
    }
}

/// With several clients, the sentence about an unknown build says how many it is about.
#[test]
fn status_counts_the_unknown_clients() {
    let pc = Pc::new();
    assert!(pc.command(Command::Status));
    let said = pc.said.borrow().join("\n");
    assert!(
        said.contains("Game clients of an unknown build: 1 of 2."),
        "{said}"
    );
}

/// Prose is wrapped at 110 characters, in the points of a list as well. Only code blocks and
/// tables may be longer. In a list, a code block stands further in than the text of the point.
#[test]
fn the_points_of_a_list_are_wrapped_too() {
    for path in ["README.md", "docs/DESIGN.md", "docs/LOCAL-API.md"] {
        let mut in_point = false;
        for (at, line) in text(path).lines().enumerate() {
            let digits = line.trim_start_matches(|letter: char| letter.is_ascii_digit());
            if digits.len() < line.len() && digits.starts_with(". ") {
                in_point = true;
            } else if !line.starts_with(' ') {
                in_point = false;
            }
            let long = line.chars().count() > 110;
            assert!(!(in_point && long), "{path}:{}", at + 1);
        }
    }
}

/// The tests open only the stand-in games that they started, and the page that a stranger builds
/// from must not tell them otherwise.
#[test]
fn no_test_opens_the_real_game() {
    let page = text("docs/BUILDING.md");
    let page = page.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(!page.contains("opens each one the way the reader would"));
}
