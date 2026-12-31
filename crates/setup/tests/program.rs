//! The built setup program, started with words that print and end.
//!
//! No test starts the program with words that open a window or lead to a question from
//! Windows: never with no words, and never with a first word of `--no-service`, `uninstall`
//! or `raw`. [`run`] refuses such words before anything is started. The words that setup
//! starts itself with are used only while this test process has no administrator rights:
//! then the program refuses them at once.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ccomem_setup::carried::carried;
use ccomem_setup::machine::facts_of_this_pc;
use ccomem_setup::plan::plan;
use ccomem_setup::sentences::carried_line;
use ccomem_setup::status::Status;
use ccomem_setup::words::Choice;
use ccomem_win_setup as win;
use ccomem_win_setup::is_elevated;

/// The program that cargo built for these tests.
const PROGRAM: &str = env!("CARGO_BIN_EXE_ccomem-setup");

/// No word that prints takes anywhere near this long.
const TIME_LIMIT: Duration = Duration::from_secs(60);

/// How the program ended, and what it printed.
#[derive(Debug, PartialEq, Eq)]
struct Ended {
    status: Option<i32>,
    output: String,
    error_output: String,
}

/// Whether these are words that open a window in the finished program. A first word that
/// only looks like one of them counts as well.
fn opens_a_window(words: &[&str]) -> bool {
    let Some(first) = words.first() else {
        return true;
    };
    let first = first.to_lowercase();
    ["no-service", "uninstall", "raw"]
        .iter()
        .any(|word| first.contains(word))
}

/// Whether these are words that setup starts itself with, or look like them. With
/// administrator rights such words would do their work, so then no test may use them.
fn is_a_step_of_setup_itself(words: &[&str]) -> bool {
    words
        .first()
        .is_some_and(|first| first.to_lowercase().contains("elevated"))
}

/// Whether this test process has administrator rights. Some machines that run tests do.
fn has_rights() -> bool {
    static HAS_RIGHTS: OnceLock<bool> = OnceLock::new();
    *HAS_RIGHTS.get_or_init(|| {
        is_elevated().expect("Windows says whether this process has administrator rights")
    })
}

/// Starts the program with these words, with no input, and waits for its end.
fn run(words: &[&str]) -> Ended {
    run_with(words, |_| {})
}

/// The same, after the caller changed how the program is started.
fn run_with(words: &[&str], change: impl FnOnce(&mut Command)) -> Ended {
    assert!(
        !opens_a_window(words),
        "a test must never start setup with {words:?}"
    );
    assert!(
        !(is_a_step_of_setup_itself(words) && has_rights()),
        "with administrator rights a test must not start setup with {words:?}"
    );
    let mut command = Command::new(PROGRAM);
    command
        .args(words)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    change(&mut command);
    let mut child = command.spawn().expect("the program starts");

    // Both outputs are read while the program runs, so that it never waits for a reader.
    // An output that the caller sent somewhere else reads as empty here.
    let output = read_in_the_background(child.stdout.take());
    let error_output = read_in_the_background(child.stderr.take());

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("the program can be waited for") {
            break status;
        }
        if started.elapsed() > TIME_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("setup did not end in time with {words:?}");
        }
        thread::sleep(Duration::from_millis(5));
    };

    Ended {
        status: status.code(),
        output: output.join().expect("the reader of the output ends"),
        error_output: error_output
            .join()
            .expect("the reader of the error output ends"),
    }
}

/// Reads a pipe to its end on a thread of its own, as text.
fn read_in_the_background(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut pipe) = pipe {
            pipe.read_to_string(&mut text)
                .expect("what the program prints is text");
        }
        text
    })
}

/// What the program does when it ends with a status that is not "done": nothing on the
/// standard output, and the one sentence of the status on the error output.
fn ended_with(status: Status) -> Ended {
    Ended {
        status: Some(i32::from(status.code())),
        output: String::new(),
        error_output: format!("{}\n", status.sentence()),
    }
}

/// What the program does when it prints these lines and all is done.
fn printed(lines: &[String]) -> Ended {
    Ended {
        status: Some(0),
        output: lines.iter().map(|line| format!("{line}\n")).collect(),
        error_output: String::new(),
    }
}

/// The folder of the whole workspace: two above this package.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the package is two folders deep")
        .to_path_buf()
}

/// The version that the workspace gives all its packages, read from its `Cargo.toml`.
fn workspace_version() -> String {
    let text = fs::read_to_string(workspace().join("Cargo.toml")).expect("the workspace file");
    let (_, package) = text
        .split_once("[workspace.package]")
        .expect("the part about every package");
    let line = package
        .lines()
        .find(|line| line.starts_with("version"))
        .expect("the line of the version");
    let version = line.split('"').nth(1).expect("the version in quotes");
    assert!(
        version.split('.').count() == 3
            && version.split('.').all(|part| part.parse::<u32>().is_ok()),
        "{version:?}"
    );
    version.to_string()
}

