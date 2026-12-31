//! The rules for the script that builds a release and for the two workflows on GitHub, held by
//! reading the files as text. Nothing is started here.

use std::fs;
use std::path::Path;

const CI: &str = ".github/workflows/ci.yml";
const RELEASE: &str = ".github/workflows/release.yml";
const SCRIPT: &str = "tools/build-release.ps1";

/// A file of the repository, by its path from the workspace's folder.
fn text(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::read_to_string(root.join(path))
        .unwrap_or_else(|error| panic!("{path}: {error}"))
        .replace("\r\n", "\n")
}

/// Every workflow there is, so that a new one is held to the same rules.
fn workflows() -> Vec<(String, String)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
    let names = fs::read_dir(folder).expect("the folder of the workflows");
    let names = names.map(|entry| entry.expect("an entry").file_name());
    names
        .map(|name| format!(".github/workflows/{}", name.to_string_lossy()))
        .map(|path| (path.clone(), text(&path)))
        .collect()
}

/// The lines without those that are only a comment, each without the space around it.
fn lines(text: &str) -> Vec<&str> {
    let lines = text.lines().map(str::trim);
    lines
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// The words of a toolchain that a text names: what Rust calls `<channel>-<target>`.
fn toolchains(text: &str) -> Vec<&str> {
    let outside = |letter: char| !(letter.is_ascii_alphanumeric() || "-_.".contains(letter));
    text.split(outside)
        .filter(|word| word.contains("-pc-windows-"))
        .collect()
}

/// The lines below a key that stands at the very left, up to the next such key.
fn below<'a>(text: &'a str, key: &str) -> Vec<&'a str> {
    text.lines()
        .skip_while(|line| *line != key)
        .skip(1)
        .take_while(|line| line.is_empty() || line.starts_with(' '))
        .filter(|line| !line.trim().is_empty())
        .collect()
}

#[test]
fn one_toolchain_everywhere() {
    let script = text(SCRIPT);
    let named = toolchains(&script);
    assert_eq!(named, ["stable-x86_64-pc-windows-gnu"]);
    for path in [CI, RELEASE] {
        assert_eq!(toolchains(&text(path)), named, "{path}");
    }
}

#[test]
fn no_cargo_call_leaves_the_toolchain_out() {
    let script = text(SCRIPT);
    let calls: Vec<&str> = lines(&script)
        .into_iter()
        .filter(|line| line.starts_with("& cargo"))
        .collect();
    assert_eq!(calls, [r#"& cargo "+$Toolchain" @Words"#]);
    for (path, text) in workflows() {
        for line in lines(&text) {
            if line.contains("cargo ") {
                assert!(
                    line.contains(r#"cargo "+$env:TOOLCHAIN" "#),
                    "{path}: {line}"
                );
            }
        }
    }
}

/// CI runs the three checks in the same words as the script, and then the script.
#[test]
fn ci_runs_what_the_script_runs() {
    let (ci, script) = (text(CI), text(SCRIPT));
    let of_ci: Vec<String> = lines(&ci)
        .into_iter()
        .filter_map(|line| line.strip_prefix(r#"- run: cargo "+$env:TOOLCHAIN" "#))
        .map(str::to_owned)
        .collect();
    let checks: Vec<String> = lines(&script)
        .into_iter()
        .filter_map(|line| line.strip_prefix("Invoke-Cargo @("))
        .filter(|line| !line.starts_with("'build'"))
        .map(|line| line.trim_end_matches(')').replace(['\'', ','], ""))
        .collect();
    assert_eq!(checks.len(), 3);
    assert_eq!(of_ci, checks);
    assert!(ci.contains(r"tools\build-release.ps1 -SkipChecks"));
}

#[test]
fn a_release_is_a_draft_made_by_a_person() {
    let release = text(RELEASE);
    let triggers: Vec<&str> = below(&release, "on:")
        .into_iter()
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
        .collect();
    assert_eq!(triggers, ["  workflow_dispatch:"]);
    let words: Vec<&str> = release.split_whitespace().collect();
    assert_eq!(words.iter().filter(|word| **word == "--draft").count(), 1);
    assert_eq!(release.matches("gh release").count(), 1);
    assert!(release.contains("gh release create "));
    // Without -SkipChecks: a draft holds what passed the checks.
    assert!(!release.contains("-SkipChecks"));
    // Only a release writes anything, and only its one job may.
    assert!(release.contains("\npermissions: {}\n"));
    for (path, text) in workflows() {
        let writes = lines(&text)
            .into_iter()
            .filter(|line| line.contains(": write"))
            .collect::<Vec<_>>();
        let expected: &[&str] = match path == RELEASE {
            true => &["contents: write"],
            false => &[],
        };
        assert_eq!(writes, expected, "{path}");
    }
}

#[test]
fn only_actions_of_github_itself() {
    let mut used = 0;
    for (path, text) in workflows() {
        for line in lines(&text) {
            let Some((_, action)) = line.split_once("uses:") else {
                continue;
            };
            used += 1;
            assert!(action.trim().starts_with("actions/"), "{path}: {line}");
        }
    }
    assert_eq!(used, 2);
}

#[test]
fn no_secret_is_named() {
    for (path, text) in workflows() {
        let text = text.to_lowercase();
        let rest = text.replace("secrets.github_token", "");
        assert!(!rest.contains("secrets"), "{path}");
    }
}

/// What a person typed reaches a command as a value, never as a part of its text.
#[test]
fn what_was_typed_is_only_a_value() {
    for (path, text) in workflows() {
        for line in lines(&text).iter().filter(|line| line.contains("${{")) {
            let value = [
                "VERSION: ${{ inputs.version }}",
                "GH_TOKEN: ${{ github.token }}",
            ];
            assert!(value.contains(line), "{path}: {line}");
        }
    }
}
