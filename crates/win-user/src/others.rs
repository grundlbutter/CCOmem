//! Whether other programs on this PC may read the game through CCOmem's reader.
//!
//! An administrator allows it with the setup program, which leaves a number in the part of the
//! registry that belongs to the whole PC. The reader looks at that number when it starts. Here it
//! is only read, so that the person can be told.

use crate::{Error, Result};
use std::ptr::{from_mut, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};

/// Where setup writes it, and where the reader looks: the key and the name of the number.
const SETTING: (&str, &str) = (r"SOFTWARE\CCOmem", "RawApi");

/// Whether that is allowed now. Without that number it is not.
pub fn others_may_read() -> Result<bool> {
    let (key, value) = SETTING;
    Ok(machine_number(key, value)? == Some(1))
}

/// A number of the whole PC's settings, or `None` when there is no such key or no such number.
fn machine_number(key: &str, value: &str) -> Result<Option<u32>> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (key, value) = (wide(key), wide(value));
    let mut number: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: both texts end with a zero. `number` may be written and is as long as `size` says,
    // and the pointer for the kind may be null.
    let answer = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            from_mut(&mut number).cast(),
            &mut size,
        )
    };
    match answer {
        ERROR_SUCCESS => Ok(Some(number)),
        ERROR_FILE_NOT_FOUND => Ok(None),
        code => Err(Error::Windows {
            call: "RegGetValueW",
            code,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key that every Windows has, with values of both kinds.
    const WINDOWS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

    /// Setup and the reader hold the same two words, each with a test like this one.
    #[test]
    fn it_looks_where_setup_writes() {
        assert_eq!(SETTING, ("SOFTWARE\\CCOmem", "RawApi"));
    }

    #[test]
    fn a_number_is_read_and_a_missing_one_not() {
        let major = machine_number(WINDOWS, "CurrentMajorVersionNumber");
        assert_eq!(major, Ok(Some(10)));
        assert_eq!(machine_number(WINDOWS, "No such value"), Ok(None));
        assert_eq!(machine_number(r"SOFTWARE\No such key", "RawApi"), Ok(None));
        // This one is text, so nobody knows what it would allow.
        let text = machine_number(WINDOWS, "CurrentBuild");
        assert!(matches!(
            text,
            Err(Error::Windows {
                call: "RegGetValueW",
                ..
            })
        ));
    }

    /// On every PC there is an answer, whatever it is.
    #[test]
    fn there_is_an_answer_on_this_pc() {
        let allowed = machine_number(SETTING.0, SETTING.1).map(|number| number == Some(1));
        assert_eq!(others_may_read(), allowed);
        assert!(allowed.is_ok());
    }
}
