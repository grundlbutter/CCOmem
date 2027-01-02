//! What setup writes into Windows' registry: the entry in the list of installed programs, the
//! switch for raw access, the entry among a person's sign-in programs, and one folder more in
//! the search path.
//!
//! Each function works under a [`Root`]. The real program uses the machine's half of the
//! registry and the person's own half. A test uses a key of its own.

use std::ptr::{from_ref, null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyExW, RegDeleteValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
    KEY_SET_VALUE, KEY_WOW64_64KEY, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};

use crate::text::{bytes_of, wide};
use crate::{check, Result, WinError, NO_NUMBER};

/// The key of Windows' list of installed programs.
const INSTALLED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

/// CCOmem's own key of the machine.
const OWN: &str = r"SOFTWARE\CCOmem";

/// The value in it that switches raw access on. The reader reads it when it starts.
const RAW: &str = "RawApi";

/// The key of the programs that Windows starts when a person signs in.
const SIGN_IN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";

/// The key of the machine's environment: named settings that every program is handed.
const ENVIRONMENT: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";

/// The value in it that holds the search path: the folders in which Windows looks for a program
/// that is named without one, with a semicolon between them.
const SEARCH_PATH: &str = "Path";

/// The longest search path that setup makes, in UTF-16 units. Windows' command shell takes no
/// longer one than twice that. Windows hands it the machine's path with the settings in it
/// filled in and the person's own path behind it, so room is left for both.
const LONGEST_SEARCH_PATH: usize = 4096;

/// The longest one that it reads. Windows hands no program a longer setting.
const LONGEST_SETTING: usize = 32767;

/// Where in the registry setup works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    /// Whether it is in the machine's half, and not in the half of the person.
    machine: bool,
    /// The key under which all others are, with a backslash at its end, or nothing.
    below: String,
}

impl Root {
    /// The machine's half of the registry. Windows lets only administrators write there.
    pub fn machine() -> Root {
        Root {
            machine: true,
            below: String::new(),
        }
    }

    /// The half of the person who runs this program.
    pub fn this_account() -> Root {
        Root {
            machine: false,
            below: String::new(),
        }
    }

    /// A key of its own in the half of the person, for a test: every key that a function of
    /// this module uses is then inside `key`.
    pub fn inside_this_account(key: &str) -> Root {
        Root {
            machine: false,
            below: format!("{key}\\"),
        }
    }

    /// The half of the registry.
    fn half(&self) -> HKEY {
        if self.machine {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        }
    }

    /// Opens a key to write values into it. It is made when it is missing.
    fn make(&self, path: &str) -> Result<Key> {
        let path = wide(format!("{}{path}", self.below))?;
        let mut key = Key(null_mut());
        // SAFETY: the path ends with a zero, `key.0` is a place for one handle, and the null
        // pointers are allowed.
        let answer = unsafe {
            RegCreateKeyExW(
                self.half(),
                path.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_WOW64_64KEY,
                null(),
                &mut key.0,
                null_mut(),
            )
        };
        check("RegCreateKeyExW", answer)?;
        Ok(key)
    }

    /// Opens a key that is there, for this kind of access.
    fn open(&self, path: &str, access: u32) -> Result<Key> {
        let path = wide(format!("{}{path}", self.below))?;
        let mut key = Key(null_mut());
        // SAFETY: the path ends with a zero, and `key.0` is a place for one handle.
        let answer = unsafe {
            RegOpenKeyExW(
                self.half(),
                path.as_ptr(),
                0,
                access | KEY_WOW64_64KEY,
                &mut key.0,
            )
        };
        check("RegOpenKeyExW", answer).map(|()| key)
    }

