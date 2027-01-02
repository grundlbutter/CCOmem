//! The steps with administrator rights, tried on a made-up PC that notes every call and does
//! nothing. What is held here is the order of the calls, and that nothing is done after a
//! step was refused.

#![cfg(windows)]

use std::collections::{HashMap, HashSet};

use ccomem_setup::carried::Carried;
use ccomem_setup::elevated::{install, raw, take, uninstall, Step};
use ccomem_setup::machine::{Machine, Outcome, Place};
use ccomem_setup::names::FolderPath;
use ccomem_setup::sha256::Sha256;
use ccomem_setup::shortcut::shortcut;
use ccomem_setup::status::{Ended, Left, Status};
use ccomem_setup::words::{Service, Switch};
use ccomem_win_setup::{FolderOwner, Inspected, ServiceStart, ServiceState, WinError};

/// The made-up PC. Before a test changes it, nothing of CCOmem is on it.
struct Fake {
    /// Every call that asks or changes something, in its order.
    calls: Vec<String>,
    /// Calls that fail, as they are noted.
    failing: HashSet<String>,
    /// A call that fails once, and works after that.
    failing_once: Option<String>,
    service: ServiceState,
    folders: HashMap<&'static str, Inspected>,
    /// Files that are in use.
    used: HashSet<String>,
    /// The new files, by name.
    new_files: HashMap<String, Vec<u8>>,
    /// A new file that reads back otherwise than it was written.
    spoiled: Option<String>,
    from_the_folder: bool,
    something_else: bool,
    data_left: bool,
    /// The entry in Windows' list of installed programs.
    entry: bool,
    install_folder: &'static str,
    /// The file of the entry in the Start menu.
    start_entry: Option<Vec<u8>>,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            calls: Vec::new(),
            failing: HashSet::new(),
            failing_once: None,
            service: ServiceState::NotInstalled,
            folders: HashMap::new(),
            used: HashSet::new(),
            new_files: HashMap::new(),
            spoiled: None,
            from_the_folder: false,
            something_else: false,
            data_left: false,
            entry: false,
            install_folder: r"X:\Program Files\CCOmem",
            start_entry: None,
        }
    }

    /// The same PC with CCOmem on it and its service running.
    fn installed() -> Fake {
        let mut fake = Fake::new();
        fake.service = ServiceState::Running;
        fake.entry = true;
        for place in ["install", "data", "reader"] {
            fake.folders
                .insert(place, real(FolderOwner::Administrators));
        }
        fake
    }

    fn note(&mut self, call: impl Into<String>) -> Outcome<()> {
        let call = call.into();
        let once = self.failing_once.take_if(|once| *once == call).is_some();
        let fails = once || self.failing.contains(&call);
        self.calls.push(call);
        if fails {
            Err(WinError {
                call: "made up",
                code: 5,
            })
        } else {
            Ok(())
        }
    }

    fn fails(mut self, call: &str) -> Fake {
        self.failing.insert(call.to_string());
        self
    }
}

fn real(owner: FolderOwner) -> Inspected {
    Inspected::Folder {
        is_link: false,
        owner,
    }
}

fn name(place: Place) -> &'static str {
    match place {
        Place::Install => "install",
        Place::Data => "data",
        Place::Reader => "reader",
    }
}

