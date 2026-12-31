//! Attacks on the removal of a folder tree, each in a new folder of the test's own under the
//! system's temporary folder. No administrator rights are used.

#![cfg(windows)]

use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;

use ccomem_win_setup::{remove_tree, Limits};

/// A new folder that is removed when the test ends, also when the test fails.
struct TestFolder(PathBuf);

impl TestFolder {
    fn new() -> TestFolder {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("CCOmem-test-attack-{}-{count}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).expect("a new folder for the test");
        TestFolder(folder)
    }

    /// A folder in it.
    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.0.join(name);
        fs::create_dir(&folder).expect("a folder");
        folder
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        // The names that Windows' usual paths cannot say need this way of writing a path.
        let _ = fs::remove_dir_all(exact(&self.0));
    }
}

/// The path written so that Windows takes every name in it letter for letter.
fn exact(path: &Path) -> PathBuf {
    PathBuf::from(format!(r"\\?\{}", path.display()))
}

#[link(name = "kernel32")]
extern "system" {
    fn DeviceIoControl(
        file: *mut c_void,
        code: u32,
        input: *const c_void,
        input_length: u32,
        output: *mut c_void,
        output_length: u32,
        given: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
}

/// Turns the opened folder, which must be empty, into a junction to `target`. Gives whether
/// Windows did it.
fn turn_into_a_junction(folder: &File, target: &Path) -> bool {
    /// Windows' numbers for "make this a link", and for the kind of link a junction is.
    const SET_LINK: u32 = 0x0009_00a4;
    const JUNCTION: u32 = 0xa000_0003;

    let name: Vec<u8> = format!(r"\??\{}", target.display())
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let length = u16::try_from(name.len()).expect("a short path");
    let mut link = Vec::new();
    link.extend(JUNCTION.to_le_bytes());
    link.extend((length + 12).to_le_bytes());
    link.extend([0; 2]);
    for number in [0, length, length + 2, 0] {
        link.extend(number.to_le_bytes());
    }
    link.extend(&name);
    link.extend([0; 4]);

    let mut given = 0;
    // SAFETY: the folder is open, `link` is as long as the length given, `given` is a place
    // for one number, and the null pointers are allowed.
    let made = unsafe {
        DeviceIoControl(
            folder.as_raw_handle(),
            SET_LINK,
            link.as_ptr().cast(),
            link.len() as u32,
            null_mut(),
            0,
            &mut given,
            null_mut(),
        )
    };
    made != 0
}

/// Another program of the same person empties a folder while it is being removed, and turns
/// it into a junction to a folder of other files with the same names. Every path into the
/// folder leads elsewhere from then on, also while the removal has the folder open. Not one
/// of the other files may go.
#[test]
fn a_folder_that_becomes_a_link_is_not_entered() {
    const FILES: usize = 3000;
    /// Open a folder and not only a file, and without this program's own link followed.
    const FOLDER: u32 = 0x0200_0000 | 0x0020_0000;

    let test = TestFolder::new();
    let (root, other) = (test.folder("CCOmem"), test.folder("other"));
    let inside = root.join("reader");
    fs::create_dir(&inside).expect("a folder");
    let names: Vec<String> = (0..FILES).map(|number| format!("{number:05}")).collect();
    for name in &names {
        File::create(inside.join(name)).expect("a file");
        File::create(other.join(name)).expect("a file");
    }

    let opened = OpenOptions::new()
        .write(true)
        .custom_flags(FOLDER)
        .open(&inside)
        .expect("the folder is opened");
    let over = AtomicBool::new(false);
    let became_a_link = thread::scope(|scope| {
        let attack = scope.spawn(|| {
            // It begins once the removal has taken the first file, and so has its list.
            while inside.join(&names[0]).exists() && !over.load(Ordering::Relaxed) {
                thread::yield_now();
            }
            for name in names.iter().rev() {
                let _ = fs::remove_file(inside.join(name));
                if turn_into_a_junction(&opened, &other) {
                    return true;
                }
            }
            false
        });
        let _ = remove_tree(&root, Limits::USUAL);
        over.store(true, Ordering::Relaxed);
        attack.join().expect("the other program ends")
    });

    let left = fs::read_dir(&other).expect("the other folder").count();
    println!("it became a link: {became_a_link}; other files left: {left} of {FILES}");
    assert_eq!(left, FILES, "files outside of the tree were removed");
}

/// Names that Windows' usual paths read as another place: dots and blanks at the end are cut
/// off, so that `.. ` could be taken for the folder above.
#[test]
fn names_of_dots_and_blanks_lead_nowhere_else() -> io::Result<()> {
    let test = TestFolder::new();
    let root = test.folder("CCOmem");
    let beside = test.folder("beside");
    fs::write(beside.join("file"), "stays")?;
    fs::write(test.0.join("file"), "stays")?;

    let inside = exact(&root).join("inside");
    fs::create_dir(&inside)?;
    for name in ["...", ".. ", ". ", "beside ", "x."] {
        let mut path = inside.as_os_str().to_os_string();
        path.push("\\");
        path.push(name);
        assert_eq!(path.encode_wide().last(), name.encode_utf16().last());
        fs::create_dir(&path)?;
        path.push("\\file");
        fs::write(&path, "")?;
    }

    let removed = remove_tree(&root, Limits::USUAL).expect("no limit is reached");

    assert_eq!(fs::read(beside.join("file"))?, b"stays");
    assert_eq!(fs::read(test.0.join("file"))?, b"stays");
    // What could not be reached is not passed over in silence.
    assert!(!root.exists() || !removed.left.is_empty(), "{removed:?}");
    Ok(())
}