    /// Whether a key is there.
    fn has_key(&self, path: &str) -> Result<bool> {
        match self.open(path, KEY_QUERY_VALUE) {
            Ok(_) => Ok(true),
            Err(error) if is_missing(error.code) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Removes one value. A value or a key that is not there is no error.
    fn remove_value(&self, path: &str, name: &str) -> Result<()> {
        let name = wide(name)?;
        let key = match self.open(path, KEY_SET_VALUE) {
            Err(error) if is_missing(error.code) => return Ok(()),
            opened => opened?,
        };
        // SAFETY: the key is open, and the name ends with a zero.
        let answer = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };
        if is_missing(answer) {
            return Ok(());
        }
        check("RegDeleteValueW", answer)
    }

    /// Removes one key with its values. A key that is not there is no error, and one that has
    /// keys inside is.
    fn remove_key(&self, path: &str) -> Result<()> {
        let path = wide(format!("{}{path}", self.below))?;
        // SAFETY: the path ends with a zero.
        let answer = unsafe { RegDeleteKeyExW(self.half(), path.as_ptr(), KEY_WOW64_64KEY, 0) };
        if is_missing(answer) {
            return Ok(());
        }
        check("RegDeleteKeyExW", answer)
    }
}

/// Whether an answer only says that the thing is not there.
fn is_missing(answer: u32) -> bool {
    matches!(answer, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
}

/// An open key. It is closed when it is dropped.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Windows gave out this handle, nothing else holds it, and it is closed
            // once.
            unsafe { RegCloseKey(self.0) };
        }
    }
}

impl Key {
    /// Writes a value that is a text.
    fn text(&self, name: &str, text: &str) -> Result<()> {
        self.units(name, REG_SZ, &wide(text)?)
    }

    /// Writes a value of this kind that is a text in UTF-16 units, with a zero at its end.
    fn units(&self, name: &str, kind: REG_VALUE_TYPE, units: &[u16]) -> Result<()> {
        let name = wide(name)?;
        let length = bytes_of(units)?;
        // SAFETY: the key is open, the name ends with a zero, and the text is as long as the
        // length given.
        let answer = unsafe {
            RegSetValueExW(
                self.0,
                name.as_ptr(),
                0,
                kind,
                units.as_ptr().cast(),
                length,
            )
        };
        check("RegSetValueExW", answer)
    }

    /// Reads a value that is a text, as it is written: its kind, and its units but for the zeros
    /// at its end. A value of another kind is an error, and so is one that is longer than `most`.
    fn read_units(&self, name: &str, most: usize) -> Result<(REG_VALUE_TYPE, Vec<u16>)> {
        let name = wide(name)?;
        let mut units = vec![0_u16; most + 1];
        let (mut kind, mut length) = (0, bytes_of(&units)?);
        // SAFETY: the key is open and the name ends with a zero. `kind` and `length` are places
        // for one number each, and `units` may be written and is as long as `length` says.
        let answer = unsafe {
            RegQueryValueExW(
                self.0,
                name.as_ptr(),
                null(),
                &mut kind,
                units.as_mut_ptr().cast(),
                &mut length,
            )
        };
        check("RegQueryValueExW", answer)?;
        if !matches!(kind, REG_SZ | REG_EXPAND_SZ) {
            return Err(WinError {
                call: "RegQueryValueExW",
                code: NO_NUMBER,
            });
        }
        // Nobody promises that there is a zero, or only one.
        units.truncate(length as usize / 2);
        let text = units.iter().rposition(|unit| *unit != 0);
        units.truncate(text.map_or(0, |last| last + 1));
        Ok((kind, units))
    }

    /// Writes a value that is a whole number.
    fn number(&self, name: &str, number: u32) -> Result<()> {
        let name = wide(name)?;
        // SAFETY: the key is open, the name ends with a zero, and the number is 4 bytes long.
        let answer = unsafe {
            RegSetValueExW(
                self.0,
                name.as_ptr(),
                0,
                REG_DWORD,
                from_ref(&number).cast(),
                4,
            )
        };
        check("RegSetValueExW", answer)
    }
}

