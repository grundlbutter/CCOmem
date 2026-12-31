//! What setup writes into Windows' registry: the entry in the list of installed programs, the
//! switch for raw access, and the entry among a person's sign-in programs.
//!
//! Each function works under a [`Root`]. The real program uses the machine's half of the
//! registry and the person's own half. A test uses a key of its own.

use std::ptr::{from_ref, null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_64KEY,
    REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};

use crate::text::{bytes_of, wide};
use crate::{check, Result};

/// The key of Windows' list of installed programs.
const INSTALLED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

/// CCOmem's own key of the machine.
const OWN: &str = r"SOFTWARE\CCOmem";

/// The value in it that switches raw access on. The reader reads it when it starts.
const RAW: &str = "RawApi";

/// The key of the programs that Windows starts when a person signs in.
const SIGN_IN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";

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

    /// Whether a key is there.
    fn has_key(&self, path: &str) -> Result<bool> {
        let path = wide(format!("{}{path}", self.below))?;
        let mut key = Key(null_mut());
        // SAFETY: the path ends with a zero, and `key.0` is a place for one handle.
        let answer = unsafe {
            RegOpenKeyExW(
                self.half(),
                path.as_ptr(),
                0,
                KEY_QUERY_VALUE | KEY_WOW64_64KEY,
                &mut key.0,
            )
        };
        if is_missing(answer) {
            return Ok(false);
        }
        check("RegOpenKeyExW", answer).map(|()| true)
    }

    /// Removes one value. A value or a key that is not there is no error.
    fn remove_value(&self, path: &str, name: &str) -> Result<()> {
        let path = wide(format!("{}{path}", self.below))?;
        let name = wide(name)?;
        let mut key = Key(null_mut());
        // SAFETY: the path ends with a zero, and `key.0` is a place for one handle.
        let answer = unsafe {
            RegOpenKeyExW(
                self.half(),
                path.as_ptr(),
                0,
                KEY_SET_VALUE | KEY_WOW64_64KEY,
                &mut key.0,
            )
        };
        if is_missing(answer) {
            return Ok(());
        }
        check("RegOpenKeyExW", answer)?;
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
        let (name, text) = (wide(name)?, wide(text)?);
        let length = bytes_of(&text)?;
        // SAFETY: the key is open, the name ends with a zero, and the text is as long as the
        // length given.
        let answer = unsafe {
            RegSetValueExW(
                self.0,
                name.as_ptr(),
                0,
                REG_SZ,
                text.as_ptr().cast(),
                length,
            )
        };
        check("RegSetValueExW", answer)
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

    use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows_sys::Win32::System::Registry::{
        RegDeleteTreeW, RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_DWORD, REG_SZ,
        RRF_RT_ANY,
    };

    use super::{
        has_uninstall_entry, remove_raw_key, remove_uninstall_entry, set_raw, set_sign_in_entry,
        wide, write_uninstall_entry, Root, UninstallEntry, INSTALLED, OWN, SIGN_IN,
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
            let (mut kind, mut bytes, mut length) = (0, vec![0_u8; 1024], 1024);
            // SAFETY: both texts end with a zero, `kind` and `length` are places for one
            // number each, and `bytes` may be written and is as long as `length` says.
            let answer = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    path.as_ptr(),
                    name.as_ptr(),
                    RRF_RT_ANY,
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