#[test]
fn the_guard_knows_the_words_with_windows() {
    for words in [
        &[][..],
        &["--no-service"],
        &["uninstall"],
        &["raw", "on"],
        &["raw", "off"],
        &["UNINSTALL"],
        &["Raw", "on"],
        &["--no-service", "extra"],
        &["uninstall "],
        &["-no-service"],
    ] {
        assert!(opens_a_window(words), "{words:?}");
    }
    for words in [
        &["version"][..],
        &["payload"],
        &["plan", "--no-service"],
        &["elevated", "uninstall"],
        &["elevated", "raw", "on"],
        &["help"],
    ] {
        assert!(!opens_a_window(words), "{words:?}");
    }

    assert!(is_a_step_of_setup_itself(&["elevated", "uninstall"]));
    assert!(is_a_step_of_setup_itself(&["Elevated"]));
    assert!(!is_a_step_of_setup_itself(&["plan", "elevated"]));
    assert!(!is_a_step_of_setup_itself(&[]));
}

#[test]
fn version_prints_the_workspaces_version() {
    let ended = run(&["version"]);

    assert_eq!(
        ended,
        printed(&[format!("CCOmem setup {}", workspace_version())])
    );
}

/// A build that was given no folder of program files says that it carries none, and ends
/// with the status for that. A build that was given one prints a line for each file.
#[test]
fn payload_says_what_this_build_carries() {
    let ended = run(&["payload"]);

    if carried().is_empty() {
        assert_eq!(ended, ended_with(Status::NoFiles));
        assert_eq!(ended.status, Some(10));
        assert_eq!(
            ended.error_output,
            "This build of setup carries no program files.\n"
        );
    } else {
        let lines: Vec<String> = carried()
            .iter()
            .map(|file| carried_line(file.name, file.bytes.len(), &file.sha256))
            .collect();
        assert_eq!(ended, printed(&lines));
    }
}

/// Everything in one of the folders that an install would use, with the size of each file.
/// A folder that is missing, or that this test may not open, has nothing in it here.
fn listing(folder: &Path) -> Vec<(PathBuf, u64)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let size = entry.metadata().map_or(0, |about| about.len());
        found.push((entry.path(), size));
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            found.extend(listing(&entry.path()));
        }
    }
    found.sort();
    found
}

/// The plan is printed as numbered lines, with the real folders of this PC. Nothing in those
/// folders is another after it.
#[test]
fn plan_prints_numbered_lines() {
    let folders = [
        win::program_folder(),
        win::program_data_folder(),
        win::local_app_data_folder(),
    ]
    .map(|folder| folder.expect("Windows names it").join("CCOmem"));
    let look = || {
        folders
            .clone()
            .map(|folder| (win::exists(&folder), listing(&folder)))
    };
    let service = || win::service_start("CCOmemReader");
    let (before, service_before) = (look(), service());

    for (words, choice) in [
        (["plan", "start=windows"], Choice::StartWithWindows),
        (["plan", "start=ask"], Choice::StartWhenAsked),
        (["plan", "--no-service"], Choice::NoService),
    ] {
        let ended = run(&words);

        assert_eq!(ended, printed(&plan(&facts_of_this_pc(), choice)));
        for (at, line) in ended.output.lines().enumerate() {
            assert!(line.starts_with(&format!("{}. ", at + 1)), "{line:?}");
        }
        assert!(ended.output.lines().count() >= 11);
        for folder in &folders {
            let folder = folder.to_str().expect("plain text");
            assert!(ended.output.contains(folder), "{}", ended.output);
        }
        assert!(!ended.output.contains('<'), "a folder was not asked for");
    }

    assert_eq!(look(), before);
    assert_eq!(service(), service_before);
}

/// Twenty and more kinds of wrong words: each ends with 2 and prints nothing but the one
/// sentence.
#[test]
fn wrong_words_end_with_2() {
    let long_word = "v".repeat(10_000);
    let wrong: &[&[&str]] = &[
        // A word that is not in the list.
        &["help"],
        &["install"],
        &["repair"],
        // A leading dash form that is not in the list.
        &["--help"],
        &["-h"],
        &["/?"],
        &["--version"],
        &["-v"],
        // Upper case.
        &["Version"],
        &["VERSION"],
        &["Payload"],
        &["plan", "START=ask"],
        // An extra word.
        &["version", "extra"],
        &["version", "version"],
        &["payload", "all"],
        &["plan", "start=windows", "extra"],
        &["plan", "--no-service", "extra"],
        // A word that is missing, or one that is not among the choices.
        &["plan"],
        &["plan", "start=other"],
        &["plan", "start="],
        &["elevated"],
        &["elevated", "install"],
        &["elevated", "install", "service=other"],
        &["elevated", "install", "service=auto", "extra"],
        &["elevated", "uninstall", "now"],
        &["elevated", "raw", "maybe"],
        &["elevated", "version"],
        // Blanks, an empty word, and a word with a quote.
        &["version "],
        &[" version"],
        &["plan  start=ask"],
        &["plan start=ask"],
        &[""],
        &["version", ""],
        &["\"version\""],
        &["plan", "start=\"ask\""],
        // A path as a word.
        &[r"X:\Programs\CCOmem"],
        &["plan", r"X:\Programs"],
        &["elevated", "install", r"service=X:\Programs"],
        // A word of 10,000 characters, and letters from other alphabets.
        &[long_word.as_str()],
        &["plan", long_word.as_str()],
        &["versi\u{43e}n"],
        &["version\u{e9}"],
    ];
    assert!(wrong.len() >= 20);

    for words in wrong {
        if is_a_step_of_setup_itself(words) && has_rights() {
            println!("skipped with administrator rights: {words:?}");
            continue;
        }
        assert_eq!(run(words), ended_with(Status::BadWords), "{words:?}");
    }
    assert_eq!(
        ended_with(Status::BadWords),
        Ended {
            status: Some(2),
            output: String::new(),
            error_output: "The words were not understood.\n".to_string(),
        }
    );
}

