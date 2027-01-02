//! Whether the app starts when this person signs in to Windows, and switching that on and off.
//!
//! Two places of Windows' registry know of it, both in the part that belongs to this person. One
//! is the list of the programs that start: setup writes it, and so does this file. The other is
//! where Windows keeps what the person switched off in Task Manager. That one is only read.

use crate::{Error, Result};
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_NOEXPAND,
    RRF_RT_REG_BINARY, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};

/// The programs that start when this person signs in.
const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// What the person switched off of those in Task Manager.
const SWITCHED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// The name of the entry, the same as setup gives it.
const NAME: &str = "CCOmem";

/// How Windows begins what it keeps of an entry that was switched off. Microsoft says nowhere
/// what may stand there, so nothing is made of any other number.
const SWITCHED_OFF: u8 = 3;

/// What this person's own list of sign-in programs says of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignIn {
    /// It has no entry for it.
    Off,
    On,
    /// It has one, and the person switched it off in Windows' own Task Manager. That switch is
    /// theirs: this program only tells of it.
    OffInTaskManager,
}

/// Asks Windows for that entry.
pub fn sign_in_entry() -> Result<SignIn> {
    entry(LIST, SWITCHED)
}

/// Writes that entry with this command, or removes it with `None`.
pub fn set_sign_in(command: Option<&str>) -> Result<()> {
    set(LIST, command)
}

fn entry(list: &str, switched: &str) -> Result<SignIn> {
    if !is_there(list, RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND)?.0 {
        return Ok(SignIn::Off);
    }
    // Where Windows does not say, nothing is claimed.
    let first = is_there(switched, RRF_RT_REG_BINARY).map_or(0, |(_, first)| first);
    Ok(match first {
        SWITCHED_OFF => SignIn::OffInTaskManager,
        _ => SignIn::On,
    })
}

/// Whether there is such a value of the app in this key, and its first byte.
fn is_there(key: &str, kinds: u32) -> Result<(bool, u8)> {
    const CALL: &str = "RegGetValueW";
    let (key, name) = (wide(key), wide(NAME));
    let mut bytes = [0_u8; 2];
    let mut length = 2;
    // SAFETY: both texts end with a zero, `bytes` may be written and is as long as `length` says, and the pointer for the kind may be null.
    let answer = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            kinds,
            null_mut(),
            bytes.as_mut_ptr().cast(),
            &mut length,
        )
    };
    let [first, _] = bytes;
    match answer {
        ERROR_SUCCESS => Ok((true, first)),
        // It is longer, as it should be. Windows need not have written any of it then.
        ERROR_MORE_DATA if kinds == RRF_RT_REG_BINARY => Ok((true, first_byte(&key, &name)?)),
        ERROR_MORE_DATA => Ok((true, 0)),
        ERROR_FILE_NOT_FOUND => Ok((false, 0)),
        code => Err(Error::Windows { call: CALL, code }),
    }
}

/// The first byte of a longer value, which is at most as long as Windows makes these.
fn first_byte(key: &[u16], name: &[u16]) -> Result<u8> {
    const CALL: &str = "RegGetValueW";
    let mut bytes = [0_u8; 64];
    let mut length = 64;
    // SAFETY: both texts end with a zero, `bytes` may be written and is as long as `length` says, and the pointer for the kind may be null.
    let answer = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_BINARY,
            null_mut(),
            bytes.as_mut_ptr().cast(),
            &mut length,
        )
    };
    match answer {
        ERROR_SUCCESS => Ok(bytes.first().copied().unwrap_or(0)),
        code => Err(Error::Windows { call: CALL, code }),
    }
}

