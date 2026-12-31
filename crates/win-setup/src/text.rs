//! Text the way Windows' calls take it: UTF-16 with a zero at its end.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Foundation::ERROR_INVALID_NAME;

use crate::{Result, WinError};

/// The text as Windows takes it. A text with a zero inside is refused, because Windows would
/// read only the part before it.
pub(crate) fn wide(text: impl AsRef<OsStr>) -> Result<Vec<u16>> {
    let mut units: Vec<u16> = text.as_ref().encode_wide().collect();
    if units.contains(&0) {
        return Err(WinError {
            call: "a text with a zero inside",
            code: ERROR_INVALID_NAME,
        });
    }
    units.push(0);
    Ok(units)
}

/// The length of a text in bytes, as the registry counts it: with the zero at its end.
pub(crate) fn bytes_of(units: &[u16]) -> Result<u32> {
    u32::try_from(std::mem::size_of_val(units)).map_err(|_| WinError {
        call: "a text that is too long",
        code: ERROR_INVALID_NAME,
    })
}

#[cfg(test)]
mod tests {
    use super::{bytes_of, wide};

    #[test]
    fn a_text_ends_with_a_zero_and_holds_none() {
        assert_eq!(wide("ab"), Ok(vec![97, 98, 0]));
        assert_eq!(wide(""), Ok(vec![0]));
        assert!(wide("a\0b").is_err());
        assert_eq!(bytes_of(&[97, 98, 0]), Ok(6));
    }
}