impl Machine for Fake {
    fn service_state(&mut self) -> Outcome<ServiceState> {
        self.note("service?").map(|()| self.service)
    }
    fn stop_service(&mut self) -> Outcome<()> {
        self.note("stop")?;
        self.service = ServiceState::Stopped;
        Ok(())
    }
    fn start_service(&mut self) -> Outcome<()> {
        self.note("start")
    }
    fn register_service(&mut self, start: ServiceStart) -> Outcome<()> {
        self.note(format!("register {start:?}"))
    }
    fn remove_service(&mut self) -> Outcome<()> {
        self.note("remove service")
    }
    fn inspect(&mut self, place: Place) -> Outcome<Inspected> {
        self.note(format!("inspect {}", name(place)))?;
        Ok(*self.folders.get(name(place)).unwrap_or(&Inspected::Missing))
    }
    fn make_folder(&mut self, place: Place) -> Outcome<()> {
        self.note(format!("make {}", name(place)))?;
        self.folders
            .insert(name(place), real(FolderOwner::Administrators));
        Ok(())
    }
    fn put_access_list(&mut self, place: Place) -> Outcome<()> {
        self.note(format!("access {}", name(place)))
    }
    fn in_use(&mut self, file: &str) -> Outcome<bool> {
        self.note(format!("in use? {file}"))?;
        Ok(self.used.contains(file))
    }
    fn remove_new(&mut self, file: &str) -> Outcome<()> {
        self.note(format!("remove {file}.new"))?;
        self.new_files.remove(file);
        Ok(())
    }
    fn write_new(&mut self, file: &str, bytes: &[u8]) -> Outcome<()> {
        self.note(format!("write {file}.new"))?;
        self.new_files.insert(file.to_string(), bytes.to_vec());
        Ok(())
    }
    fn read_new(&mut self, file: &str) -> Outcome<Vec<u8>> {
        self.note(format!("read {file}.new"))?;
        let mut bytes = self.new_files[file].clone();
        if self.spoiled.as_deref() == Some(file) {
            bytes[0] ^= 1;
        }
        Ok(bytes)
    }
    fn put_in_place(&mut self, file: &str) -> Outcome<()> {
        self.note(format!("place {file}"))?;
        self.new_files.remove(file);
        Ok(())
    }
    fn keep_old(&mut self, file: &str) -> Outcome<bool> {
        self.note(format!("keep {file}")).map(|()| true)
    }
    fn put_back(&mut self, file: &str, had_old: bool) -> Outcome<()> {
        assert!(had_old);
        self.note(format!("back {file}"))
    }
    fn remove_old(&mut self, file: &str) -> Outcome<()> {
        self.note(format!("remove {file}.old"))
    }
    fn runs_from_install_folder(&mut self) -> Outcome<bool> {
        Ok(self.from_the_folder)
    }
    fn own_bytes(&mut self) -> Outcome<Vec<u8>> {
        Ok(b"MZ setup".to_vec())
    }
    fn write_entry(&mut self, size: u64) -> Outcome<()> {
        self.note(format!("entry {size}"))?;
        self.entry = true;
        Ok(())
    }
    fn has_entry(&mut self) -> Outcome<bool> {
        self.note("entry?").map(|()| self.entry)
    }
    fn remove_entry(&mut self) -> Outcome<()> {
        self.note("remove entry")
    }
    fn add_to_search_path(&mut self) -> Outcome<()> {
        self.note("add path")
    }
    fn remove_from_search_path(&mut self) -> Outcome<()> {
        self.note("remove path")
    }
    fn install_folder(&self) -> FolderPath {
        FolderPath::new(self.install_folder).expect("a full path")
    }
    fn write_start_entry(&mut self, bytes: &[u8]) -> Outcome<()> {
        self.note("start menu")?;
        self.start_entry = Some(bytes.to_vec());
        Ok(())
    }
    fn remove_start_entry(&mut self) -> Outcome<()> {
        self.note("remove from start menu")
    }
    fn set_raw(&mut self, on: bool) -> Outcome<()> {
        self.note(format!("raw {on}"))
    }
    fn remove_raw_key(&mut self) -> Outcome<()> {
        self.note("remove key")
    }
    fn remove_empty_data(&mut self) -> Outcome<()> {
        self.note("remove empty data")?;
        self.folders.remove("reader");
        self.folders.remove("data");
        Ok(())
    }
    fn remove_data(&mut self) -> Outcome<bool> {
        self.note("remove data").map(|()| !self.data_left)
    }
    fn remove_file(&mut self, file: &str) -> Outcome<()> {
        self.note(format!("remove {file}"))
    }
    fn only_setup_is_left(&mut self) -> Outcome<bool> {
        Ok(!self.something_else)
    }
    fn remove_install_folder(&mut self) -> Outcome<()> {
        self.note("remove folder")
    }
    fn set_aside(&mut self, file: &str) -> Outcome<()> {
        self.note(format!("aside {file}"))
    }
    fn remove_aside(&mut self, file: &str) -> Outcome<()> {
        self.note(format!("remove {file}.gone"))
    }
    fn install_folder_goes_at_restart(&mut self) -> Outcome<()> {
        self.note("folder at restart")
    }
}

/// Three made-up programs of 10 bytes each.
fn carried() -> Vec<Carried> {
    [
        ("ccomem-reader.exe", &b"MZ reader."[..]),
        ("ccomem.exe", b"MZ the app"),
        ("ccomemw.exe", b"MZ quiet.."),
    ]
    .map(|(name, bytes)| {
        let mut sha256 = Sha256::new();
        sha256.update(bytes);
        let sha256 = sha256.finish();
        Carried {
            name,
            bytes,
            sha256,
        }
    })
    .into()
}

const IN_USE: [&str; 4] = [
    "in use? ccomem-reader.exe",
    "in use? ccomem.exe",
    "in use? ccomemw.exe",
    "in use? ccomem-setup.exe",
];

/// What is asked before anything is changed. The reader's own file is in use while its service
/// runs, so it is looked at later.
const LOOKED_AT_FIRST: [&str; 5] = [
    "service?",
    "inspect install",
    IN_USE[1],
    IN_USE[2],
    IN_USE[3],
];

