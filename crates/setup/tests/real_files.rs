//! The steps on files, taken by the real calls of Windows in a new folder of the test's own.
//! The service, the machine's half of the registry and the real folders have no part in it,
//! and no administrator rights are used.

#![cfg(windows)]

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use ccomem_setup::carried::Carried;
use ccomem_setup::elevated::put_programs;
use ccomem_setup::machine::{Machine, Place, Places, WindowsMachine};
use ccomem_setup::names::FolderPath;
use ccomem_setup::sha256::Sha256;
use ccomem_setup::status::Status;
use ccomem_win_setup::{is_elevated, Inspected, NewOwner, Root};

/// A new folder under the system's temporary folder with a made-up install folder in it. It
/// is removed when the test ends, also when the test fails.
struct Pc {
    install: PathBuf,
    // It holds folders open, so it goes before the folder does: fields go in this order.
    machine: WindowsMachine,
    folder: TestFolder,
}

struct TestFolder(PathBuf);

impl Pc {
    fn new() -> Pc {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("CCOmem-test-{}-{count}", std::process::id());
        let folder = std::env::temp_dir().join(&name);
        fs::create_dir(&folder).expect("a new folder for the test");
        let made_up = FolderPath::new(folder.to_str().expect("plain text")).expect("a folder");
        let install = folder.join("CCOmem");
        fs::create_dir(&install).expect("a folder");
        // The setup program that was downloaded.
        let setup = folder.join("setup.exe");
        fs::write(&setup, SETUP).expect("a file");
        let machine = WindowsMachine::new(Places {
            install_folder: made_up.ccomem(),
            data_folder: made_up.reader(),
            start_menu: made_up.clone(),
            own_file: setup,
            registry: Root::inside_this_account(&format!("Software\\{name}")),
            service: name,
            owner: NewOwner::Caller,
        });
        Pc {
            install,
            machine,
            folder: TestFolder(folder),
        }
    }

    /// The names in the install folder, in order.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.install)
            .expect("the folder")
            .map(|entry| entry.expect("an entry").file_name())
            .map(|name| name.into_string().expect("plain text"))
            .collect();
        names.sort();
        names
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.install.join(name)).expect("the file is there")
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let removed = fs::remove_dir_all(&self.0);
        // A second panic would hide why the test failed.
        if !std::thread::panicking() {
            removed.expect("nothing of the test stays behind");
        }
    }
}

