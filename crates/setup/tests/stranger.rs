//! What a stranger tried on the whole round: each test here holds something that a person meets,
//! or a rule of the repository. No window opens, and nothing on the PC is changed.

#![cfg(windows)]

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ccomem_notice::{Answer, Notice};
use ccomem_ports::testkit::FakeStore;
use ccomem_ports::Clock;
use ccomem_setup::carried::Carried;
use ccomem_setup::elevated::{install, Step};
use ccomem_setup::flows::{go, Flow, OwnFolder, Ports, Rights, SignIn, Starter, Windows};
use ccomem_setup::machine::{Machine, Outcome, Place};
use ccomem_setup::names::FolderPath;
use ccomem_setup::sentences as say;
use ccomem_setup::sha256::Sha256;
use ccomem_setup::status::{Ended, Status};
use ccomem_setup::words::Service;
use ccomem_win_setup::{
    ElevateError, FolderOwner, Inspected, ServiceStart, ServiceState, WinError, Window,
};
use ccomem_win_ui::{Choices, ChoicesWords, Message, MessageAnswer, Start, UiError};

const FAILED: WinError = WinError {
    call: "made up",
    code: 5,
};

// ---- The last window of an install.

/// A setup that has administrator rights, on a PC that refuses the sign-in entry.
#[derive(Default)]
struct Outside(RefCell<Vec<String>>);

impl Windows for &Outside {
    fn can_show(&self) -> bool {
        true
    }
    fn notice(&mut self, _: &Notice, _: bool, _: bool) -> Result<Answer, UiError> {
        Ok(Answer {
            agreed: true,
            share: false,
        })
    }
    fn choices(&mut self, _: &ChoicesWords<'_>, _: bool) -> Result<Option<Choices>, UiError> {
        Ok(Some(Choices {
            start: Start::Windows,
        }))
    }
    fn message(&mut self, message: &Message<'_>) -> Result<MessageAnswer, UiError> {
        self.0.borrow_mut().push(message.text.to_string());
        Ok(MessageAnswer {
            yes: false,
            box_ticked: false,
        })
    }
    fn question_in_front(&mut self, _: &Message<'_>) -> Result<MessageAnswer, UiError> {
        panic!("an install asks nothing of this kind")
    }
    fn at_work(&mut self, _: &str) {}
    fn work_is_done(&mut self) {}
}

impl Rights for &Outside {
    fn is_elevated(&self) -> bool {
        true
    }
    fn ask_windows(&mut self, _: &[&str]) -> Result<u32, ElevateError> {
        panic!("it has the rights already")
    }
    fn take_here(&mut self, _: Step) -> Ended {
        Status::Done.into()
    }
}

impl SignIn for &Outside {
    fn set(&mut self, _: Option<&str>) -> Outcome<()> {
        Err(FAILED)
    }
}

impl Starter for &Outside {
    fn start(&mut self, _: &str, _: &[&str], _: Window) -> Outcome<()> {
        panic!("nothing is started with these rights")
    }
    fn run(&mut self, _: &str, _: &[&str], _: Window, _: Option<Duration>) -> Outcome<Option<u32>> {
        panic!("nothing is started with these rights")
    }
}

impl OwnFolder for &Outside {
    fn has_running_app(&self) -> bool {
        panic!("nobody looks with these rights")
    }
    fn remove(&mut self) -> bool {
        panic!("this is no removal")
    }
}

impl Clock for Outside {
    fn now(&self) -> u64 {
        1_900_000_000
    }
}

/// The last window cannot say that CCOmem could not be set to start at sign-in, and in its next
/// lines that it starts by itself at the next one.
#[test]
fn the_last_window_does_not_contradict() {
    let outside = Outside::default();
    let folder = FolderPath::new(r"X:\Program Files").unwrap().ccomem();
    let status = go(
        &mut Ports {
            windows: &mut &outside,
            rights: &mut &outside,
            store: &mut FakeStore::new(),
            sign_in: &mut &outside,
            starter: &mut &outside,
            own_folder: &mut &outside,
            clock: &outside,
            install_folder: &folder,
            from_install_folder: false,
        },
        Flow::Install { with_service: true },
    );
    assert_eq!(status, Status::Done);
    let said = outside.0.borrow().last().unwrap().clone();
    assert!(said.contains(say::SIGN_IN_NOT_SET), "{said}");
    assert!(!said.contains(say::STARTS_AT_NEXT_SIGN_IN), "{said}");
}

// ---- An install after one whose entry could not be written.

/// A PC that keeps what setup does to it, as far as the second install depends on it.
#[derive(Default)]
struct Pc {
    entry_fails: bool,
    entry: bool,
    data: bool,
    /// The reader ran, and keeps a book in its folder.
    book: bool,
    new_file: Vec<(String, Vec<u8>)>,
}