const WRITTEN: [&str; 12] = [
    "remove ccomem-reader.exe.new",
    "write ccomem-reader.exe.new",
    "remove ccomem.exe.new",
    "write ccomem.exe.new",
    "remove ccomemw.exe.new",
    "write ccomemw.exe.new",
    "remove ccomem-setup.exe.new",
    "write ccomem-setup.exe.new",
    "read ccomem-reader.exe.new",
    "read ccomem.exe.new",
    "read ccomemw.exe.new",
    "read ccomem-setup.exe.new",
];

/// The old files are kept until all new ones are in their places.
const PLACED: [&str; 12] = [
    "keep ccomem-reader.exe",
    "keep ccomem.exe",
    "keep ccomemw.exe",
    "keep ccomem-setup.exe",
    "place ccomem-reader.exe",
    "place ccomem.exe",
    "place ccomemw.exe",
    "place ccomem-setup.exe",
    "remove ccomem-reader.exe.old",
    "remove ccomem.exe.old",
    "remove ccomemw.exe.old",
    "remove ccomem-setup.exe.old",
];

/// Everything new, and every copy of an old file, when the files cannot be put in place.
const CLEARED: [&str; 8] = [
    "remove ccomem-reader.exe.new",
    "remove ccomem-reader.exe.old",
    "remove ccomem.exe.new",
    "remove ccomem.exe.old",
    "remove ccomemw.exe.new",
    "remove ccomemw.exe.old",
    "remove ccomem-setup.exe.new",
    "remove ccomem-setup.exe.old",
];

fn all(parts: &[&[&str]]) -> Vec<String> {
    parts.concat().into_iter().map(str::to_string).collect()
}

/// The same calls without those for the copy of setup.
fn without_setup<'a>(calls: &[&'a str]) -> Vec<&'a str> {
    let others = calls.iter().filter(|call| !call.contains("setup"));
    others.copied().collect()
}

#[test]
fn a_first_install_has_this_order() {
    let mut pc = Fake::new();

    let status = install(&mut pc, &carried(), Service::Auto);

    assert_eq!(status, Status::Done);
    assert_eq!(
        pc.calls,
        all(&[
            &["service?", "inspect install"],
            &["inspect install", "make install"],
            &IN_USE,
            &WRITTEN,
            &PLACED,
            &["entry?", "inspect data", "make data", "make reader"],
            &["register Automatic", "entry 38", "start", "add path"],
            &["start menu"],
        ])
    );
    assert!(pc.new_files.is_empty());
    // The entry leads to the program without a console window, which opens the app's window.
    let folder = FolderPath::new(r"X:\Program Files\CCOmem").expect("a full path");
    let expected = shortcut(&folder, "ccomemw.exe", "show");
    assert!(expected.is_some());
    assert_eq!(pc.start_entry, expected);
}

#[test]
fn a_repair_stops_the_service_first() {
    for state in [ServiceState::Running, ServiceState::Other] {
        let mut pc = Fake::installed();
        pc.service = state;

        let status = install(&mut pc, &carried(), Service::Manual);

        assert_eq!(status, Status::Done);
        assert_eq!(
            pc.calls,
            all(&[
                &LOOKED_AT_FIRST,
                &["stop", "inspect install", "access install"],
                &IN_USE,
                &WRITTEN,
                &PLACED,
                &["entry?", "inspect data", "access data"],
                &["inspect reader", "access reader"],
                &["register OnDemand", "entry 38", "add path", "start menu"],
            ])
        );
    }
}

/// Started from the install folder, setup does not copy itself.
#[test]
fn a_repair_from_the_folder_keeps_setup() {
    let mut pc = Fake::installed();
    pc.service = ServiceState::Stopped;
    pc.from_the_folder = true;

    assert_eq!(install(&mut pc, &carried(), Service::Auto), Status::Done);

    assert_eq!(
        pc.calls,
        all(&[
            &LOOKED_AT_FIRST[..4],
            &["inspect install", "access install"],
            &IN_USE[..3],
            &without_setup(&WRITTEN),
            &without_setup(&PLACED),
            &["entry?", "inspect data", "access data"],
            &["inspect reader", "access reader"],
            &["register Automatic", "entry 38", "start", "add path"],
            &["start menu"],
        ])
    );
}

#[test]
fn without_a_service_an_old_one_is_removed() {
    let mut pc = Fake::installed();

    let status = install(&mut pc, &carried(), Service::NoService);

    assert_eq!(status, Status::Done);
    let last = &["remove service", "entry 38", "add path", "start menu"][..];
    assert!(pc.calls.ends_with(&all(&[last])));
    assert!(!pc.calls.iter().any(|call| call.starts_with("register")));
    assert!(!pc.calls.contains(&"start".to_string()));
}

#[test]
fn no_carried_files_is_status_10() {
    let mut pc = Fake::installed();

    assert_eq!(install(&mut pc, &[], Service::Auto), Status::NoFiles);

    assert!(pc.calls.is_empty());
}

