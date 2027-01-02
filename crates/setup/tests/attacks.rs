//! Attacks on the steps with administrator rights, on a made-up PC that keeps what is on it,
//! so that what a failure leaves behind can be held against what setup says about it.

#![cfg(windows)]

use std::collections::BTreeMap;

use ccomem_setup::carried::Carried;
use ccomem_setup::elevated::{install, raw};
use ccomem_setup::machine::{Machine, Outcome, Place};
use ccomem_setup::names::FolderPath;
use ccomem_setup::sha256::Sha256;
use ccomem_setup::status::Status;
use ccomem_setup::words::Service;
use ccomem_win_setup::{FolderOwner, Inspected, ServiceStart, ServiceState, WinError};

/// A made-up PC with an older CCOmem on it.
struct Pc {
    /// What is in the install folder.
    files: BTreeMap<String, Vec<u8>>,
    raw: bool,
    service: ServiceState,
    /// The call that fails, once: its name, and the file it is about.
    failing: (&'static str, &'static str),
}

impl Pc {
    fn failing(call: &'static str, about: &'static str) -> Pc {
        let old = ["ccomem-reader.exe", "ccomem.exe", "ccomemw.exe"];
        Pc {
            files: old
                .map(|name| (name.to_string(), b"MZ old".to_vec()))
                .into(),
            raw: false,
            service: ServiceState::Running,
            failing: (call, about),
        }
    }

    fn call(&mut self, call: &str, about: &str) -> Outcome<()> {
        if self.failing == (call, about) {
            self.failing = ("", "");
            return Err(WinError {
                call: "made up",
                code: 5,
            });
        }
        Ok(())
    }
}