/// An entry in Windows' list of installed programs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallEntry {
    /// The name of the entry's key.
    pub key: String,
    /// The name of the program that the list shows.
    pub display_name: String,
    /// Its version.
    pub version: String,
    /// Who publishes it.
    pub publisher: String,
    /// The folder it is installed in, between double quotes.
    pub install_folder: String,
    /// The command that removes it: a path between double quotes, and its words.
    pub uninstall_command: String,
    /// How much room it takes, in KiB.
    pub size_in_kib: u32,
}

/// Writes the entry, or writes over the one that is there. The list offers to remove the
/// program, and neither to change nor to repair it.
pub fn write_uninstall_entry(root: &Root, entry: &UninstallEntry) -> Result<()> {
    let key = root.make(&format!("{INSTALLED}\\{}", entry.key))?;
    key.text("DisplayName", &entry.display_name)?;
    key.text("DisplayVersion", &entry.version)?;
    key.text("Publisher", &entry.publisher)?;
    key.text("InstallLocation", &entry.install_folder)?;
    key.text("UninstallString", &entry.uninstall_command)?;
    key.number("NoModify", 1)?;
    key.number("NoRepair", 1)?;
    key.number("EstimatedSize", entry.size_in_kib)
}

/// Whether there is an entry with this key.
pub fn has_uninstall_entry(root: &Root, key: &str) -> Result<bool> {
    root.has_key(&format!("{INSTALLED}\\{key}"))
}

/// Removes the entry with this key. One that is not there is no error.
pub fn remove_uninstall_entry(root: &Root, key: &str) -> Result<()> {
    root.remove_key(&format!("{INSTALLED}\\{key}"))
}

/// Switches raw access on, by writing the number 1, or off, by removing the value.
pub fn set_raw(root: &Root, on: bool) -> Result<()> {
    if on {
        root.make(OWN)?.number(RAW, 1)
    } else {
        root.remove_value(OWN, RAW)
    }
}

/// Removes CCOmem's own key of the machine. One that is not there is no error.
pub fn remove_raw_key(root: &Root) -> Result<()> {
    root.remove_key(OWN)
}

/// Adds a folder at the end of the machine's search path, unless it is in it already. So a
/// person can start its programs in every console by their name.
pub fn add_to_search_path(root: &Root, folder: &str) -> Result<()> {
    change_search_path(root, |path| match with_folder(path, folder) {
        Some(longer) if longer.len() > LONGEST_SEARCH_PATH => Err(WinError {
            call: "RegSetValueExW",
            code: NO_NUMBER,
        }),
        changed => Ok(changed),
    })
}

/// Takes a folder out of the machine's search path. All else in it stays as it was.
pub fn remove_from_search_path(root: &Root, folder: &str) -> Result<()> {
    change_search_path(root, |path| Ok(without_folder(path, folder)))
}

/// Writes the machine's search path as `change` makes it. `None` leaves it as it is. Its kind
/// stays: the usual one lets the path name folders by a setting, such as `%SystemRoot%`.
fn change_search_path(
    root: &Root,
    change: impl Fn(&[u16]) -> Result<Option<Vec<u16>>>,
) -> Result<()> {
    let key = root.open(ENVIRONMENT, KEY_QUERY_VALUE | KEY_SET_VALUE)?;
    let (kind, units) = key.read_units(SEARCH_PATH, LONGEST_SETTING)?;
    // For Windows it ends at the first zero.
    let path = units.split(|unit| *unit == 0).next().unwrap_or_default();
    let Some(mut changed) = change(path)? else {
        return Ok(());
    };
    if path.len() < units.len() {
        // Something stands behind that zero, and it would be lost. It is not setup's to remove.
        return Err(WinError {
            call: "RegSetValueExW",
            code: NO_NUMBER,
        });
    }
    changed.push(0);
    key.units(SEARCH_PATH, kind, &changed)?;
    if *root == Root::machine() {
        tell_of_the_environment();
    }
    Ok(())
}

