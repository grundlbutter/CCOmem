//! The files that the reader keeps for itself.

use ccomem_win_read::{is_elevated, make_file, open_file, Owner};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// A folder of one test's own. It is removed when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("ccomem-own-file-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).unwrap();
        Folder(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_new_file_never_takes_the_place_of_one() {
    let folder = Folder::new("new");
    let path = folder.0.join("a");
    let mut file = make_file(&path, Owner::ThisAccount).unwrap();
    file.write_all(b"mine").unwrap();
    // 32: nobody opens it while it is written.
    assert_eq!(fs::read(&path).unwrap_err().raw_os_error(), Some(32));
    drop(file);

    // 80: the file exists.
    let again = make_file(&path, Owner::ThisAccount);
    assert_eq!(again.unwrap_err().code, 80);

    let mut text = String::new();
    let opened = open_file(&path, Owner::ThisAccount).unwrap();
    opened.unwrap().read_to_string(&mut text).unwrap();
    assert_eq!(text, "mine");
}

#[test]
fn a_file_of_ones_own_does_not_belong_to_administrators() {
    if is_elevated().unwrap() {
        println!("skipped: what this process makes belongs to administrators");
        return;
    }
    let folder = Folder::new("owner");
    let path = folder.0.join("a");
    // 1307: this account may not be made the owner. No file is made without one.
    let made = make_file(&path, Owner::Administrators);
    assert_eq!(made.unwrap_err().code, 1307);
    assert!(!path.exists());

    fs::write(&path, "planted").unwrap();
    assert!(open_file(&path, Owner::Administrators).unwrap().is_none());
    assert!(open_file(&path, Owner::ThisAccount).unwrap().is_some());
}

#[test]
fn a_file_of_windows_belongs_to_the_pc() {
    // Windows makes and changes this one as the system.
    let windows = std::env::var("SystemRoot").unwrap();
    let file = Path::new(&windows).join("win.ini");
    assert!(open_file(&file, Owner::Administrators).unwrap().is_some());
}

#[test]
fn what_is_no_file_is_not_opened() {
    let folder = Folder::new("none");
    let missing = open_file(&folder.0.join("a"), Owner::ThisAccount);
    assert_eq!(missing.unwrap_err().code, 2);
    assert!(open_file(&folder.0, Owner::ThisAccount).is_err());
}
