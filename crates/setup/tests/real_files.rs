//! The steps on files, taken by the real calls of Windows in a new folder of the test's own.
//! The service, the machine's half of the registry and the real folders have no part in it,
//! and no administrator rights are used.

#![cfg(windows)]

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use ccomem_setup::carried::Carried;
use ccomem_setup::elevated::put_programs;
use ccomem_setup::machine::{Machine, Place, Places, WindowsMachine};
use ccomem_setup::names::FolderPath;
use ccomem_setup::sha256::Sha256;
use ccomem_setup::status::Status;
use ccomem_win_setup::{own_file, Inspected, NewOwner, Root};

/// A new folder under the system's temporary folder with a made-up install folder in it. It
/// is removed when the test ends, also when the test fails.
struct Pc {
    folder: PathBuf,
    install: PathBuf,
    machine: WindowsMachine,
}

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
        let machine = WindowsMachine::new(Places {
            install_folder: made_up.ccomem(),
            data_folder: made_up.reader(),
            own_file: own_file().expect("this test's file"),
            registry: Root::inside_this_account(&format!("Software\\{name}")),
            service: name,
            owner: NewOwner::Caller,
        });
        Pc {
            folder,
            install,
            machine,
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

impl Drop for Pc {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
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

#[test]
fn the_programs_are_put_in_place() {
    let mut pc = Pc::new();
    let carried = carried();

    assert_eq!(put_programs(&mut pc.machine, &carried), Ok(45));
    assert_eq!(pc.names(), NAMES);

    // Once more over old files, with a new file that an earlier run left.
    for name in NAMES {
        fs::write(pc.install.join(name), b"MZ old").expect("an old file");
    }
    fs::write(pc.install.join("ccomem.exe.new"), b"half").expect("a file that was left");
    assert_eq!(put_programs(&mut pc.machine, &carried), Ok(45));
    assert_eq!(pc.names(), NAMES);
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
        let status = put_programs(&mut pc.machine, &carried());
        assert_eq!(status, Err(Status::StillRunning), "{name}");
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

    let status = put_programs(&mut pc.machine, &carried);

    assert_eq!(status, Err(Status::BadFile));
    assert_eq!(pc.names(), NAMES);
    for name in NAMES {
        assert_eq!(pc.read(name), b"MZ old");
    }
}

/// The rest of the machine's file steps, each once with the real calls.
#[test]
fn the_other_steps_on_files_work() {
    let mut pc = Pc::new();
    let machine = &mut pc.machine;
    assert_eq!(machine.runs_from_install_folder(), Ok(false));
    let own = machine.own_bytes().expect("this test's file");
    assert!(own.starts_with(b"MZ"));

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
    let data = pc.folder.join("reader");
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

/// Setup that runs from the install folder is told by the file, not by its name.
#[test]
fn setup_in_the_folder_knows_where_it_is() {
    let pc = Pc::new();
    let copy = pc.install.join("ccomem-setup.exe");
    fs::write(&copy, b"MZ").expect("a file");
    let folder = FolderPath::new(pc.folder.to_str().expect("plain text")).expect("a folder");
    let mut machine = WindowsMachine::new(Places {
        install_folder: folder.ccomem(),
        data_folder: folder.reader(),
        own_file: pc.install.join("CCOMEM-SETUP.EXE"),
        registry: Root::inside_this_account("Software\\CCOmem-test-none"),
        service: "CCOmem-test-none".to_string(),
        owner: NewOwner::Caller,
    });

    assert_eq!(machine.runs_from_install_folder(), Ok(true));
}
