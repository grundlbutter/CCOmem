//! The workspace's lock file. Cargo writes it, and it says which crates from outside the
//! programs are built with. This crate is the one that brings `windows-sys` in, so the
//! rules for what may come along with it are held here.

use std::fs;
use std::path::Path;

/// One package of the lock file, as far as these tests look at it.
#[derive(Debug, Default)]
struct Package {
    name: String,
    version: String,
    source: Option<String>,
    checksum: Option<String>,
}

fn lock_file() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    fs::read_to_string(path).unwrap()
}

/// The text between the quotes of a line `key = "text"`.
fn text_of(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?.strip_prefix(" = \"")?;
    Some(rest.strip_suffix('"')?.to_string())
}

fn packages(lock: &str) -> Vec<Package> {
    let mut packages: Vec<Package> = Vec::new();
    for line in lock.lines() {
        if line == "[[package]]" {
            packages.push(Package::default());
        } else if let Some(package) = packages.last_mut() {
            if let Some(name) = text_of(line, "name") {
                package.name = name;
            } else if let Some(version) = text_of(line, "version") {
                package.version = version;
            } else if let Some(source) = text_of(line, "source") {
                package.source = Some(source);
            } else if let Some(checksum) = text_of(line, "checksum") {
                package.checksum = Some(checksum);
            }
        }
    }
    assert!(
        packages.iter().any(|package| package.name == "windows-sys"),
        "the lock file was not understood"
    );
    packages
}

/// The first two numbers of a version.
fn major_and_minor(version: &str) -> (u32, u32) {
    let mut numbers = version.split('.').map(|number| number.parse().unwrap());
    (numbers.next().unwrap(), numbers.next().unwrap())
}

/// An unbroken run of this many letters and digits is long enough to be a key.
const LONG: usize = 40;

/// The length of the longest unbroken run of letters, digits, `+`, `/`, `_` and `-`.
fn longest_run(line: &str) -> usize {
    let in_a_run =
        |character: char| character.is_ascii_alphanumeric() || "+/_-".contains(character);
    line.split(|character| !in_a_run(character))
        .map(str::len)
        .max()
        .unwrap_or(0)
}

/// Whether a text is what Cargo writes as the checksum of a crate: 64 hexadecimal digits.
fn is_checksum(text: &str) -> bool {
    text.len() == 64
        && text
            .chars()
            .all(|character| matches!(character, '0'..='9' | 'a'..='f'))
}

#[test]
fn no_crate_is_listed_that_does_not_build() {
    // The toolchain this project is built with builds neither `windows-link` nor a
    // `windows-sys` above 0.60. Cargo also lists a crate that another one asks for only in
    // a kind of build that nobody makes here. Then the crate that asks is held at a version
    // that does not ask, with `cargo update -p <crate> --precise <version>`. Today that is
    // `windows-targets`, held at 0.53.2.
    for package in packages(&lock_file()) {
        assert_ne!(package.name, "windows-link", "version {}", package.version);
        if package.name == "windows-sys" {
            assert!(
                major_and_minor(&package.version) <= (0, 60),
                "windows-sys {}",
                package.version
            );
        }
    }
}

#[test]
fn crates_come_from_one_registry() {
    let packages = packages(&lock_file());
    let mut registries: Vec<&str> = Vec::new();
    for package in &packages {
        match (&package.source, &package.checksum) {
            // A crate of this workspace.
            (None, None) => {}
            (Some(source), Some(checksum)) => {
                assert!(
                    source.starts_with("registry+"),
                    "{} comes from {source}",
                    package.name
                );
                assert!(is_checksum(checksum), "{}", package.name);
                if !registries.contains(&source.as_str()) {
                    registries.push(source);
                }
            }
            _ => panic!("{} has a source or a checksum, not both", package.name),
        }
    }
    assert_eq!(registries.len(), 1, "{registries:?}");
}

#[test]
fn the_only_long_runs_are_checksums() {
    // A long unbroken run of letters and digits in a file can be a key. This file has such
    // runs. Each one is the checksum that Cargo wrote for a crate of the registry, which
    // anybody can look up, on a line that holds nothing else. There is one for each crate
    // from outside and no other.
    let lock = lock_file();
    let mut checksums = 0;
    for line in lock.lines().filter(|line| longest_run(line) >= LONG) {
        let checksum = text_of(line, "checksum").unwrap_or_else(|| panic!("{line}"));
        assert!(is_checksum(&checksum), "{line}");
        checksums += 1;
    }
    let from_outside = packages(&lock)
        .iter()
        .filter(|package| package.source.is_some())
        .count();
    assert_eq!(checksums, from_outside);
}

#[test]
fn a_run_is_measured_as_it_is_meant() {
    assert_eq!(longest_run(""), 0);
    assert_eq!(longest_run("version = 4"), 7);
    assert_eq!(longest_run("a+b/c_d-e f"), 9);
    assert_eq!(longest_run(&"a".repeat(LONG)), LONG);
    let two_runs = format!("{}.{}", "a".repeat(LONG - 1), "b".repeat(LONG - 1));
    assert_eq!(longest_run(&two_runs), LONG - 1);
    assert!(is_checksum(&"0123456789abcdef".repeat(4)));
    assert!(!is_checksum(&"0123456789abcdef".repeat(3)));
    assert!(!is_checksum(&"0123456789ABCDEF".repeat(4)));
    assert_eq!(
        text_of("name = \"windows-sys\"", "name").unwrap(),
        "windows-sys"
    );
    assert_eq!(text_of("name = windows-sys", "name"), None);
    assert_eq!(text_of(" \"windows-sys\",", "name"), None);
    assert_eq!(major_and_minor("0.60.2"), (0, 60));
    assert!(major_and_minor("0.61.0") > (0, 60));
    assert!(major_and_minor("1.0.0") > (0, 60));
}