fn carried() -> Vec<Carried> {
    [
        ("ccomem-reader.exe", &b"MZ a new reader"[..]),
        ("ccomem.exe", b"MZ a new app"),
        ("ccomemw.exe", b"MZ a new quiet app"),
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

const NAMES: [&str; 3] = ["ccomem-reader.exe", "ccomem.exe", "ccomemw.exe"];

/// The names in the install folder after an install.
const ALL: [&str; 4] = [
    "ccomem-reader.exe",
    "ccomem-setup.exe",
    "ccomem.exe",
    "ccomemw.exe",
];

const SETUP: &[u8] = b"MZ setup";

#[test]
fn the_programs_are_put_in_place() {
    let mut pc = Pc::new();
    let carried = carried();

    assert_eq!(put_programs(&mut pc.machine, &carried), Ok(53));
    assert_eq!(pc.names(), ALL);

    // Once more over old files, with a new file that an earlier run left.
    for name in NAMES {
        fs::write(pc.install.join(name), b"MZ old").expect("an old file");
    }
    fs::write(pc.install.join("ccomem.exe.new"), b"half").expect("a file that was left");
    assert_eq!(put_programs(&mut pc.machine, &carried), Ok(53));
    assert_eq!(pc.names(), ALL);
    assert_eq!(pc.read("ccomem-setup.exe"), SETUP);
    for file in &carried {
        assert_eq!(pc.read(file.name), file.bytes, "{}", file.name);
    }
}

#[test]
fn a_file_in_use_stops_it_before_a_write() {
    let mut pc = Pc::new();
    for name in NAMES {
        fs::write(pc.install.join(name), b"MZ old").expect("an old file");
    }
    fs::write(pc.install.join("ccomem-setup.exe"), b"MZ old").expect("an old file");

    for name in ["ccomemw.exe", "ccomem-setup.exe"] {
        let held = fs::File::open(pc.install.join(name)).expect("it opens");
        let ended = put_programs(&mut pc.machine, &carried());
        assert_eq!(ended, Err(Status::StillRunning.into()), "{name}");
        drop(held);
        assert_eq!(pc.names().len(), 4);
        for name in NAMES {
            assert_eq!(pc.read(name), b"MZ old");
        }
    }
}

#[test]
fn one_wrong_file_leaves_the_old_ones() {
    let mut pc = Pc::new();
    for name in NAMES {
        fs::write(pc.install.join(name), b"MZ old").expect("an old file");
    }
    let mut carried = carried();
    carried[2].sha256[31] ^= 1;

    let ended = put_programs(&mut pc.machine, &carried);

    assert_eq!(ended, Err(Status::BadFile.into()));
    assert_eq!(pc.names(), NAMES);
    for name in NAMES {
        assert_eq!(pc.read(name), b"MZ old");
    }
}

/// A program that somebody opened after setup saw that nothing is in use: the ones that were
/// replaced before it are the old ones again.
#[test]
fn old_files_are_put_back() {
    let mut pc = Pc::new();
    for name in &NAMES[..2] {
        fs::write(pc.install.join(name), b"MZ old").expect("an old file");
        assert_eq!(pc.machine.keep_old(name), Ok(true));
        pc.machine.write_new(name, b"MZ new").expect("written");
        pc.machine.put_in_place(name).expect("in place");
    }
    assert_eq!(pc.machine.keep_old(NAMES[2]), Ok(false));
    pc.machine.write_new(NAMES[2], b"MZ new").expect("written");
    pc.machine.put_in_place(NAMES[2]).expect("in place");

    // Held in a way that the new file can neither be replaced nor renamed.
    let held = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(pc.install.join(NAMES[1]))
        .expect("it opens");
    assert!(pc.machine.put_back(NAMES[1], true).is_err());
    drop(held);

    for (name, had_old) in NAMES.into_iter().zip([true, true, false]) {
        assert_eq!(pc.machine.put_back(name, had_old), Ok(()), "{name}");
    }
    assert_eq!(pc.names(), NAMES[..2]);
    for name in &NAMES[..2] {
        assert_eq!(pc.read(name), b"MZ old");
    }
}

/// What is copied into the install folder is the setup program that runs. Nobody can put
/// another one in its place once it has begun.
#[test]
fn a_planted_setup_is_not_copied() {
    let mut pc = Pc::new();
    let own = pc.folder.0.join("setup.exe");

    let _ = fs::rename(&own, pc.folder.0.join("moved.exe"));
    let _ = fs::write(&own, b"MZ planted");

    assert_eq!(put_programs(&mut pc.machine, &carried()), Ok(53));
    assert_eq!(pc.read("ccomem-setup.exe"), SETUP);
    assert_eq!(fs::read(&own).expect("it is there"), SETUP);
}

/// Setup that runs from the install folder can be given another name while it runs. Marking
/// it for the restart needs administrator rights: without them it keeps its name.
#[test]
fn what_cannot_be_marked_keeps_its_name() {
    if is_elevated() != Ok(false) {
        println!("skipped: this test process has administrator rights");
        return;
    }
    let mut pc = Pc::new();
    fs::write(pc.install.join("ccomem-setup.exe"), b"MZ old").expect("a file");

    assert!(pc.machine.set_aside("ccomem-setup.exe").is_err());
    assert_eq!(pc.names(), ["ccomem-setup.exe"]);

    // One that was set aside before does not count as something of somebody else.
    fs::write(pc.install.join("ccomemw.exe.gone"), b"MZ").expect("a file");
    assert_eq!(pc.machine.only_setup_is_left(), Ok(true));
    assert_eq!(pc.machine.remove_aside("ccomemw.exe"), Ok(()));
    assert_eq!(pc.names(), ["ccomem-setup.exe"]);
}

/// The rest of the machine's file steps, each once with the real calls.
#[test]
fn the_other_steps_on_files_work() {
    let mut pc = Pc::new();
    let machine = &mut pc.machine;
    assert_eq!(machine.runs_from_install_folder(), Ok(false));
    assert_eq!(machine.own_bytes().as_deref(), Ok(SETUP));

    assert_eq!(machine.only_setup_is_left(), Ok(true));
    machine
        .write_new("ccomem-setup.exe", b"MZ")
        .expect("written");
    assert_eq!(machine.only_setup_is_left(), Ok(false));
    machine.put_in_place("ccomem-setup.exe").expect("in place");
    assert_eq!(machine.only_setup_is_left(), Ok(true));
    assert!(machine.remove_install_folder().is_err(), "it is not empty");
    machine.remove_file("ccomem-setup.exe").expect("removed");

    // The data folder, here one that the test made itself.
    let data = pc.folder.0.join("reader");
    fs::create_dir_all(data.join("reader")).expect("folders");
    fs::write(data.join("reader").join("book"), b"x").expect("a file");
    assert_eq!(machine.remove_data(), Ok(true));
    assert_eq!(machine.inspect(Place::Data), Ok(Inspected::Missing));

    machine.remove_install_folder().expect("it is empty");
    assert!(!pc.install.exists());
    machine.make_folder(Place::Install).expect("made");
    assert!(matches!(
        machine.inspect(Place::Install),
        Ok(Inspected::Folder { is_link: false, .. })
    ));
    machine.put_access_list(Place::Install).expect("set");
}

/// The entry in the Start menu, in a folder of the test's own. Entries of others are left alone.
#[test]
fn the_entry_of_the_start_menu() {
    let mut pc = Pc::new();
    let (file, new) = ["CCOmem.lnk", "CCOmem.lnk.new"]
        .map(|name| pc.folder.0.join(name))
        .into();
    let other = pc.folder.0.join("Alpha.lnk");
    fs::write(&other, b"another program").expect("a file");
    assert_eq!(pc.machine.remove_start_entry(), Ok(()), "none is there");

    // A first one, and one over an old one, with a new file that an earlier run left.
    for bytes in [&b"first"[..], b"second"] {
        assert_eq!(pc.machine.write_start_entry(bytes), Ok(()));
        assert_eq!(fs::read(&file).expect("it is there"), bytes);
        assert!(!new.exists());
        fs::write(&new, b"half").expect("a file that was left");
    }

    // A file that cannot be replaced keeps its bytes, and nothing new stays beside it.
    let held = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&file)
        .expect("it opens");
    assert!(pc.machine.write_start_entry(b"third").is_err());
    assert!(pc.machine.remove_start_entry().is_err());
    drop(held);
    assert_eq!(fs::read(&file).expect("it is there"), b"second");
    assert!(!new.exists());

    fs::write(&new, b"half").expect("a file that was left");
    assert_eq!(pc.machine.remove_start_entry(), Ok(()));
    assert!(!file.exists() && !new.exists());
    assert_eq!(fs::read(&other).expect("it is there"), b"another program");
}

/// A program that was ended a moment ago still has its file. Setup gives it a while.
#[test]
fn a_program_that_just_ended_is_waited_for() {
    let mut pc = Pc::new();
    let file = pc.install.join("ccomemw.exe");
    for remove in [false, true] {
        fs::write(&file, b"MZ old").expect("an old file");
        let held = fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&file)
            .expect("it opens");
        let program = thread::spawn(move || {
            thread::sleep(Duration::from_millis(400));
            drop(held);
        });
        match remove {
            false => assert_eq!(pc.machine.in_use("ccomemw.exe"), Ok(false)),
            true => assert_eq!(pc.machine.remove_file("ccomemw.exe"), Ok(())),
        }
        program.join().expect("it ended");
        assert_eq!(file.exists(), !remove);
    }
}

