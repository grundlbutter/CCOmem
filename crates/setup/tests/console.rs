//! The built setup program, started the way a person starts it who types its name at a
//! console.
//!
//! The program has no console of its own, so it has to find the one it was started from. No
//! pipe of a test shows whether it does. These tests use a console without a window and
//! Windows' own command shell, through the test kit of `ccomem-win-setup`.
//!
//! As everywhere in the tests, the program is started only with words that print and end.

#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ccomem_win_setup::is_elevated;
use ccomem_win_setup::testkit::{run_at_console, AtConsole, ConsoleRunError};

/// The program that cargo built for these tests.
const PROGRAM: &str = env!("CARGO_BIN_EXE_ccomem-setup");

/// No word that prints takes anywhere near this long.
const TIME_LIMIT: Duration = Duration::from_secs(60);

/// Runs the program at a console with these words. Gives nothing, after a printed line,
/// when this cannot be done on this PC without the shell reading a path as more than text.
fn at_console(words: &[&str], output_file: Option<&Path>) -> Option<AtConsole> {
    let first = words
        .first()
        .expect("a test never starts setup with no words");
    assert!(
        ["version", "payload", "plan", "help", "elevated"].contains(first),
        "a test must never start setup with {words:?}"
    );

    match run_at_console(Path::new(PROGRAM), words, output_file, TIME_LIMIT) {
        Ok(at_console) => Some(at_console),
        Err(ConsoleRunError::NotPlain) => {
            println!("skipped: a path of this build has a sign that the command shell reads");
            None
        }
        Err(error) => panic!("the program could not be run at a console: {error:?}"),
    }
}

/// A new folder for this test under cargo's folder for what tests make. It is emptied
/// first, in case an earlier run left something there.
fn folder_for(test: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("console-{test}"));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("a folder for the test");
    folder
}

fn version_line() -> String {
    format!("CCOmem setup {}", env!("CARGO_PKG_VERSION"))
}

#[test]
fn version_is_printed_at_the_console() {
    let Some(at_console) = at_console(&["version"], None) else {
        return;
    };

    assert_eq!(at_console.status, 0);
    assert!(
        at_console.shown.contains(&version_line()),
        "{:?}",
        at_console.shown
    );
}

#[test]
fn a_refusal_is_printed_at_the_console() {
    let Some(at_console) = at_console(&["help"], None) else {
        return;
    };

    assert_eq!(at_console.status, 2);
    assert!(
        at_console.shown.contains("The words were not understood."),
        "{:?}",
        at_console.shown
    );
    assert!(!at_console.shown.contains("CCOmem setup"));
}

#[test]
fn the_plan_is_printed_at_the_console() {
    let Some(at_console) = at_console(&["plan", "start=ask"], None) else {
        return;
    };

    assert_eq!(at_console.status, 0);
    for part in [
        "1. Ask Windows for administrator rights, once, unless setup was started with them.",
        "the service CCOmemReader",
        "\\CCOmem\\ccomem-reader.exe\" service --on-demand",
        "Remove the sign-in entry CCOmem of your Windows account, if there is one.",
    ] {
        assert!(at_console.shown.contains(part), "{:?}", at_console.shown);
    }
}

/// A person who sends the output into a file with `>` gets it in the file, and the console
/// does not show it as well.
#[test]
fn output_sent_to_a_file_is_in_the_file() {
    let folder = folder_for("file");
    let file = folder.join("out.txt");

    let Some(at_console) = at_console(&["version"], Some(&file)) else {
        return;
    };

    assert_eq!(at_console.status, 0);
    assert_eq!(
        fs::read_to_string(&file).expect("the file that the shell made"),
        format!("{}\n", version_line())
    );
    assert!(
        !at_console.shown.contains("CCOmem setup"),
        "{:?}",
        at_console.shown
    );
    let _ = fs::remove_dir_all(&folder);
}

/// With the output in a file, a refusal is still said at the console, where the person
/// sees it, and the file stays empty.
#[test]
fn a_refusal_is_said_beside_the_file() {
    let folder = folder_for("refusal");
    let file = folder.join("out.txt");

    let Some(at_console) = at_console(&["help"], Some(&file)) else {
        return;
    };

    assert_eq!(at_console.status, 2);
    assert_eq!(
        fs::read_to_string(&file).expect("the file that the shell made"),
        ""
    );
    assert!(
        at_console.shown.contains("The words were not understood."),
        "{:?}",
        at_console.shown
    );
    let _ = fs::remove_dir_all(&folder);
}

/// The words that setup starts itself with, typed by a person without administrator rights.
#[test]
fn a_step_of_setup_itself_is_refused_there() {
    if is_elevated().expect("Windows says whether this process has administrator rights") {
        println!("skipped: this test process has administrator rights");
        return;
    }

    let Some(at_console) = at_console(&["elevated", "uninstall"], None) else {
        return;
    };

    assert_eq!(at_console.status, 3);
    assert!(
        at_console
            .shown
            .contains("This step is started by setup itself."),
        "{:?}",
        at_console.shown
    );
}
