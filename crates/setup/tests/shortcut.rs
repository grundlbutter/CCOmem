//! The entry in the Start menu, read back by Windows itself. The file lies in a folder of the
//! test's own. Nothing is started from it, and the real Start menu has no part in it.

#![cfg(windows)]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use ccomem_setup::names::FolderPath;
use ccomem_setup::shortcut::shortcut;

/// A new folder under the system's temporary folder. It is removed when the test ends, also when
/// the test fails.
struct TestFolder(PathBuf);

impl TestFolder {
    fn new(name: &str) -> TestFolder {
        let name = format!("CCOmem test {name} {}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).expect("a new folder for the test");
        TestFolder(folder)
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What Windows' own script object reads in the file: the program, its words, the folder it
/// starts in, its picture, its window, its key and its description, each on a line.
fn read_by_windows(file: &PathBuf) -> Vec<String> {
    /// Start it without a console window.
    const NO_WINDOW: u32 = 0x0800_0000;
    use std::os::windows::process::CommandExt;

    let script = "$ErrorActionPreference = 'Stop'; \
                  $read = (New-Object -ComObject WScript.Shell).CreateShortcut($env:CCOMEM_TEST); \
                  $read.TargetPath; $read.Arguments; \"[$($read.WorkingDirectory)]\"; \
                  $read.IconLocation; $read.WindowStyle; \"[$($read.Hotkey)]\"; \
                  \"[$($read.Description)]\"";
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("CCOMEM_TEST", file)
        .stdin(Stdio::null())
        .creation_flags(NO_WINDOW)
        .output()
        .expect("Windows PowerShell starts");
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}{errors}");
    said.lines().map(str::to_string).collect()
}

/// Windows reads the full path and the word, and nothing else: also where the program is not there.
#[test]
fn windows_reads_it_back() {
    let test = TestFolder::new("entry");
    let own = test.0.join("Program Files").join("CCOmem");
    fs::create_dir_all(&own).expect("folders");
    let program = own.join("ccomemw.exe");
    fs::write(&program, b"it is never started").expect("a file");
    let there = FolderPath::new(own.to_str().expect("plain text")).expect("a folder");
    let file = test.0.join("CCOmem.lnk");

    for folder in [
        &there,
        &FolderPath::new(r"C:\No such folder\CCOmem").expect("a folder"),
    ] {
        let bytes = shortcut(folder, "ccomemw.exe", "show").expect("a plain path");
        fs::write(&file, &bytes).expect("a file");

        let read = read_by_windows(&file);

        let target = PathBuf::from(&read[0]);
        if folder == &there {
            // Windows may write the same folder in its long way.
            assert_eq!(
                target.canonicalize().ok(),
                program.canonicalize().ok(),
                "{read:?}"
            );
        } else {
            assert_eq!(
                target.to_str(),
                Some(r"C:\No such folder\CCOmem\ccomemw.exe")
            );
        }
        assert_eq!(read[1..], ["show", "[]", ",0", "1", "[]", "[]"]);
        // Reading changes nothing in the file.
        assert_eq!(fs::read(&file).expect("the file"), bytes);
    }
}