#[test]
fn no_stop_of_the_service_is_status_16() {
    for call in ["service?", "stop"] {
        let mut pc = Fake::installed().fails(call);

        let ended = install(&mut pc, &carried(), Service::Auto);

        assert_eq!(ended, Ended::after(Status::ServiceNotStopped, 5));
        assert_eq!(pc.calls.last().map(String::as_str), Some(call));
    }
}

/// What setup does not go on with in the place of a folder.
fn refused(installer: bool) -> Vec<Inspected> {
    let mut refused = vec![Inspected::NotAFolder, real(FolderOwner::Other)];
    if installer {
        refused.push(real(FolderOwner::Installer));
    }
    refused.extend(
        [
            FolderOwner::Administrators,
            FolderOwner::System,
            FolderOwner::Other,
        ]
        .map(|owner| Inspected::Folder {
            is_link: true,
            owner,
        }),
    );
    refused
}

#[test]
fn a_foreign_install_folder_is_status_11() {
    for found in refused(false) {
        let mut pc = Fake::new();
        pc.folders.insert("install", found);

        let ended = install(&mut pc, &carried(), Service::Auto);

        // No call of Windows failed, so there is no number.
        assert_eq!(ended, Ended::from(Status::ProgramFolder), "{found:?}");
        assert_eq!(pc.calls, all(&[&["service?", "inspect install"]]));
    }
    for call in ["inspect install", "make install"] {
        let mut pc = Fake::new().fails(call);
        let ended = install(&mut pc, &carried(), Service::Auto);
        assert_eq!(ended, Ended::after(Status::ProgramFolder, 5));
        assert_eq!(pc.calls.last().map(String::as_str), Some(call));
    }
    // These three can own it.
    for owner in [
        FolderOwner::Administrators,
        FolderOwner::System,
        FolderOwner::Installer,
    ] {
        let mut pc = Fake::new();
        pc.folders.insert("install", real(owner));
        assert_eq!(install(&mut pc, &carried(), Service::Auto), Status::Done);
        assert!(pc.calls.contains(&"access install".to_string()));
    }
}

/// It is seen before anything is changed, and a service that runs goes on.
#[test]
fn a_program_that_runs_is_status_12() {
    for state in [ServiceState::Running, ServiceState::Stopped] {
        for (at, file) in [
            (3, "ccomem.exe"),
            (4, "ccomemw.exe"),
            (5, "ccomem-setup.exe"),
        ] {
            let mut pc = Fake::installed();
            pc.service = state;
            pc.used.insert(file.to_string());

            let ended = install(&mut pc, &carried(), Service::Auto);

            assert_eq!(ended, Ended::from(Status::StillRunning), "{file}");
            assert_eq!(pc.calls, all(&[&LOOKED_AT_FIRST[..at]]));
        }
    }
    // A reader that runs without the service is seen after that.
    let mut pc = Fake::installed();
    pc.service = ServiceState::Stopped;
    pc.used.insert("ccomem-reader.exe".to_string());
    let ended = install(&mut pc, &carried(), Service::Auto);
    assert_eq!(ended, Ended::from(Status::StillRunning));
    assert_eq!(
        pc.calls,
        all(&[
            &LOOKED_AT_FIRST,
            &["inspect install", "access install"],
            &IN_USE[..1],
        ])
    );
}

/// The service goes on for the other accounts of the PC when the install cannot.
#[test]
fn a_refused_install_leaves_the_service() {
    for found in refused(false) {
        let mut pc = Fake::installed();
        pc.folders.insert("install", found);
        let ended = install(&mut pc, &carried(), Service::Auto);
        assert_eq!(ended, Ended::from(Status::ProgramFolder), "{found:?}");
        assert_eq!(pc.calls, all(&[&LOOKED_AT_FIRST[..2]]));
    }
    // A service whose programs are gone is repaired.
    let mut pc = Fake::installed();
    pc.folders.remove("install");
    assert_eq!(install(&mut pc, &carried(), Service::Auto), Status::Done);

    // What is seen only after the stop: the service is started again with the old programs.
    let mut reader = Fake::installed();
    reader.used.insert("ccomem-reader.exe".to_string());
    let mut spoiled = Fake::installed();
    spoiled.spoiled = Some("ccomem.exe".to_string());
    for (mut pc, status) in [
        (reader, Status::StillRunning),
        (spoiled, Status::BadFile),
        (
            Fake::installed().fails("place ccomemw.exe"),
            Status::BadFile,
        ),
    ] {
        let ended = install(&mut pc, &carried(), Service::Manual);
        assert_eq!(ended.status, status);
        assert_eq!(pc.calls.last().map(String::as_str), Some("start"));
        let others = pc.calls.iter().filter(|call| call.starts_with("register"));
        assert_eq!(others.count(), 0);
    }
    // That it does not start changes nothing about how the install ended.
    let mut pc = Fake::installed().fails("start");
    pc.used.insert("ccomem-reader.exe".to_string());
    let ended = install(&mut pc, &carried(), Service::Auto);
    assert_eq!(ended, Ended::from(Status::StillRunning));
}

