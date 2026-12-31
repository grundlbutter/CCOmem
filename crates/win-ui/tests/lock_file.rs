//! The lock file of the workspace, which Cargo writes: it says which crates from outside the
//! programs are built with. This crate brings `windows-sys` in, so it holds the rule for what
//! may come along.

use std::fs;
use std::path::Path;

/// The text between the quotes of a line `key = "text"`.
fn text_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.strip_prefix(key)?
        .strip_prefix(" = \"")?
        .strip_suffix('"')
}

/// The name and the version of every package that a lock file lists.
fn packages(lock: &str) -> Vec<(&str, &str)> {
    let mut packages = Vec::new();
    let mut name = None;
    for line in lock.lines() {
        if let Some(text) = text_of(line, "name") {
            name = Some(text);
        } else if let (Some(text), Some(of)) = (text_of(line, "version"), name.take()) {
            packages.push((of, text));
        }
    }
    packages
}

/// The first two numbers of a version.
fn major_and_minor(version: &str) -> Option<(u32, u32)> {
    let mut numbers = version.split('.').map(str::parse);
    Some((numbers.next()?.ok()?, numbers.next()?.ok()?))
}

/// `docs/DESIGN.md` section 2.1 allows no `windows-link` and no `windows-sys` above 0.60,
/// and gives the reason: the toolchain that the project is built with does not build them.
/// Cargo lists a crate even when another one asks for it only in a kind of build that nobody
/// makes here. `windows-targets` 0.53.5 asks for `windows-link` in that way, so the lock file
/// holds `windows-targets` at 0.53.2, which does not:
///
/// ```text
/// cargo update -p windows-targets --precise 0.53.2
/// ```
#[test]
fn the_lock_file_keeps_two_crates_out() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    let lock = fs::read_to_string(path).expect("the lock file can be read");

    let packages = packages(&lock);

    let versions_of = |name: &str| -> Vec<&str> {
        packages
            .iter()
            .filter(|(of, _)| *of == name)
            .map(|(_, version)| *version)
            .collect()
    };
    let windows_link = versions_of("windows-link");
    assert!(windows_link.is_empty(), "windows-link {windows_link:?}");
    let windows_sys = versions_of("windows-sys");
    assert_eq!(windows_sys.len(), 1, "{windows_sys:?}");
    for version in windows_sys {
        let numbers = major_and_minor(version).expect("a version starts with two numbers");
        assert!(numbers <= (0, 60), "windows-sys {version}");
    }
}

#[test]
fn a_lock_file_is_read_as_it_is_meant() {
    let lock = "\
version = 4

[[package]]
name = \"alpha\"
version = \"0.1.0\"
dependencies = [
 \"bravo\",
]

[[package]]
name = \"bravo\"
version = \"0.60.2\"
source = \"registry+charlie\"
";

    assert_eq!(packages(lock), [("alpha", "0.1.0"), ("bravo", "0.60.2")]);
    assert_eq!(text_of("name = \"alpha\"", "name"), Some("alpha"));
    assert_eq!(text_of("name = alpha", "name"), None);
    assert_eq!(text_of(" \"alpha\",", "name"), None);
    assert_eq!(major_and_minor("0.60.2"), Some((0, 60)));
    assert!(major_and_minor("0.61.0") > Some((0, 60)));
    assert!(major_and_minor("1.0.0") > Some((0, 60)));
    assert_eq!(major_and_minor("0"), None);
    assert_eq!(major_and_minor("one.two"), None);
}