/// Only empty folders in the place of the data folder are removed before it is made.
#[test]
fn a_data_folder_that_is_not_empty_stays() {
    let mut pc = Pc::new();
    let data = pc.folder.0.join("reader");
    let planted = data.join("reader").join("S-1-5-18.book.new");
    assert_eq!(pc.machine.has_entry(), Ok(false));
    fs::create_dir_all(data.join("reader")).expect("folders");
    fs::write(&planted, b"x").expect("a file");

    assert!(pc.machine.remove_empty_data().is_err());

    assert!(planted.exists());
    fs::remove_file(&planted).expect("removed");
    for _ in 0..2 {
        assert_eq!(pc.machine.remove_empty_data(), Ok(()));
        assert_eq!(pc.machine.inspect(Place::Data), Ok(Inspected::Missing));
    }
}

/// Setup that runs from the install folder is told by the file, not by its name.
#[test]
fn setup_in_the_folder_knows_where_it_is() {
    let pc = Pc::new();
    let copy = pc.install.join("ccomem-setup.exe");
    fs::write(&copy, b"MZ").expect("a file");
    let folder = FolderPath::new(pc.folder.0.to_str().expect("plain text")).expect("a folder");
    let mut machine = WindowsMachine::new(Places {
        install_folder: folder.ccomem(),
        data_folder: folder.reader(),
        start_menu: folder.clone(),
        own_file: pc.install.join("CCOMEM-SETUP.EXE"),
        registry: Root::inside_this_account("Software\\CCOmem-test-none"),
        service: "CCOmem-test-none".to_string(),
        owner: NewOwner::Caller,
    });

    assert_eq!(machine.runs_from_install_folder(), Ok(true));
}
