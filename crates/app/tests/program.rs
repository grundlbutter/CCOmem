//! Runs the built program `ccomem` and looks at what it says. No test here
//! may start a command that could open a window or a browser.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

/// Tells Windows to give the started program no console window of its own.
const NO_WINDOW: u32 = 0x0800_0000;

/// Runs the program with these words. Nobody can type into it.
fn run(words: &[&str]) -> (Option<i32>, String) {
    run_file(env!("CARGO_BIN_EXE_ccomem"), words)
}

fn run_file(program: &str, words: &[&str]) -> (Option<i32>, String) {
    // With one of these it would stay, and do its work in the person's own folder.
    let stays = matches!(words, [] | ["run"] | ["show"]);
    assert!(
        program != WINDOWLESS || !stays,
        "no test starts the real app"
    );
    let output = Command::new(program)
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

/// The program without a console window.
const WINDOWLESS: &str = env!("CARGO_BIN_EXE_ccomemw");

/// The number in a program's file that says whether Windows gives it a
/// console: 3 with one, 2 without.
fn subsystem(program: &str) -> u16 {
    let file = std::fs::read(program).unwrap();
    let start = u32::from_le_bytes(file[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&file[start..start + 4], b"PE\0\0");
    // It stands 68 bytes into the header that follows the 24 bytes of the first one.
    let place = start + 24 + 68;
    u16::from_le_bytes(file[place..place + 2].try_into().unwrap())
}

#[test]
fn one_has_a_console_and_one_has_none() {
    assert_eq!(subsystem(env!("CARGO_BIN_EXE_ccomem")), 3);
    assert_eq!(subsystem(WINDOWLESS), 2);
}

#[test]
fn both_run_with_ordinary_rights() {
    for program in [env!("CARGO_BIN_EXE_ccomem"), WINDOWLESS] {
        let file = std::fs::read(program).unwrap();
        let holds = |text: &str| file.windows(text.len()).any(|part| part == text.as_bytes());
        assert!(holds("level=\"asInvoker\"") && !holds("level=\"requireAdministrator\""));
        assert!(holds("Microsoft.Windows.Common-Controls"));
    }
}

/// The bytes of a resource of a program's file: the first of this kind with this number. They are
/// found by the way that Windows goes: by the kind, the number, and the first language.
fn resource(file: &[u8], kind: u32, number: u32) -> Option<&[u8]> {
    let two = |at: usize| u16::from_le_bytes(file[at..at + 2].try_into().unwrap()) as usize;
    let four = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
    let start = four(0x3c) as usize;
    let header = start + 24;
    let sections = (0..two(start + 6)).map(|one| header + two(start + 20) + one * 40);
    // The third table of a program of 64 bits is the one of its resources.
    let table = four(header + 112 + 2 * 8);
    let section = sections.into_iter().find(|&at| four(at + 12) == table)?;
    let in_file = four(section + 20) as usize;
    let rows = |at: usize| {
        let table = in_file + at;
        let count = two(table + 12) + two(table + 14);
        (0..count).map(move |row| (four(table + 16 + row * 8), four(table + 20 + row * 8)))
    };
    let below = |place: u32| (place & 0x7fff_ffff) as usize;
    let (_, numbers) = rows(0).find(|(one, _)| *one == kind)?;
    let (_, languages) = rows(below(numbers)).find(|(one, _)| *one == number)?;
    let (_, entry) = rows(below(languages)).next()?;
    let entry = in_file + entry as usize;
    let from = (four(entry) - table) as usize + in_file;
    Some(&file[from..from + four(entry + 4) as usize])
}

/// What Windows shows of a program in the Start menu, in the taskbar and in Task Manager.
#[test]
fn both_carry_picture_name_and_version() {
    const SIZES: [u8; 7] = [16, 20, 24, 28, 32, 40, 48];
    for program in [env!("CARGO_BIN_EXE_ccomem"), WINDOWLESS] {
        let file = std::fs::read(program).unwrap();
        let list = resource(&file, 14, 1).unwrap();
        assert_eq!(list[..6], [0, 0, 1, 0, SIZES.len() as u8, 0]);
        for (row, size) in list[6..].chunks(14).zip(SIZES) {
            assert_eq!(row[..2], [size, size]);
            let length = u32::from_le_bytes(row[8..12].try_into().unwrap());
            let picture = resource(&file, 3, row[12].into()).unwrap();
            assert_eq!(picture.len(), length as usize);
            assert_eq!(picture[..8], [40, 0, 0, 0, size, 0, 0, 0]);
        }
        let about = resource(&file, 16, 1).unwrap();
        let says = |key: &str, value: &str| {
            let text: String = [key, "\0", value, "\0"].concat();
            let plain = |text: &str| -> Vec<u8> {
                text.encode_utf16().flat_map(u16::to_le_bytes).collect()
            };
            // Between the two stands nothing or one more zero.
            let other = plain(&text.replacen('\0', "\0\0", 1));
            [plain(&text), other]
                .iter()
                .any(|bytes| about.windows(bytes.len()).any(|part| part == bytes))
        };
        let version = ccomem_app::version();
        assert!(says("FileDescription", "CCOmem") && says("ProductName", "CCOmem"));
        assert!(says("FileVersion", version) && says("ProductVersion", version));
        let manifest = resource(&file, 24, 1).unwrap();
        let manifest = std::str::from_utf8(manifest).unwrap();
        assert!(manifest.contains("Microsoft.Windows.Common-Controls"));
    }
}

/// Windows itself finds the name and the version in the file.
#[test]
fn windows_reads_the_name_and_the_version() {
    for program in [env!("CARGO_BIN_EXE_ccomem"), WINDOWLESS] {
        let script = "$v = (Get-Item -LiteralPath $env:CCOMEM_TEST_FILE).VersionInfo; \
                      $v.FileDescription + '|' + $v.ProductVersion + '|' + $v.FileMajorPart + \
                      '.' + $v.FileMinorPart + '.' + $v.FileBuildPart; \
                      Add-Type -AssemblyName System.Drawing; \
                      [System.Drawing.Icon]::ExtractAssociatedIcon($env:CCOMEM_TEST_FILE).\
                      ToBitmap().GetPixel(16, 4).Name";
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("CCOMEM_TEST_FILE", program)
            .stdin(Stdio::null())
            .creation_flags(NO_WINDOW)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        let version = ccomem_app::version();
        let expected = format!("CCOmem|{version}|{version}");
        let said: Vec<&str> = said.lines().collect();
        assert_eq!(said, [expected.as_str(), "ff107c41"]);
    }
}

#[test]
fn the_one_that_stays_takes_two_words_only() {
    // The real folder is not touched: a wrong word ends the program before that.
    for words in [
        &["status"][..],
        &["run", "now"],
        &["show", "run"],
        &["help"],
        &["--version"],
    ] {
        assert_eq!(run_file(WINDOWLESS, words), (Some(2), String::new()));
    }
}

/// Every library of Windows that the two programs name in their files. A new
/// one is added here by a person who has seen why it is needed.
const LIBRARIES: [&str; 16] = [
    "advapi32.dll",
    "api-ms-win-core-synch-l1-2-0.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "crypt32.dll",
    "gdi32.dll",
    "kernel32.dll",
    "msvcrt.dll",
    "ncrypt.dll",
    "ntdll.dll",
    "ole32.dll",
    "shell32.dll",
    "user32.dll",
    "userenv.dll",
    "winhttp.dll",
    "ws2_32.dll",
];

/// The names of the libraries in the import table of a program's file.
fn imports(program: &str) -> Vec<String> {
    let file = std::fs::read(program).unwrap();
    let two = |at: usize| u16::from_le_bytes(file[at..at + 2].try_into().unwrap()) as usize;
    let four = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let start = four(0x3c);
    let (sections, length) = (two(start + 6), two(start + 20));
    let header = start + 24;
    // 0x20b marks a program of 64 bits, whose list of tables begins at 112.
    assert_eq!(two(header), 0x20b);
    let table = four(header + 112 + 8);
    // Libraries that are loaded only when they are used stand in another table.
    assert_eq!(four(header + 112 + 13 * 8), 0);
    // Where something is in the file, from where it is in memory.
    let place = |memory: usize| {
        let found = (0..sections).find_map(|number| {
            let section = header + length + number * 40;
            let (at, size) = (four(section + 12), four(section + 16));
            let inside = (at..at + size).contains(&memory);
            inside.then(|| memory - at + four(section + 20))
        });
        found.unwrap()
    };
    let mut names = Vec::new();
    for entry in (place(table)..).step_by(20) {
        let name = four(entry + 12);
        if name == 0 {
            break;
        }
        let text = &file[place(name)..];
        let end = text.iter().position(|&byte| byte == 0).unwrap();
        names.push(String::from_utf8_lossy(&text[..end]).to_ascii_lowercase());
    }
    names.sort();
    names.dedup();
    names
}

#[test]
fn only_known_libraries_are_named() {
    for program in [env!("CARGO_BIN_EXE_ccomem"), WINDOWLESS] {
        let names = imports(program);
        assert!(names.len() > 5, "{names:?}");
        let new: Vec<&String> = names
            .iter()
            .filter(|name| !LIBRARIES.contains(&name.as_str()))
            .collect();
        assert!(new.is_empty(), "{new:?} of {names:?}");
    }
}

/// The normal build. Only commands that touch no file and no key are run,
/// for it knows no folder but the person's own.
#[cfg(not(feature = "stand-in"))]
mod release {
    use super::run;

    #[test]
    fn ccomem_says_its_version() {
        let expected = format!("CCOmem {}\n", ccomem_app::version());
        assert_eq!(run(&["version"]), (Some(0), expected));
    }

    #[test]
    fn help_names_the_commands() {
        for words in [["help"], ["--help"]] {
            let (code, text) = run(&words);
            assert_eq!(code, Some(0));
            for command in [
                "consent",
                "link",
                "unlink",
                "characters",
                "run",
                "status",
                "preview",
                "sent",
                "ha setup",
                "ha test",
                "start",
                "install",
                "raw on",
            ] {
                assert!(
                    text.contains(&format!("\n  ccomem {command} ")),
                    "{command}"
                );
            }
            assert!(!text.contains("--stand-in"));
        }
    }

    #[test]
    fn a_word_that_is_no_command_is_told() {
        for words in [
            &["unlink", "\u{1b}[31m"][..],
            &["--home", "C:\\", "version"],
            &["--stand-in", "pipe", "file", "version"],
            &["--no-browser", "version"],
        ] {
            let (code, text) = run(words);
            assert_eq!(code, Some(2));
            assert!(text.starts_with("This is not a command."), "{text}");
            assert!(!text.contains('\u{1b}'));
        }
    }
}

/// The development build, with its files in a folder of the test.
#[cfg(feature = "stand-in")]
mod stand_in {
    use super::run;
    use std::path::PathBuf;

    /// A folder of one test, removed when the test ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            let random = ccomem_win_user::random(8).unwrap();
            let random: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
            Folder(std::env::temp_dir().join(format!("ccomem-test-{random}")))
        }

        fn run(&self, words: &[&str]) -> (Option<i32>, String) {
            let mut all = vec!["--home", self.0.to_str().unwrap()];
            all.extend(words);
            run(&all)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _may_not_be_there = std::fs::remove_dir_all(&self.0);
        }
    }

    const FIRST: &str = "DEVELOPMENT BUILD: ";

    #[test]
    fn it_says_first_what_it_is() {
        let folder = Folder::new();
        let version = format!("CCOmem {}\n", ccomem_app::version());
        let (code, text) = folder.run(&["version"]);
        assert_eq!(code, Some(0));
        assert!(text.starts_with(FIRST) && text.ends_with(&version));
        let (code, text) = folder.run(&["status"]);
        assert_eq!(code, Some(0), "{text}");
        assert_eq!(text.matches(FIRST).count(), 2, "{text}");
        assert!(text.contains("Notice: not agreed yet."), "{text}");
        // Looking leaves no trace.
        assert!(!folder.0.exists());
    }

    #[test]
    fn without_a_folder_it_does_nothing() {
        let real = ccomem_win_user::local_app_data().unwrap().join("CCOmem");
        for words in [
            &["status"][..],
            &["--home", "here", "status"],
            &["--home", real.to_str().unwrap(), "status"],
        ] {
            let (code, text) = run(words);
            assert_eq!(code, Some(2), "{text}");
            assert!(text.starts_with(FIRST) && !text.contains("Notice"));
        }
    }

    #[test]
    fn nothing_starts_before_the_notice() {
        let folder = Folder::new();
        let program = std::env::current_exe().unwrap();
        for command in [
            &["run"][..],
            &["start"],
            &["link"],
            &["characters"],
            &["preview"],
            &["ha", "setup"],
            &["ha", "test"],
        ] {
            let mut words = vec!["--stand-in", "ccomem-test-none", program.to_str().unwrap()];
            words.push("--no-browser");
            words.extend(command);
            let (code, text) = folder.run(&words);
            assert_eq!(code, Some(1), "{text}");
            let lines: Vec<&str> = text.lines().collect();
            assert_eq!(lines.len(), 2, "{text}");
            assert_eq!(lines[1], "Read the notice first: ccomem consent");
            assert!(!folder.0.exists());
        }
    }
}
