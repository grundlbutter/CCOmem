//! The rules for the script that builds a release and for the two workflows on GitHub, held by
//! reading the files as text. Only the script that tries setup is started, where it must refuse.

use std::fs;
use std::path::Path;
use std::process::Command;

const CI: &str = ".github/workflows/ci.yml";
const RELEASE: &str = ".github/workflows/release.yml";
const SCRIPT: &str = "tools/build-release.ps1";
const TRIAL: &str = "tools/try-setup/try-setup.ps1";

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

/// CI runs the three checks in the same words as the script, and in another job the script
/// itself. The tests have one word more there: they all run, also after one has failed. Then the
/// run fails all the same.
#[test]
fn ci_runs_what_the_script_runs() {
    let (ci, script) = (text(CI), text(SCRIPT));
    let jobs = jobs(&ci);
    let names: Vec<&str> = jobs.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["check", "setup"]);
    let (check, setup) = (&jobs[0].1, &jobs[1].1);
    let of_ci: Vec<String> = check
        .iter()
        .filter_map(|line| line.split_once(r#"cargo "+$env:TOOLCHAIN" "#))
        .map(|(_, words)| words.split_once(" 2>&1").map_or(words, |(words, _)| words))
        .map(|words| words.replace(" --no-fail-fast", ""))
        .collect();
    let has = |lines: &[&str], text: &str| lines.iter().any(|line| line.contains(text));
    assert!(has(check, "$status = $LASTEXITCODE") && has(check, "exit $status"));
    let checks: Vec<String> = lines(&script)
        .into_iter()
        .filter_map(|line| line.strip_prefix("Invoke-Cargo @("))
        .filter(|line| !line.starts_with("'build'"))
        .map(|line| line.trim_end_matches(')').replace(['\'', ','], ""))
        .collect();
    assert_eq!(checks.len(), 3);
    assert_eq!(of_ci, checks);
    assert!(has(setup, r"tools\build-release.ps1 -SkipChecks"));
}

/// What was just built is installed for real on GitHub's machine, and the trial refuses to start
/// on any other: it makes accounts, and it removes the CCOmem that is there.
#[test]
fn setup_is_tried_only_on_a_throw_away_pc() {
    let ci = text(CI);
    let jobs = jobs(&ci);
    let at = |words: &str| jobs[1].1.iter().position(|line| line.contains(words));
    let built = at(r"tools\build-release.ps1").expect("the build");
    let tried = at(r"tools\try-setup\try-setup.ps1 -Setup target\release-out\ccomem-setup.exe");
    assert!(built < tried.expect("the trial"));

    let trial = text(TRIAL);
    let trial = lines(&trial);
    let asks =
        "if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {";
    let asked = trial.iter().position(|line| *line == asks).expect(asks);
    assert_eq!(trial[asked + 2..asked + 4], ["exit 1", "}"]);
    // Nothing stands before that but the two words the script is given and how it takes errors.
    assert_eq!(
        trial[..asked],
        [
            "param(",
            "[Parameter(Mandatory = $true)] [string] $Setup,",
            "[Parameter(Mandatory = $true)] [string] $StandIn",
            ")",
            "Set-StrictMode -Version 2.0",
            "$ErrorActionPreference = 'Stop'",
        ]
    );

    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(TRIAL);
    let ended = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(file)
        .args(["-Setup", "nothing.exe", "-StandIn", "nowhere"])
        .env_remove("GITHUB_ACTIONS")
        .output()
        .expect("start Windows PowerShell");
    assert_eq!(ended.status.code(), Some(1));
    let said = String::from_utf8_lossy(&ended.stdout);
    assert!(said.contains("Nothing was done."), "{said}");
}

/// What the script puts into a release was built by that very run: no build goes to a folder
/// that a setting names, or to one that holds something from before, and the finished setup
/// program is asked what it carries.
#[test]
fn a_release_holds_what_was_just_built() {
    let script = text(SCRIPT);
    let script = lines(&script);
    let with = |words: &str| {
        let found = script.iter().filter(|line| line.contains(words));
        found.copied().collect::<Vec<_>>()
    };
    assert_eq!(
        with("'build',"),
        [
            "Invoke-Cargo (@('build', '--release', '--locked', '--target-dir', $Building, \
          '--target', $BuildFor) + $Words)"
        ]
    );
    assert_eq!(with("Invoke-Build @(").len(), 3);
    assert_eq!(
        with("$Building ="),
        ["$Building = New-EmptyFolder 'release-build'"]
    );
    assert_eq!(
        with("$built ="),
        [r#"$built = Join-Path $Building "$BuildFor\release""#]
    );
    let at = |words: &str| script.iter().position(|line| line.contains(words));
    let order = [
        "Assert-NoOutsideSettings",
        "$Building = New-EmptyFolder",
        "Invoke-Build @(",
        "$carries = Get-CarriedLines",
        "$carries -join",
        "Built from commit",
    ]
    .map(|words| at(words).unwrap_or_else(|| panic!("{words}")));
    assert!(order.is_sorted(), "{order:?}");
    // The first is where that function stands. It is called before anything is built.
    assert!(script[..order[1]].contains(&"Assert-NoOutsideSettings"));
    for name in [
        "CCOMEM_PAYLOAD",
        "RUSTC",
        "RUSTFLAGS",
        "BUILD",
        "PROFILE",
        "TARGET",
    ] {
        assert!(
            with("$Changing =").len() == 1 && at(name).is_some(),
            "{name}"
        );
    }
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
    // Only a release writes anything, and only one of its jobs may.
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

/// The jobs of a workflow: the name of each, and its lines without those that are only a comment.
fn jobs(text: &str) -> Vec<(&str, Vec<&str>)> {
    let mut jobs: Vec<(&str, Vec<&str>)> = Vec::new();
    let is_comment = |line: &&str| line.trim_start().starts_with('#');
    for line in below(text, "jobs:")
        .into_iter()
        .filter(|line| !is_comment(line))
    {
        let is_name = line.starts_with("  ") && !line.starts_with("   ");
        match (is_name, jobs.last_mut()) {
            (true, _) => jobs.push((line.trim().trim_end_matches(':'), Vec::new())),
            (false, Some((_, lines))) => lines.push(line.trim()),
            (false, None) => panic!("a line before the first job: {line}"),
        }
    }
    jobs
}

/// What is built runs the build scripts of packages from outside. So the job that builds may
/// write nothing, and the one that may write runs nothing of the repository.
#[test]
fn the_job_that_may_write_builds_nothing() {
    let release = text(RELEASE);
    let jobs = jobs(&release);
    let names: Vec<&str> = jobs.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["build", "draft"]);
    let (build, draft) = (&jobs[0].1, &jobs[1].1);
    let has = |lines: &[&str], text: &str| lines.iter().any(|line| line.contains(text));

    assert!(has(build, "contents: read") && !has(build, "write"));
    assert!(has(build, "actions/checkout@") && has(build, "persist-credentials: false"));
    assert!(has(build, r"tools\build-release.ps1"));
    assert!(!has(build, "GH_TOKEN") && !has(build, "gh release"));

    assert!(has(draft, "contents: write") && has(draft, "needs: build"));
    for never in [
        "checkout",
        "cargo",
        "rustup",
        r"tools\",
        "tools/",
        ".ps1",
        r"target\",
        "target/",
        "powershell",
        "Invoke-Expression",
        "Start-Process",
    ] {
        assert!(!has(draft, never), "the job that may write holds {never}");
    }
    // It starts one program, and that is GitHub's own.
    let starts = |line: &&&str| line.starts_with("& ") || line.starts_with("gh ");
    assert_eq!(draft.iter().filter(starts).count(), 1);
    // The sums are compared before anything is made of the files.
    let at = |text: &str| draft.iter().position(|line| line.contains(text));
    assert!(at("actions/download-artifact@").unwrap() < at("Get-FileHash").unwrap());
    assert!(at("Get-FileHash").unwrap() < at("gh release create").unwrap());
}

/// The same two files, and no other, go from one job to the other and into the draft.
#[test]
fn two_files_go_from_job_to_job() {
    let release = text(RELEASE);
    let files = ["ccomem-setup.exe", "SHA256SUMS.txt"];
    let jobs = jobs(&release);
    let (build, draft) = (&jobs[0].1, &jobs[1].1);
    for file in files {
        assert!(build.contains(&format!("target/release-out/{file}").as_str()));
        assert!(draft
            .iter()
            .any(|line| line.contains(&format!(r"files\{file}"))));
    }
    assert!(build.contains(&"if-no-files-found: error"));
    assert_eq!(release.matches("name: release-files").count(), 2);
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
            // All of one major version.
            let known = ["checkout", "upload-artifact", "download-artifact"];
            let known = known.map(|name| format!("actions/{name}@v4"));
            assert!(known.contains(&action.trim().to_owned()), "{path}: {line}");
        }
    }
    assert_eq!(used, 5);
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