/// Whatever goes wrong with a file, every new one is removed, and nothing comes after.
#[test]
fn a_bad_file_is_status_13() {
    let start = &[
        "service?",
        "inspect install",
        "inspect install",
        "make install",
    ][..];

    let mut pc = Fake::new();
    pc.spoiled = Some("ccomem.exe".to_string());
    let ended = install(&mut pc, &carried(), Service::Auto);
    assert_eq!(ended, Ended::from(Status::BadFile));
    // It was the second to be read, so no other was read, and none was put in place.
    assert_eq!(pc.calls, all(&[start, &IN_USE, &WRITTEN[..10], &CLEARED]));
    assert!(pc.new_files.is_empty());

    // The copy of setup is written and read with the programs.
    for (count, call) in [(6, WRITTEN[5]), (9, WRITTEN[8]), (12, WRITTEN[11])] {
        let mut pc = Fake::new().fails(call);
        let ended = install(&mut pc, &carried(), Service::Auto);
        assert_eq!(ended, Ended::after(Status::BadFile, 5));
        assert_eq!(
            pc.calls,
            all(&[start, &IN_USE, &WRITTEN[..count], &CLEARED])
        );
        assert!(pc.new_files.is_empty());
    }

    // What is in place already goes back when a later file cannot be put in place.
    let mut pc = Fake::new().fails("place ccomemw.exe");
    let ended = install(&mut pc, &carried(), Service::Auto);
    assert_eq!(ended, Ended::after(Status::BadFile, 5));
    let back = &["back ccomem.exe", "back ccomem-reader.exe"][..];
    assert_eq!(
        pc.calls,
        all(&[start, &IN_USE, &WRITTEN, &PLACED[..7], back, &CLEARED])
    );
    assert!(pc.new_files.is_empty());
}

#[test]
fn a_foreign_data_folder_is_status_14() {
    for place in ["data", "reader"] {
        for found in refused(true) {
            let mut pc = Fake::installed();
            pc.folders.insert(place, found);

            let status = install(&mut pc, &carried(), Service::Auto);

            assert_eq!(status, Status::DataFolder, "{place} {found:?}");
            // Nothing is done with the folder, and the service is not touched again.
            assert_eq!(pc.calls.last(), Some(&format!("inspect {place}")));
        }
    }
}

/// An ordinary account can move a folder that belongs to the system to where the data folder
/// goes, before CCOmem is there. It can have put files into it, or still hold it open with the
/// right to change its access list. Its owner says nothing of that, so setup never goes on
/// with such a folder.
#[test]
fn a_folder_from_before_is_never_used() {
    for owner in [FolderOwner::Administrators, FolderOwner::System] {
        // Something is in it. It stays as it is, and nothing is told to Windows, so the next
        // try does not take it for setup's own.
        for reader in [None, Some(real(owner))] {
            let mut pc = Fake::new().fails("remove empty data");
            pc.folders.insert("data", real(owner));
            pc.folders.extend(reader.map(|found| ("reader", found)));
            for made in [false, true] {
                pc.calls.clear();
                let status = install(&mut pc, &carried(), Service::Auto);
                assert_eq!(status, Status::DataFolder, "{owner:?} {made}");
                let end = &["entry?", "inspect data", "remove empty data"][..];
                assert!(pc.calls.ends_with(&all(&[end])), "{:?}", pc.calls);
            }
        }

        // Nothing is in it: what a first install left that went no further. Both folders are
        // made new, so an open handle leads to a folder that is gone.
        let mut pc = Fake::new();
        pc.folders.insert("data", real(owner));
        pc.folders.insert("reader", real(owner));
        assert_eq!(install(&mut pc, &carried(), Service::Auto), Status::Done);
        let calls = [
            "entry?",
            "inspect data",
            "remove empty data",
            "make data",
            "make reader",
        ];
        assert!(pc.calls.windows(5).any(|part| part == calls));
        assert!(!pc.calls.contains(&"access data".to_string()));
        assert!(!pc.calls.contains(&"access reader".to_string()));
    }

    // Windows does not say whether CCOmem is installed.
    let mut pc = Fake::installed().fails("entry?");
    let status = install(&mut pc, &carried(), Service::Auto);
    assert_eq!(status, Status::DataFolder);
    assert_eq!(pc.calls.last().map(String::as_str), Some("entry?"));

    // Somebody puts another folder there at the last moment.
    for call in ["make data", "make reader"] {
        let mut pc = Fake::new().fails(call);
        let ended = install(&mut pc, &carried(), Service::Auto);
        assert_eq!(ended, Ended::after(Status::DataFolder, 5));
        assert_eq!(pc.calls.last().map(String::as_str), Some(call));
    }
}

