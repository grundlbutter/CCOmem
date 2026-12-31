//! The promise this crate makes about rights, held against its own source: a game client is
//! opened with one of two sets of rights and with no other, and nothing in the crate can
//! change another process.

use ccomem_win_read::{ACCESS_LIMITED_QUERY_AND_READ, ACCESS_QUERY_AND_READ};
use std::fs;
use std::path::Path;

/// Every source file of the reader and of the parts it is built from, as (path, text).
fn sources_of_the_reader() -> Vec<(String, String)> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut folders = ["reader", "core", "win-read"]
        .map(|name| crates.join(name).join("src"))
        .to_vec();
    let mut sources = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let text = fs::read_to_string(&path).unwrap();
                sources.push((path.display().to_string(), text));
            }
        }
    }
    for name in ["main.rs", "ring.rs", "game.rs"] {
        assert!(
            sources.iter().any(|(path, _)| path.ends_with(name)),
            "{name}"
        );
    }
    sources
}

/// Every source file of the crate, as (name, text).
fn sources() -> Vec<(String, String)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sources = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        assert!(path.is_file(), "a folder in src: read it here too");
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        sources.push((name, fs::read_to_string(path).unwrap()));
    }
    assert!(sources.iter().any(|(name, _)| name == "lib.rs"));
    sources
}

/// Every word of the text: a run of letters, digits and underscores.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
        .filter(|word| !word.is_empty())
}

#[test]
fn the_rights_are_these_two_numbers() {
    assert_eq!(ACCESS_QUERY_AND_READ, 0x0410);
    assert_eq!(ACCESS_LIMITED_QUERY_AND_READ, 0x1010);
}

#[test]
fn no_other_right_is_named() {
    // Windows' names for the rights on a process all start with `PROCESS_`. The crate may
    // name three of them: to ask, to ask less, and to read memory.
    let allowed = [
        "PROCESS_QUERY_INFORMATION",
        "PROCESS_QUERY_LIMITED_INFORMATION",
        "PROCESS_VM_READ",
        // Not a right: the form in which the path of the image file is asked for.
        "PROCESS_NAME_WIN32",
    ];
    for (name, text) in sources() {
        for word in words(&text).filter(|word| word.starts_with("PROCESS_")) {
            assert!(allowed.contains(&word), "{name} names {word}");
        }
        // Nor may another right be written as a number. Rights are written in base 16,
        // and the only numbers in base 16 in the crate are the two sets themselves. The
        // file of the pipe has one more, and that is no right on a process: it is what a
        // signed-in user may do with a pipe, and tests/pipe.rs holds the text it stands in.
        let numbers: &[&str] = if name == "pipe.rs" {
            &["0x12008b"]
        } else {
            &["0x0410", "0x1010"]
        };
        for word in words(&text).filter(|word| word.starts_with("0x")) {
            assert!(numbers.contains(&word), "{name} holds {word}");
        }
    }
}

#[test]
fn a_process_is_opened_in_one_place() {
    let calls: Vec<(String, String)> = sources()
        .into_iter()
        .flat_map(|(name, text)| {
            let lines: Vec<String> = text
                .lines()
                .filter(|line| line.contains("OpenProcess("))
                .map(|line| line.trim().to_string())
                .collect();
            lines.into_iter().map(move |line| (name.clone(), line))
        })
        .collect();
    // One call, and the rights it asks for come from the type that has the two sets only.
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(
        calls[0].1.contains("OpenProcess(access.rights(), 0, pid)"),
        "{calls:?}"
    );
}

#[test]
fn nothing_can_change_another_process() {
    // The Windows calls and names with which a program writes to another process, starts
    // a thread in it, copies a handle, debugs, switches a privilege on, or sends keys and
    // clicks.
    let never = [
        "WriteProcessMemory",
        "VirtualAllocEx",
        "VirtualProtectEx",
        "VirtualFreeEx",
        "CreateRemoteThread",
        "CreateRemoteThreadEx",
        "QueueUserAPC",
        "SetThreadContext",
        "SuspendThread",
        "OpenThread",
        "TerminateProcess",
        "DuplicateHandle",
        "DebugActiveProcess",
        "AdjustTokenPrivileges",
        "LookupPrivilegeValueW",
        "SeDebugPrivilege",
        "SE_DEBUG_NAME",
        "MAXIMUM_ALLOWED",
        "GENERIC_ALL",
        "SendInput",
        "keybd_event",
        "mouse_event",
        "PostMessageA",
        "PostMessageW",
        "SendMessageA",
        "SendMessageW",
        "SetCursorPos",
    ];
    for (name, text) in sources_of_the_reader() {
        for word in words(&text) {
            assert!(!never.contains(&word), "{name} names {word}");
        }
    }
}