/// Tells the programs with windows that the environment changed. The one that starts programs
/// for the person then hands the new one to each console that it opens. Whoever does not
/// listen learns it after the next sign-in.
fn tell_of_the_environment() {
    let Ok(what) = wide("Environment") else {
        return;
    };
    // SAFETY: the text ends with a zero and lives until after the call, and the call may be
    // given no place for an answer.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            what.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            1000,
            null_mut(),
        )
    };
}

/// What stands between the folders of a search path.
const BETWEEN: u16 = b';' as u16;

/// A search path with a folder more at its end, or `None` when the folder is in it.
fn with_folder(path: &[u16], folder: &str) -> Option<Vec<u16>> {
    if path
        .split(|unit| *unit == BETWEEN)
        .any(|part| names(part, folder))
    {
        return None;
    }
    let mut longer = path.to_vec();
    // Some end with a semicolon, and then this one does too.
    let ends = path.last() == Some(&BETWEEN);
    if !ends && !path.is_empty() {
        longer.push(BETWEEN);
    }
    longer.extend(folder.encode_utf16());
    if ends {
        longer.push(BETWEEN);
    }
    Some(longer)
}

/// A search path without a folder, or `None` when the folder is not in it.
fn without_folder(path: &[u16], folder: &str) -> Option<Vec<u16>> {
    let parts = path.split(|unit| *unit == BETWEEN);
    let (all, others) = (
        parts.clone().count(),
        parts
            .filter(|part| !names(part, folder))
            .collect::<Vec<_>>(),
    );
    (others.len() < all).then(|| others.join(&BETWEEN))
}

/// Whether a part of a search path names this folder. Small and large letters are the same,
/// and quotes around it or a backslash at its end change nothing.
fn names(part: &[u16], folder: &str) -> bool {
    String::from_utf16(part).is_ok_and(|part| {
        let part = part.trim_matches(['"', ' ']).trim_end_matches('\\');
        part.eq_ignore_ascii_case(folder)
    })
}