/// The entry in Windows' list is missing, and the service is there: an install made both the
/// service and the data folder. A repair goes on with that folder and keeps what is in it.
#[test]
fn a_service_without_an_entry_is_repaired() {
    for state in [ServiceState::Stopped, ServiceState::Running] {
        let mut pc = Fake::installed().fails("remove empty data");
        pc.entry = false;
        pc.service = state;

        assert_eq!(install(&mut pc, &carried(), Service::Auto), Status::Done);

        assert!(pc.entry);
        assert!(!pc.calls.contains(&"remove empty data".to_string()));

        // The folder is still looked at: a foreign one is refused.
        for found in refused(true) {
            let mut pc = Fake::installed();
            pc.entry = false;
            pc.service = state;
            pc.folders.insert("data", found);
            let status = install(&mut pc, &carried(), Service::Auto);
            assert_eq!(status, Status::DataFolder, "{found:?}");
        }
    }
}

#[test]
fn no_service_made_is_status_15() {
    for (service, call) in [
        (Service::Auto, "register Automatic"),
        (Service::Manual, "register OnDemand"),
        (Service::NoService, "remove service"),
    ] {
        let mut pc = Fake::new().fails(call);

        let ended = install(&mut pc, &carried(), service);

        assert_eq!(ended, Ended::after(Status::ServiceNotRegistered, 5));
        // The entry is written all the same: the next install then knows its data folder.
        assert!(pc.calls.ends_with(&all(&[&[call, "entry 38"]])));
    }
}

/// From the service on CCOmem is installed. What fails then keeps nothing else from being
/// done, and the one that matters most is told of.
#[test]
fn what_fails_last_is_status_5_17_7_or_8() {
    let whole = [
        "register Automatic",
        "entry 38",
        "start",
        "add path",
        "start menu",
    ];
    for (fails, status) in [
        (&["start"][..], Status::ReaderNotStarted),
        (&["entry 38"], Status::NoEntry),
        (&["add path"], Status::NotOnSearchPath),
        (&["start menu"], Status::NoStartEntry),
        (&["add path", "start menu"], Status::NotOnSearchPath),
        (&["entry 38", "add path"], Status::NoEntry),
        (
            &["start", "entry 38", "add path", "start menu"],
            Status::ReaderNotStarted,
        ),
    ] {
        let mut pc = fails.iter().fold(Fake::new(), |pc, call| pc.fails(call));

        let ended = install(&mut pc, &carried(), Service::Auto);

        assert_eq!(ended, Ended::after(status, 5), "{fails:?}");
        assert!(ended.status.is_installed());
        assert!(pc.calls.ends_with(&all(&[&whole])), "{:?}", pc.calls);
    }
    // A reader that starts when it is asked is not started by setup.
    for service in [Service::Manual, Service::NoService] {
        let mut pc = Fake::new().fails("start");
        assert_eq!(install(&mut pc, &carried(), service), Status::Done);
    }
}

/// Where the path has other letters, nothing of Windows is asked for the entry: the install stands,
/// and no number of Windows is told.
#[test]
fn no_entry_for_a_path_with_other_letters() {
    let mut pc = Fake::new();
    pc.install_folder = "X:\\Programme\u{e4}\\CCOmem";

    let ended = install(&mut pc, &carried(), Service::Auto);

    assert_eq!(ended, Ended::from(Status::NoStartEntry));
    assert_eq!(pc.calls.last().map(String::as_str), Some("add path"));
    assert_eq!(pc.start_entry, None);
}

const REMOVED: [&str; 15] = [
    "remove ccomem-reader.exe.gone",
    "remove ccomem-reader.exe.new",
    "remove ccomem-reader.exe.old",
    "remove ccomem.exe.gone",
    "remove ccomem.exe.new",
    "remove ccomem.exe.old",
    "remove ccomemw.exe.gone",
    "remove ccomemw.exe.new",
    "remove ccomemw.exe.old",
    "remove ccomem-setup.exe.gone",
    "remove ccomem-setup.exe.new",
    "remove ccomem-setup.exe.old",
    "remove ccomem-reader.exe",
    "remove ccomem.exe",
    "remove ccomemw.exe",
];

const BEFORE_THE_FOLDERS: [&str; 8] = [
    "service?",
    "stop",
    "remove service",
    "raw false",
    "remove key",
    "remove path",
    "remove entry",
    "remove from start menu",
];

#[test]
fn a_removal_has_this_order() {
    let data = &["inspect data", "remove data", "inspect install"][..];

    let mut pc = Fake::installed();
    pc.from_the_folder = true;
    assert_eq!(uninstall(&mut pc), Status::Done);
    let last = &["aside ccomem-setup.exe", "folder at restart"][..];
    assert_eq!(pc.calls, all(&[&BEFORE_THE_FOLDERS, data, &REMOVED, last]));

    let mut pc = Fake::installed();
    assert_eq!(uninstall(&mut pc), Status::Done);
    let last = &["remove ccomem-setup.exe", "remove folder"][..];
    assert_eq!(pc.calls, all(&[&BEFORE_THE_FOLDERS, data, &REMOVED, last]));
}