/// The words that setup starts itself with, given by somebody else: without administrator
/// rights the program says so and ends with 3.
#[test]
fn a_step_of_setup_itself_ends_with_3() {
    if has_rights() {
        println!("skipped: this test process has administrator rights");
        return;
    }

    for words in [
        &["elevated", "install", "service=auto"][..],
        &["elevated", "install", "service=manual"],
        &["elevated", "install", "service=none"],
        &["elevated", "uninstall"],
        &["elevated", "raw", "on"],
        &["elevated", "raw", "off"],
    ] {
        let ended = run(words);

        assert_eq!(ended, ended_with(Status::NotByItself), "{words:?}");
        assert_eq!(ended.status, Some(3));
        assert_eq!(
            ended.error_output,
            "This step is started by setup itself.\n"
        );
    }
}

/// A new folder for this test under cargo's folder for what tests make. It is emptied
/// first, in case an earlier run left something there.
fn folder_for(test: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("program-{test}"));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("a folder for the test");
    folder
}

/// The outputs can be files as well as pipes.
#[test]
fn the_outputs_can_be_files() {
    let folder = folder_for("files");
    let out = folder.join("out.txt");
    let error = folder.join("error.txt");

    for (words, status) in [
        (&["version"][..], Status::Done),
        (&["plan", "start=ask"], Status::Done),
        (&["help"], Status::BadWords),
    ] {
        let ended = run_with(words, |command| {
            command
                .stdout(File::create(&out).expect("a file for the output"))
                .stderr(File::create(&error).expect("a file for the error output"));
        });
        let in_files = Ended {
            status: ended.status,
            output: fs::read_to_string(&out).expect("the output file"),
            error_output: fs::read_to_string(&error).expect("the error output file"),
        };

        assert_eq!(in_files, run(words), "{words:?}");
        assert_eq!(in_files.status, Some(i32::from(status.code())));
        assert!(!in_files.output.is_empty() || !in_files.error_output.is_empty());
    }
    let _ = fs::remove_dir_all(&folder);
}

/// With no output at all to print to, the program still ends with its status.
#[test]
fn with_no_output_it_still_ends() {
    for (words, status) in [(&["version"][..], 0), (&["help"], 2)] {
        let ended = run_with(words, |command| {
            command.stdout(Stdio::null()).stderr(Stdio::null());
        });

        assert_eq!(ended.status, Some(status), "{words:?}");
    }
}

/// The program takes nothing from its environment: no folder, no file to carry, nothing.
/// With made-up values in the variables that name such things, and with no variables at
/// all, it prints what it prints without them.
#[test]
fn the_environment_changes_nothing() {
    let made_up = r"X:\made-up";

    for words in [
        &["version"][..],
        &["payload"],
        &["plan", "start=windows"],
        &["plan", "--no-service"],
        &["help"],
    ] {
        let plain = run(words);

        let with_values = run_with(words, |command| {
            for name in [
                "CCOMEM_PAYLOAD",
                "ProgramFiles",
                "ProgramFiles(x86)",
                "ProgramW6432",
                "ProgramData",
                "ALLUSERSPROFILE",
                "LOCALAPPDATA",
                "APPDATA",
                "USERPROFILE",
                "HOMEDRIVE",
                "SystemDrive",
                "SystemRoot",
                "windir",
                "PUBLIC",
                "TEMP",
                "TMP",
                "PATH",
            ] {
                command.env(name, made_up);
            }
        });
        let with_none = run_with(words, |command| {
            command.env_clear();
        });

        assert!(!plain.output.is_empty() || !plain.error_output.is_empty());
        assert_eq!(with_values, plain, "{words:?}");
        assert_eq!(with_none, plain, "{words:?}");
        assert!(!plain.output.contains(made_up) && !plain.error_output.contains(made_up));
    }
}