/// Writes the command that Windows starts when this person signs in, or removes it.
pub fn set_sign_in_entry(root: &Root, name: &str, command: Option<&str>) -> Result<()> {
    match command {
        Some(command) => root.make(SIGN_IN)?.text(name, command),
        None => root.remove_value(SIGN_IN, name),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA};
    use windows_sys::Win32::System::Registry::{
        RegDeleteTreeW, RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_DWORD,
        REG_EXPAND_SZ, REG_SZ, RRF_NOEXPAND, RRF_RT_ANY,
    };

    use super::{
        add_to_search_path, has_uninstall_entry, remove_from_search_path, remove_raw_key,
        remove_uninstall_entry, set_raw, set_sign_in_entry, wide, write_uninstall_entry, Root,
        UninstallEntry, ENVIRONMENT, INSTALLED, LONGEST_SEARCH_PATH, LONGEST_SETTING, OWN, SIGN_IN,
    };

    /// A key of this test's own. It is removed when the test ends, also when it fails.
    struct TestKey(String);

    impl TestKey {
        fn new() -> TestKey {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            TestKey(format!(
                "Software\\CCOmem-test-{}-{count}",
                std::process::id()
            ))
        }

        fn root(&self) -> Root {
            Root::inside_this_account(&self.0)
        }

        /// The kind and the bytes of a value, or Windows' number when there is none.
        fn value(&self, path: &str, name: &str) -> Result<(u32, Vec<u8>), u32> {
            let path = wide(format!("{}\\{path}", self.0)).expect("a path");
            let name = wide(name).expect("a name");
            let (mut kind, mut bytes, mut length) = (0, vec![0_u8; 131072], 131072);
            // SAFETY: both texts end with a zero, `kind` and `length` are places for one
            // number each, and `bytes` may be written and is as long as `length` says.
            let answer = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    path.as_ptr(),
                    name.as_ptr(),
                    RRF_RT_ANY | RRF_NOEXPAND,
                    &mut kind,
                    bytes.as_mut_ptr().cast(),
                    &mut length,
                )
            };
            bytes.truncate(length as usize);
            if answer == 0 {
                Ok((kind, bytes))
            } else {
                Err(answer)
            }
        }

        fn holds_text(&self, path: &str, name: &str, text: &str) {
            let units = wide(text).expect("a text");
            let bytes = units.into_iter().flat_map(u16::to_le_bytes).collect();
            assert_eq!(self.value(path, name), Ok((REG_SZ, bytes)), "{name}");
        }

        fn holds_number(&self, path: &str, name: &str, number: u32) {
            let bytes = number.to_le_bytes().to_vec();
            assert_eq!(self.value(path, name), Ok((REG_DWORD, bytes)), "{name}");
        }

        fn holds_no(&self, path: &str, name: &str) {
            assert_eq!(self.value(path, name), Err(ERROR_FILE_NOT_FOUND), "{name}");
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            if let Ok(path) = wide(&self.0) {
                // SAFETY: the path ends with a zero, and names this test's own key only.
                unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) };
            }
        }
    }

    #[test]
    fn the_real_places_are_these() {
        assert_eq!(Root::machine().half(), HKEY_LOCAL_MACHINE);
        assert_eq!(Root::machine().below, "");
        assert_eq!(Root::this_account().half(), HKEY_CURRENT_USER);
        assert_eq!(Root::this_account().below, "");
        assert_eq!(
            INSTALLED,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"
        );
        assert_eq!(OWN, "SOFTWARE\\CCOmem");
        assert_eq!(SIGN_IN, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run");
        assert_eq!(
            ENVIRONMENT,
            "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment"
        );
    }

    const FOLDER: &str = "X:\\Program Files\\CCOmem";

    /// Writes a search path of this kind, and gives the function that reads it back.
    fn search_path<'a>(
        test: &'a TestKey,
        kind: u32,
        units: &[u16],
    ) -> impl Fn() -> (u32, Vec<u16>) + 'a {
        let key = test.root().make(ENVIRONMENT).expect("a key");
        key.units("Path", kind, units).expect("it is written");
        || {
            let (kind, bytes) = test.value(ENVIRONMENT, "Path").expect("a search path");
            let units = bytes.as_chunks::<2>().0.iter();
            (kind, units.map(|unit| u16::from_le_bytes(*unit)).collect())
        }
    }

    /// The folder comes at the end, once, and after the removal the path is what it was to the
    /// last letter. Every folder of other programs stays as it is written.
    #[test]
    fn the_search_path_comes_back_as_it_was() {
        let windows = "%SystemRoot%\\system32;%SystemRoot%;X:\\Made Up\\bin";
        for (before, after) in [
            (windows.to_string(), format!("{windows};{FOLDER}")),
            (format!("{windows};"), format!("{windows};{FOLDER};")),
            // Odd, and not setup's to tidy up.
            (format!("{windows};;"), format!("{windows};;{FOLDER};")),
            (
                format!(";\"{windows}\" "),
                format!(";\"{windows}\" ;{FOLDER}"),
            ),
            (String::new(), FOLDER.to_string()),
            (";".to_string(), format!(";{FOLDER};")),
            // A folder whose name begins the same is another one.
            (format!("{FOLDER}2"), format!("{FOLDER}2;{FOLDER}")),
            (format!("{FOLDER}\\bin"), format!("{FOLDER}\\bin;{FOLDER}")),
        ] {
            for kind in [REG_EXPAND_SZ, REG_SZ] {
                let test = TestKey::new();
                let (before, after) = (wide(&before).unwrap(), wide(&after).unwrap());
                let path = search_path(&test, kind, &before);
                for _ in 0..2 {
                    assert_eq!(add_to_search_path(&test.root(), FOLDER), Ok(()));
                    assert_eq!(path(), (kind, after.clone()));
                }
                for _ in 0..2 {
                    assert_eq!(remove_from_search_path(&test.root(), FOLDER), Ok(()));
                    assert_eq!(path(), (kind, before.clone()));
                }
            }
        }
    }

    /// Somebody wrote the folder into the path themselves. It is not added again, and goes with
    /// the folder, wherever it stands.
    #[test]
    fn a_folder_in_it_is_not_added_again() {
        for named in [
            "x:\\program files\\ccomem",
            "X:\\Program Files\\CCOmem\\",
            "\"X:\\Program Files\\CCOmem\"",
            " X:\\PROGRAM FILES\\CCOMEM",
        ] {
            for (path, rest) in [
                (format!("{named};X:\\Made Up"), "X:\\Made Up"),
                (format!("X:\\Made Up;{named}"), "X:\\Made Up"),
                (format!("X:\\One;{named};X:\\Two;"), "X:\\One;X:\\Two;"),
                (named.to_string(), ""),
            ] {
                let test = TestKey::new();
                let units = wide(&path).unwrap();
                let read = search_path(&test, REG_EXPAND_SZ, &units);
                assert_eq!(add_to_search_path(&test.root(), FOLDER), Ok(()));
                assert_eq!(read(), (REG_EXPAND_SZ, units), "{path}");
                assert_eq!(remove_from_search_path(&test.root(), FOLDER), Ok(()));
                assert_eq!(read(), (REG_EXPAND_SZ, wide(rest).unwrap()), "{path}");
            }
        }
    }

    /// Where the path is not what it should be, nothing is written.
    #[test]
    fn an_odd_search_path_stays_as_it_is() {
        let error = |test: &TestKey| {
            let root = test.root();
            let removed = remove_from_search_path(&root, FOLDER).map_err(|error| error.code);
            let added = add_to_search_path(&root, FOLDER).map_err(|error| error.code);
            (added, removed)
        };
        // No key, and a key without a path.
        let test = TestKey::new();
        let missing = Err(ERROR_FILE_NOT_FOUND);
        assert_eq!(error(&test), (missing, missing));
        assert_eq!(test.root().has_key(ENVIRONMENT), Ok(false));
        let key = test.root().make(ENVIRONMENT).unwrap();
        assert_eq!(error(&test), (missing, missing));
        test.holds_no(ENVIRONMENT, "Path");
        // No text. Windows did not fail then, so there is no number of its own.
        key.number("Path", 7).unwrap();
        let odd = Err(0);
        assert_eq!(error(&test), (odd, odd));
        test.holds_number(ENVIRONMENT, "Path", 7);

        // Without a zero at its end it is read to its end, and two there are as good as one.
        for units in ["X:\\A", "X:\\A\0\0"] {
            let units: Vec<u16> = units.encode_utf16().collect();
            let path = search_path(&test, REG_SZ, &units);
            assert_eq!(add_to_search_path(&test.root(), FOLDER), Ok(()));
            let expected = wide(format!("X:\\A;{FOLDER}")).unwrap();
            assert_eq!(path(), (REG_SZ, expected));
        }

        // What stands behind a zero would be lost by any change, so there is none.
        for (first, answer) in [
            (String::from("X:\\A"), (odd, Ok(()))),
            (format!("X:\\A;{FOLDER}"), (Ok(()), odd)),
        ] {
            let units: Vec<u16> = format!("{first}\0X:\\B\0").encode_utf16().collect();
            let path = search_path(&test, REG_SZ, &units);
            assert_eq!(error(&test), answer, "{first}");
            assert_eq!(path(), (REG_SZ, units));
        }

        // As long as it may be after the folder is added, one letter more, and far too long.
        let room = LONGEST_SEARCH_PATH - FOLDER.len() - 1;
        for (length, added) in [
            (room, Ok(())),
            (room + 1, odd),
            (LONGEST_SETTING, odd),
            (LONGEST_SETTING + 1, Err(ERROR_MORE_DATA)),
        ] {
            let units = wide("a".repeat(length)).unwrap();
            let path = search_path(&test, REG_EXPAND_SZ, &units);
            let answer = add_to_search_path(&test.root(), FOLDER);
            assert_eq!(answer.map_err(|error| error.code), added, "{length}");
            assert_eq!(path().1 == units, added.is_err(), "{length}");
        }

        // Other programs made it longer since. The folder is taken out all the same.
        let others = "a".repeat(LONGEST_SEARCH_PATH);
        let path = search_path(&test, REG_SZ, &wide(format!("{FOLDER};{others}")).unwrap());
        assert_eq!(remove_from_search_path(&test.root(), FOLDER), Ok(()));
        assert_eq!(path(), (REG_SZ, wide(others).unwrap()));
    }

    #[test]
    fn the_entry_is_written_and_removed() {
        let test = TestKey::new();
        let entry = UninstallEntry {
            key: "Alpha".to_string(),
            display_name: "Alpha (made up)".to_string(),
            version: "1.2.3".to_string(),
            publisher: "Bravo".to_string(),
            install_folder: "\"X:\\made up\"".to_string(),
            uninstall_command: "\"X:\\made up\\alpha.exe\" uninstall".to_string(),
            size_in_kib: 1234,
        };
        // A second time writes over the first.
        for version in ["1.2.2", "1.2.3"] {
            let version = version.to_string();
            let entry = UninstallEntry {
                version,
                ..entry.clone()
            };
            write_uninstall_entry(&test.root(), &entry).expect("it is written");
        }

        let path = format!("{INSTALLED}\\Alpha");
        test.holds_text(&path, "DisplayName", "Alpha (made up)");
        test.holds_text(&path, "DisplayVersion", "1.2.3");
        test.holds_text(&path, "Publisher", "Bravo");
        test.holds_text(&path, "InstallLocation", "\"X:\\made up\"");
        test.holds_text(
            &path,
            "UninstallString",
            "\"X:\\made up\\alpha.exe\" uninstall",
        );
        test.holds_number(&path, "NoModify", 1);
        test.holds_number(&path, "NoRepair", 1);
        test.holds_number(&path, "EstimatedSize", 1234);

        assert_eq!(has_uninstall_entry(&test.root(), "Alpha"), Ok(true));
        assert_eq!(has_uninstall_entry(&test.root(), "Bravo"), Ok(false));
        for _ in 0..2 {
            assert_eq!(remove_uninstall_entry(&test.root(), "Alpha"), Ok(()));
            assert_eq!(has_uninstall_entry(&test.root(), "Alpha"), Ok(false));
            test.holds_no(&path, "DisplayName");
        }
    }

    #[test]
    fn raw_is_the_number_1_or_not_there() {
        let test = TestKey::new();
        assert_eq!(set_raw(&test.root(), false), Ok(()), "nothing is there yet");

        assert_eq!(set_raw(&test.root(), true), Ok(()));
        test.holds_number(OWN, "RawApi", 1);
        assert_eq!(set_raw(&test.root(), false), Ok(()));
        test.holds_no(OWN, "RawApi");
        assert_eq!(set_raw(&test.root(), true), Ok(()));
        for _ in 0..2 {
            assert_eq!(remove_raw_key(&test.root()), Ok(()));
            test.holds_no(OWN, "RawApi");
        }
    }

    #[test]
    fn the_sign_in_entry_comes_and_goes() {
        let test = TestKey::new();
        let command = "\"X:\\made up\\bravo.exe\" run";

        assert_eq!(set_sign_in_entry(&test.root(), "Bravo", None), Ok(()));
        assert_eq!(
            set_sign_in_entry(&test.root(), "Bravo", Some(command)),
            Ok(())
        );
        test.holds_text(SIGN_IN, "Bravo", command);
        assert_eq!(set_sign_in_entry(&test.root(), "Bravo", None), Ok(()));
        test.holds_no(SIGN_IN, "Bravo");
    }
}
