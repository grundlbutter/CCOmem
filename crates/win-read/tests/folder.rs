//! Whether a folder belongs to the system or to administrators.

use ccomem_win_read::{is_administrators_folder, is_elevated, program_data};
use std::fs;

#[test]
fn the_folder_of_the_machine() {
    let folder = program_data().unwrap();
    assert_eq!(is_administrators_folder(&folder), Ok(true));
}

#[test]
fn a_link_is_no_folder() {
    // Windows makes this one itself. It belongs to the system and leads to a folder that
    // does too.
    let link = program_data().unwrap().join("Application Data");
    assert_eq!(is_administrators_folder(&link), Ok(false));
}

#[test]
fn a_folder_of_ones_own_is_refused() {
    // What a program with administrator rights makes belongs to the group Administrators.
    if is_elevated().unwrap() {
        return;
    }
    let folder = std::env::temp_dir().join(format!("ccomem-folder-test-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let file = folder.join("file");
    fs::write(&file, "a file").unwrap();
    let answers = [&folder, &file].map(|path| is_administrators_folder(path));
    let missing = is_administrators_folder(&folder.join("none"));
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(answers, [Ok(false), Ok(false)]);
    assert_eq!(missing.unwrap_err().code, 2);
}

#[test]
fn a_file_of_the_system_is_no_folder() {
    let windows = std::env::var("SystemRoot").unwrap();
    let file = std::path::Path::new(&windows).join("win.ini");
    assert_eq!(is_administrators_folder(&file), Ok(false));
}