impl Machine for Pc {
    fn service_state(&mut self) -> Outcome<ServiceState> {
        Ok(ServiceState::Stopped)
    }
    fn stop_service(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn start_service(&mut self) -> Outcome<()> {
        self.book = true;
        Ok(())
    }
    fn register_service(&mut self, _: ServiceStart) -> Outcome<()> {
        Ok(())
    }
    fn remove_service(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn inspect(&mut self, place: Place) -> Outcome<Inspected> {
        if place != Place::Install && !self.data {
            return Ok(Inspected::Missing);
        }
        Ok(Inspected::Folder {
            is_link: false,
            owner: FolderOwner::Administrators,
        })
    }
    fn make_folder(&mut self, _: Place) -> Outcome<()> {
        self.data = true;
        Ok(())
    }
    fn put_access_list(&mut self, _: Place) -> Outcome<()> {
        Ok(())
    }
    fn in_use(&mut self, _: &str) -> Outcome<bool> {
        Ok(false)
    }
    fn remove_new(&mut self, file: &str) -> Outcome<()> {
        self.new_file.retain(|(name, _)| name != file);
        Ok(())
    }
    fn write_new(&mut self, file: &str, bytes: &[u8]) -> Outcome<()> {
        self.new_file.push((file.to_string(), bytes.to_vec()));
        Ok(())
    }
    fn read_new(&mut self, file: &str) -> Outcome<Vec<u8>> {
        let found = self.new_file.iter().find(|(name, _)| name == file);
        found.map(|(_, bytes)| bytes.clone()).ok_or(FAILED)
    }
    fn put_in_place(&mut self, _: &str) -> Outcome<()> {
        Ok(())
    }
    fn keep_old(&mut self, _: &str) -> Outcome<bool> {
        Ok(true)
    }
    fn put_back(&mut self, _: &str, _: bool) -> Outcome<()> {
        Ok(())
    }
    fn add_to_search_path(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn remove_from_search_path(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn remove_old(&mut self, _: &str) -> Outcome<()> {
        Ok(())
    }
    fn runs_from_install_folder(&mut self) -> Outcome<bool> {
        Ok(false)
    }
    fn own_bytes(&mut self) -> Outcome<Vec<u8>> {
        Ok(b"setup".to_vec())
    }
    fn write_entry(&mut self, _: u64) -> Outcome<()> {
        if self.entry_fails {
            return Err(FAILED);
        }
        self.entry = true;
        Ok(())
    }
    fn has_entry(&mut self) -> Outcome<bool> {
        Ok(self.entry)
    }
    fn remove_entry(&mut self) -> Outcome<()> {
        self.entry = false;
        Ok(())
    }
    fn install_folder(&self) -> FolderPath {
        FolderPath::new(r"X:\Program Files\CCOmem").expect("a full path")
    }
    fn write_start_entry(&mut self, _: &[u8]) -> Outcome<()> {
        Ok(())
    }
    fn remove_start_entry(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn set_raw(&mut self, _: bool) -> Outcome<()> {
        Ok(())
    }
    fn remove_raw_key(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn remove_empty_data(&mut self) -> Outcome<()> {
        if self.book {
            return Err(FAILED);
        }
        self.data = false;
        Ok(())
    }
    fn remove_data(&mut self) -> Outcome<bool> {
        (self.data, self.book) = (false, false);
        Ok(true)
    }
    fn remove_file(&mut self, _: &str) -> Outcome<()> {
        Ok(())
    }
    fn set_aside(&mut self, _: &str) -> Outcome<()> {
        Ok(())
    }
    fn remove_aside(&mut self, _: &str) -> Outcome<()> {
        Ok(())
    }
    fn only_setup_is_left(&mut self) -> Outcome<bool> {
        Ok(true)
    }
    fn remove_install_folder(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn install_folder_goes_at_restart(&mut self) -> Outcome<()> {
        Ok(())
    }
}

/// Status 17 says that all but the entry is installed. Then a repair or an update of it has to
/// work, and has to leave the book alone.
#[test]
fn a_repair_mends_a_missing_entry() {
    let bytes = b"made up";
    let mut sha256 = Sha256::new();
    sha256.update(bytes);
    let carried = [Carried {
        name: "ccomem-reader.exe",
        bytes,
        sha256: sha256.finish(),
    }];
    let mut pc = Pc {
        entry_fails: true,
        ..Pc::default()
    };
    assert_eq!(install(&mut pc, &carried, Service::Auto), Status::NoEntry);
    pc.entry_fails = false;
    assert_eq!(install(&mut pc, &carried, Service::Auto), Status::Done);
    assert!(pc.entry && pc.book);
}

// ---- The repository.

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "target" && name != ".git" {
                files(&path, found);
            }
        } else if [".rs", ".md", ".toml", ".yml", ".ps1"]
            .iter()
            .any(|end| name.ends_with(end))
        {
            found.push(path);
        }
    }
}

/// Nothing in the repository looks like a key: no run of 40 or more letters, digits and the
/// signs that keys are written with. The name of a test can be one too.
#[test]
fn nothing_looks_like_a_key() {
    let mut all = Vec::new();
    files(&root(), &mut all);
    assert!(all.len() > 100);
    let mut found = Vec::new();
    for path in all {
        let text = fs::read_to_string(&path).unwrap();
        let of_a_key = |sign: char| sign.is_ascii_alphanumeric() || "+/_-".contains(sign);
        let runs = text.split(|sign| !of_a_key(sign));
        // A line of dashes is none.
        let long = runs.filter(|run| run.len() >= 40 && run.contains(char::is_alphanumeric));
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        found.extend(long.map(|run| format!("{name}: {run}")));
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// docs/WHAT-IT-READS.md, section 6, names the file that a refused book is put aside as. The
/// reader gives it `.bad` after its name; `.broken` is for the lists of skipped ids only.
#[test]
fn a_book_put_aside_has_its_real_name() {
    let read = |path: &str| fs::read_to_string(root().join(path)).unwrap();
    let books = read("crates/reader/src/books.rs");
    assert!(books.contains(r#"self.path(user, ".bad")"#) && !books.contains(".broken"));
    let told = read("docs/WHAT-IT-READS.md");
    let (_, section) = told.split_once("\n## 6. ").expect("section 6");
    let section = section.split("\n## ").next().unwrap();
    assert!(section.contains("`.bad`"), "only .broken is named");
}