#[test]
fn a_removal_with_nothing_there_is_done() {
    let mut pc = Fake::new();

    assert_eq!(uninstall(&mut pc), Status::Done);

    assert_eq!(
        pc.calls,
        all(&[
            &["service?", "raw false", "remove key", "remove path"],
            &["remove entry", "remove from start menu"],
            &["inspect data", "inspect install"],
        ])
    );
}

/// One thing fails, and all the rest is still done.
#[test]
fn what_cannot_be_removed_is_named() {
    let whole = {
        let mut pc = Fake::installed();
        assert_eq!(uninstall(&mut pc), Status::Done);
        pc.calls
    };
    for call in &whole {
        // A program that is in use, and one that was set aside before, have their own test.
        let in_use = call.ends_with(".exe") || call.ends_with(".gone");
        if call.starts_with("inspect") || call == "service?" || in_use {
            continue;
        }
        let mut pc = Fake::installed().fails(call);

        let left = match call.as_str() {
            "stop" | "remove service" => Left::SERVICE,
            "raw false" | "remove key" | "remove path" => Left::ENTRY,
            "remove entry" | "remove from start menu" => Left::ENTRY,
            "remove data" => Left::DATA,
            _ => Left::PROGRAM_FOLDER,
        };
        assert_eq!(uninstall(&mut pc), Status::Left(left), "{call}");

        let mut expected = whole.clone();
        if REMOVED.contains(&call.as_str()) {
            // The folder is not empty then, so it is not tried.
            expected.pop();
        }
        assert_eq!(pc.calls, expected, "{call}");
    }

    // The state of the service is not known: it is stopped and removed all the same.
    let mut pc = Fake::installed().fails("service?");
    assert_eq!(uninstall(&mut pc), Status::Done);
    assert_eq!(pc.calls, whole);

    let mut pc = Fake::installed();
    pc.data_left = true;
    assert_eq!(uninstall(&mut pc), Status::Left(Left::DATA));
    assert_eq!(pc.calls, whole);

    // Several parts at once: each is named.
    let mut pc = Fake::installed()
        .fails("remove service")
        .fails("remove entry")
        .fails("remove ccomemw.exe");
    pc.data_left = true;
    let left = Left::SERVICE.and(Left::ENTRY).and(Left::DATA);
    let left = left.and(Left::PROGRAM_IN_USE);
    assert_eq!(uninstall(&mut pc), Status::Left(left));
}

/// A program that still runs is set aside, and goes with the folder at the next restart. So
/// nothing is left that nobody can remove any more.
#[test]
fn a_program_in_use_goes_at_the_restart() {
    for file in ["ccomem-reader.exe", "ccomemw.exe", "ccomem-setup.exe"] {
        let call = format!("remove {file}");
        let mut pc = Fake::installed().fails(&call);

        assert_eq!(uninstall(&mut pc), Status::Left(Left::PROGRAM_IN_USE));

        assert!(pc.calls.contains(&format!("aside {file}")), "{file}");
        let last = pc.calls.last().map(String::as_str);
        assert_eq!(last, Some("folder at restart"));

        // One that cannot even be set aside keeps the folder.
        let mut pc = Fake::installed()
            .fails(&call)
            .fails(&format!("aside {file}"));
        assert_eq!(uninstall(&mut pc), Status::Left(Left::PROGRAM_FOLDER));
        assert!(!pc.calls.iter().any(|call| call.contains("folder")));
    }

    // One that an earlier removal set aside still runs. Windows removes it at the restart,
    // and all else is removed, so this removal is done.
    let mut pc = Fake::installed().fails("remove ccomemw.exe.gone");
    assert_eq!(uninstall(&mut pc), Status::Done);
    let last = pc.calls.last().map(String::as_str);
    assert_eq!(last, Some("folder at restart"));
}

/// A folder that setup would not have gone on with is not setup's to remove.
#[test]
fn a_foreign_folder_is_not_removed() {
    for found in refused(true) {
        let mut pc = Fake::installed();
        pc.folders.insert("data", found);
        assert_eq!(uninstall(&mut pc), Status::Left(Left::DATA), "{found:?}");
        assert!(!pc.calls.contains(&"remove data".to_string()));
        assert!(pc.calls.contains(&"remove folder".to_string()));
    }
    for found in refused(false) {
        let mut pc = Fake::installed();
        pc.folders.insert("install", found);
        assert_eq!(
            uninstall(&mut pc),
            Status::Left(Left::PROGRAM_FOLDER),
            "{found:?}"
        );
        let last = pc.calls.last().map(String::as_str);
        assert_eq!(last, Some("inspect install"));
        assert!(pc.calls.contains(&"remove data".to_string()));
    }
}

