//! Runs the built program `ccomem` and looks at what it says.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

/// Tells Windows to give the started program no console window of its own.
const NO_WINDOW: u32 = 0x0800_0000;

/// Runs the program with these words. Nobody can type into it. Only commands
/// that touch no file and no key are run here.
fn run(words: &[&str]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_ccomem"))
        .args(words)
        .stdin(Stdio::null())
        .creation_flags(NO_WINDOW)
        .output()
        .unwrap();
    assert_eq!(output.stderr, b"");
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

#[test]
fn ccomem_says_its_version() {
    let expected = format!("CCOmem {}\n", ccomem_app::version());
    assert_eq!(run(&[]), (Some(0), expected));
}

#[test]
fn a_command_of_a_later_build_says_so() {
    let text = String::from("This command is not in this build yet.\n");
    for words in [&["consent"][..], &["ha", "setup"], &["raw", "on"]] {
        assert_eq!(run(words), (Some(1), text.clone()));
    }
}

#[test]
fn a_word_that_is_no_command_is_told() {
    let (code, text) = run(&["unlink", "\u{1b}[31m"]);
    assert_eq!(code, Some(2));
    assert!(text.starts_with("This is not a command."), "{text}");
    assert!(!text.contains('\u{1b}'));
}