fn set(list: &str, command: Option<&str>) -> Result<()> {
    let (key, name) = (wide(list), wide(NAME));
    let Some(command) = command else {
        // SAFETY: both texts end with a zero.
        let answer = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        return match answer {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            code => Err(Error::Windows {
                call: "RegDeleteKeyValueW",
                code,
            }),
        };
    };
    const CALL: &str = "RegSetKeyValueW";
    if command.contains('\0') {
        return Err(Error::Input { call: CALL });
    }
    let text = wide(command);
    let length = crate::len32(CALL, size_of_val(&text[..]))?;
    let bytes: *const c_void = text.as_ptr().cast();
    // SAFETY: all three texts end with a zero, and `length` is the size of `text` in bytes.
    let answer = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            bytes,
            length,
        )
    };
    match answer {
        ERROR_SUCCESS => Ok(()),
        code => Err(Error::Windows { call: CALL, code }),
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows_sys::Win32::System::Registry::{RegDeleteTreeW, REG_BINARY};

    /// Keys of this test's own, beside the real ones. They are removed when the test ends, also
    /// when it fails.
    struct Keys {
        own: String,
        list: String,
        switched: String,
    }

    impl Keys {
        fn new() -> Keys {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            let own = format!("Software\\CCOmem-test-user-{}-{count}", std::process::id());
            Keys {
                list: format!("{own}\\Run"),
                switched: format!("{own}\\StartupApproved"),
                own,
            }
        }

        fn entry(&self) -> SignIn {
            entry(&self.list, &self.switched).unwrap()
        }

        /// Writes what Task Manager would.
        fn switch(&self, bytes: &[u8]) {
            let (key, name) = (wide(&self.switched), wide(NAME));
            // SAFETY: both texts end with a zero, and the length is the one of `bytes`.
            let answer = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    REG_BINARY,
                    bytes.as_ptr().cast(),
                    bytes.len() as u32,
                )
            };
            assert_eq!(answer, ERROR_SUCCESS);
        }

        fn text(&self) -> String {
            let (key, name) = (wide(&self.list), wide(NAME));
            let mut units = [0_u16; 256];
            let mut length = 512;
            // SAFETY: both texts end with a zero, and `units` may be written and has 512 bytes.
            let answer = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    units.as_mut_ptr().cast(),
                    &mut length,
                )
            };
            assert_eq!(answer, ERROR_SUCCESS);
            let end = units.iter().position(|&unit| unit == 0).unwrap();
            String::from_utf16(&units[..end]).unwrap()
        }
    }

    impl Drop for Keys {
        fn drop(&mut self) {
            let path = wide(&self.own);
            // SAFETY: the path ends with a zero, and names this test's own key only.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) };
        }
    }

    const COMMAND: &str = r#""X:\made up\CCOmem\ccomemw.exe" run"#;

    #[test]
    fn the_entry_is_written_and_removed() {
        let keys = Keys::new();
        assert_eq!(keys.entry(), SignIn::Off);
        // Removing what is not there is fine.
        assert_eq!(set(&keys.list, None), Ok(()));
        for _ in 0..2 {
            assert_eq!(set(&keys.list, Some(COMMAND)), Ok(()));
            assert_eq!((keys.entry(), keys.text().as_str()), (SignIn::On, COMMAND));
        }
        assert_eq!(set(&keys.list, None), Ok(()));
        assert_eq!(keys.entry(), SignIn::Off);
        assert!(set(&keys.list, Some("a\0b")).is_err());
    }

    /// Only the one number that is known to mean it counts as switched off.
    #[test]
    fn the_switch_of_task_manager_is_told() {
        let keys = Keys::new();
        set(&keys.list, Some(COMMAND)).unwrap();
        for (bytes, said) in [
            (
                &[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8][..],
                SignIn::OffInTaskManager,
            ),
            (&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], SignIn::On),
            (&[6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], SignIn::On),
            (&[3], SignIn::OffInTaskManager),
            (&[], SignIn::On),
            (&[3; 100], SignIn::On),
        ] {
            keys.switch(bytes);
            assert_eq!(keys.entry(), said, "{bytes:?}");
        }
        // The switch alone is no entry.
        keys.switch(&[3; 12]);
        set(&keys.list, None).unwrap();
        assert_eq!(keys.entry(), SignIn::Off);
    }

    /// The real one is only asked for, and never written by a test.
    #[test]
    fn the_real_entry_can_be_asked_for() {
        assert!(sign_in_entry().is_ok());
    }
}