/// Somebody put a file of their own into the install folder: it stays, and so does the
/// folder.
#[test]
fn something_else_in_the_folder_stays() {
    for from_the_folder in [false, true] {
        let mut pc = Fake::installed();
        pc.something_else = true;
        pc.from_the_folder = from_the_folder;

        assert_eq!(uninstall(&mut pc), Status::Left(Left::PROGRAM_FOLDER));

        let last = if from_the_folder {
            "aside ccomem-setup.exe"
        } else {
            "remove ccomem-setup.exe"
        };
        assert_eq!(pc.calls.last().map(String::as_str), Some(last));
    }
}

#[test]
fn raw_starts_a_running_service_again() {
    for on in [true, false] {
        let mut pc = Fake::installed();
        assert_eq!(raw(&mut pc, on), Status::Done);
        let switched = format!("raw {on}");
        assert_eq!(
            pc.calls,
            all(&[&[switched.as_str(), "service?", "stop", "start"]])
        );

        // Without a service a reader may run that the person started. It goes on as before, and
        // that is said.
        for (state, status) in [
            (ServiceState::Stopped, Status::Done),
            (ServiceState::NotInstalled, Status::RawAtNextStart),
        ] {
            let mut pc = Fake::new();
            pc.service = state;
            assert_eq!(raw(&mut pc, on), status);
            assert_eq!(pc.calls, all(&[&[switched.as_str(), "service?"]]));
        }

        let order = [switched.as_str(), "service?", "stop", "start"];
        for (at, call) in order.into_iter().enumerate() {
            let mut pc = Fake::installed().fails(call);
            let ended = raw(&mut pc, on);
            assert_eq!(ended, Ended::after(Status::RawNotSwitched, 5), "{call}");
            // Raw access is never left on by a switch that failed, and the service that setup
            // stopped, or could not stop, is started once more.
            let off: &[&str] = if on { &["raw false"] } else { &[] };
            let again: &[&str] = if at > 1 { &["stop", "start"] } else { &[] };
            assert_eq!(pc.calls, all(&[&order[..=at], off, again]), "{on} {call}");
        }
    }
}

/// The service can obey at the second try. Then raw access is off, and that is what was asked
/// for. A switch to on that failed has left it off too, and that was not.
#[test]
fn raw_off_can_need_a_second_try() {
    for call in ["stop", "start"] {
        let mut pc = Fake::installed();
        pc.failing_once = Some(call.to_string());
        assert_eq!(raw(&mut pc, false), Ended::from(Status::Done), "{call}");

        let mut pc = Fake::installed();
        pc.failing_once = Some(call.to_string());
        let failed = Ended::after(Status::RawNotSwitched, 5);
        assert_eq!(raw(&mut pc, true), failed, "{call}");
        assert!(pc.calls.contains(&"raw false".to_string()));
    }
}

/// Each word leads to its own step.
#[test]
fn each_step_is_the_one_it_names() {
    for (step, first) in [
        (Step::Install(Service::Auto), "service?"),
        (Step::Uninstall, "service?"),
        (Step::Raw(Switch::On), "raw true"),
        (Step::Raw(Switch::Off), "raw false"),
    ] {
        let mut pc = Fake::installed();
        assert_eq!(take(&mut pc, &carried(), step), Status::Done);
        assert_eq!(pc.calls[0], first);
        let removes = pc.calls.contains(&"remove entry".to_string());
        assert_eq!(removes, step == Step::Uninstall);
    }

    for (step, code) in [
        (Step::Install(Service::Manual), 11),
        (Step::Uninstall, 18),
        (Step::Raw(Switch::On), 19),
    ] {
        let status = step.without_places();
        assert_eq!(status.code(), code);
        assert!(step.ends_with(status));
    }
}

/// The numbers that each step can end with. Setup takes no other one from it.
#[test]
fn each_step_ends_with_its_own_numbers() {
    let numbers = |step: Step| -> Vec<u32> {
        let ends = |code: &u32| Status::from_code(*code).is_some_and(|one| step.ends_with(one));
        (0..300).filter(ends).collect()
    };
    for service in [Service::Auto, Service::Manual, Service::NoService] {
        let expected = [0, 5, 7, 8, 10, 11, 12, 13, 14, 15, 16, 17];
        assert_eq!(numbers(Step::Install(service)), expected);
    }
    for switch in [Switch::On, Switch::Off] {
        assert_eq!(numbers(Step::Raw(switch)), [0, 19, 52]);
    }
    let left: Vec<u32> = [0, 18].into_iter().chain(21..=51).collect();
    assert_eq!(numbers(Step::Uninstall), left);
}