impl Machine for Pc {
    fn service_state(&mut self) -> Outcome<ServiceState> {
        Ok(self.service)
    }
    fn stop_service(&mut self) -> Outcome<()> {
        self.call("stop", "")?;
        self.service = ServiceState::Stopped;
        Ok(())
    }
    fn start_service(&mut self) -> Outcome<()> {
        self.call("start", "")?;
        self.service = ServiceState::Running;
        Ok(())
    }
    fn register_service(&mut self, _: ServiceStart) -> Outcome<()> {
        Ok(())
    }
    fn remove_service(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn inspect(&mut self, _: Place) -> Outcome<Inspected> {
        Ok(Inspected::Folder {
            is_link: false,
            owner: FolderOwner::Administrators,
        })
    }
    fn make_folder(&mut self, _: Place) -> Outcome<()> {
        Ok(())
    }
    fn put_access_list(&mut self, _: Place) -> Outcome<()> {
        Ok(())
    }
    fn in_use(&mut self, _: &str) -> Outcome<bool> {
        Ok(false)
    }
    fn remove_new(&mut self, file: &str) -> Outcome<()> {
        self.files.remove(&format!("{file}.new"));
        Ok(())
    }
    fn write_new(&mut self, file: &str, bytes: &[u8]) -> Outcome<()> {
        self.files.insert(format!("{file}.new"), bytes.to_vec());
        Ok(())
    }
    fn read_new(&mut self, file: &str) -> Outcome<Vec<u8>> {
        Ok(self
            .files
            .get(&format!("{file}.new"))
            .cloned()
            .unwrap_or_default())
    }
    fn put_in_place(&mut self, file: &str) -> Outcome<()> {
        self.call("put in place", file)?;
        let bytes = self
            .files
            .remove(&format!("{file}.new"))
            .unwrap_or_default();
        self.files.insert(file.to_string(), bytes);
        Ok(())
    }
    fn keep_old(&mut self, file: &str) -> Outcome<bool> {
        self.call("keep old", file)?;
        let old = self.files.get(file).cloned();
        let had_old = old.is_some();
        if let Some(bytes) = old {
            self.files.insert(format!("{file}.old"), bytes);
        }
        Ok(had_old)
    }
    fn put_back(&mut self, file: &str, had_old: bool) -> Outcome<()> {
        self.files.remove(file);
        if had_old {
            let old = self.files.remove(&format!("{file}.old"));
            self.files.insert(file.to_string(), old.expect("a copy"));
        }
        Ok(())
    }
    fn remove_old(&mut self, file: &str) -> Outcome<()> {
        self.files.remove(&format!("{file}.old"));
        Ok(())
    }
    fn runs_from_install_folder(&mut self) -> Outcome<bool> {
        Ok(false)
    }
    fn own_bytes(&mut self) -> Outcome<Vec<u8>> {
        Ok(b"MZ setup".to_vec())
    }
    fn write_entry(&mut self, _: u64) -> Outcome<()> {
        Ok(())
    }
    fn has_entry(&mut self) -> Outcome<bool> {
        Ok(true)
    }
    fn remove_entry(&mut self) -> Outcome<()> {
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
    fn set_raw(&mut self, on: bool) -> Outcome<()> {
        self.raw = on;
        Ok(())
    }
    fn remove_raw_key(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn remove_empty_data(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn remove_data(&mut self) -> Outcome<bool> {
        Ok(true)
    }
    fn remove_file(&mut self, file: &str) -> Outcome<()> {
        self.files.remove(file);
        Ok(())
    }
    fn only_setup_is_left(&mut self) -> Outcome<bool> {
        Ok(true)
    }
    fn remove_install_folder(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn set_aside(&mut self, _: &str) -> Outcome<()> {
        Ok(())
    }
    fn remove_aside(&mut self, _: &str) -> Outcome<()> {
        Ok(())
    }
    fn add_to_search_path(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn remove_from_search_path(&mut self) -> Outcome<()> {
        Ok(())
    }
    fn install_folder_goes_at_restart(&mut self) -> Outcome<()> {
        Ok(())
    }
}

fn carried() -> Vec<Carried> {
    ["ccomem-reader.exe", "ccomem.exe", "ccomemw.exe"]
        .map(|name| {
            let bytes = b"MZ new";
            let mut sha256 = Sha256::new();
            sha256.update(bytes);
            Carried {
                name,
                bytes,
                sha256: sha256.finish(),
            }
        })
        .into()
}

/// Somebody else on the PC starts `ccomem.exe` after setup saw that nothing is in use, so
/// this one file cannot be replaced. Status 13 says "everything new was removed again". Then
/// no new program may be left beside the old ones.
#[test]
fn status_13_leaves_no_new_program_behind() {
    for file in ["ccomem.exe", "ccomemw.exe", "ccomem-setup.exe"] {
        let mut pc = Pc::failing("put in place", file);
        let before = pc.files.clone();

        assert_eq!(install(&mut pc, &carried(), Service::Auto), Status::BadFile);

        assert_eq!(pc.files, before, "after {file} could not be replaced");
    }

    // The same when an old file cannot be kept, and on a PC with no old files.
    let mut pc = Pc::failing("keep old", "ccomemw.exe");
    let before = pc.files.clone();
    assert_eq!(install(&mut pc, &carried(), Service::Auto), Status::BadFile);
    assert_eq!(pc.files, before);
    let mut pc = Pc::failing("put in place", "ccomem-setup.exe");
    pc.files.clear();
    assert_eq!(install(&mut pc, &carried(), Service::Auto), Status::BadFile);
    assert!(pc.files.is_empty());
}

/// After an install that worked, only the new programs are there.
#[test]
fn an_install_leaves_no_copies() {
    let mut pc = Pc::failing("", "");
    assert_eq!(install(&mut pc, &carried(), Service::Auto), Status::Done);
    let names: Vec<&str> = pc.files.keys().map(String::as_str).collect();
    let four = [
        "ccomem-reader.exe",
        "ccomem-setup.exe",
        "ccomem.exe",
        "ccomemw.exe",
    ];
    assert_eq!(names, four);
    assert_eq!(pc.files["ccomem.exe"], b"MZ new");
}

/// Raw access is a door that is shut unless the person opened it. When setup says that it
/// "could not be switched", the switch must not be on: the reader reads it at its next start.
#[test]
fn a_failed_switch_leaves_raw_access_off() {
    for call in ["stop", "start"] {
        let mut pc = Pc::failing(call, "");

        assert_eq!(raw(&mut pc, true), Status::RawNotSwitched);

        assert!(!pc.raw, "raw access is on after the {call} failed");
    }
}
