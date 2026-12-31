//! Windows' protected storage for the current Windows user: what `protect`
//! gives back opens again only for that user.
//!
//! Every program that the same user runs can open it as well. This guards a
//! file against other users and against being read off the disk, not against
//! the person's own programs.

use crate::{last_error, len32, Error, Result};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

/// The bytes Windows allocated for an answer. Dropping this wipes and frees them.
struct Output(CRYPT_INTEGER_BLOB);

impl Output {
    fn new() -> Output {
        Output(CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        })
    }

    /// A copy of the bytes, which the caller owns.
    fn to_vec(&self, call: &'static str) -> Result<Vec<u8>> {
        // A slice may not start at a null pointer, also not one of no bytes.
        if self.0.pbData.is_null() {
            return Err(Error::Answer { call });
        }
        // SAFETY: after a call that succeeded, `pbData` points to `cbData` readable bytes that live until they are freed.
        let bytes = unsafe { std::slice::from_raw_parts(self.0.pbData, self.0.cbData as usize) };
        Ok(bytes.to_vec())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if self.0.pbData.is_null() {
            return;
        }
        // SAFETY: `pbData` points to `cbData` writable bytes that Windows allocated for this value alone.
        unsafe { std::ptr::write_bytes(self.0.pbData, 0, self.0.cbData as usize) };
        // SAFETY: the bytes were allocated by the call that filled this value, and they are freed only here.
        let _nothing_to_do_if_it_fails = unsafe { LocalFree(self.0.pbData.cast()) };
    }
}

/// `data` in the form the two calls take. They only read it.
fn input(call: &'static str, data: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: len32(call, data.len())?,
        pbData: data.as_ptr().cast_mut(),
    })
}

/// Protects `data` for the current Windows user. The answer is safe to keep
/// in a file: only that user can open it again, and a blob that was changed
/// never opens as other data.
pub fn protect(data: &[u8]) -> Result<Vec<u8>> {
    const CALL: &str = "CryptProtectData";
    let input = input(CALL, data)?;
    let mut output = Output::new();
    // SAFETY: `input` describes `data`, which outlives the call; `output.0` is a place for the answer, which its Drop frees.
    let done = unsafe {
        CryptProtectData(
            &input,
            null(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output.0,
        )
    };
    if done == 0 {
        return Err(last_error(CALL));
    }
    output.to_vec(CALL)
}

/// Opens what [`protect`] made. Fails when the blob was made by another
/// Windows user, was never made by `protect`, or was changed.
///
/// One thing Windows 11 was seen not to check: 16 bytes at the head of a
/// blob, which name the part of Windows that made it. A change in those alone
/// goes unseen, and the data opens as it was.
pub fn unprotect(blob: &[u8]) -> Result<Vec<u8>> {
    const CALL: &str = "CryptUnprotectData";
    let input = input(CALL, blob)?;
    let mut output = Output::new();
    // SAFETY: `input` describes `blob`, which outlives the call; `output.0` is a place for the answer, which its Drop frees.
    let done = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            null(),
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output.0,
        )
    };
    if done == 0 {
        return Err(last_error(CALL));
    }
    output.to_vec(CALL)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up secret of the kind a later part of the program will keep.
    const SECRET: &[u8] = b"an invented secret, 0123456789";

    #[test]
    fn what_was_protected_opens_again() {
        let blob = protect(SECRET).unwrap();
        assert_eq!(unprotect(&blob).unwrap(), SECRET);
    }

    #[test]
    fn the_blob_does_not_show_the_data() {
        let blob = protect(SECRET).unwrap();
        assert!(blob.len() > SECRET.len());
        assert!(!blob.windows(SECRET.len()).any(|window| window == SECRET));
        assert!(!blob.windows(8).any(|window| window == &SECRET[..8]));
    }

    #[test]
    fn nothing_at_all_can_be_protected_too() {
        let blob = protect(b"").unwrap();
        assert_eq!(unprotect(&blob).unwrap(), b"");
    }

    #[test]
    fn a_changed_blob_never_gives_other_data() {
        let blob = protect(SECRET).unwrap();
        for place in 0..blob.len() {
            let mut changed = blob.clone();
            changed[place] ^= 0x01;
            if let Ok(data) = unprotect(&changed) {
                assert_eq!(data, SECRET, "byte {place} changed the data unseen");
            }
        }
    }

    #[test]
    fn a_change_in_the_protected_part_fails() {
        // The encrypted data and its check value are the last part of a blob.
        let blob = protect(SECRET).unwrap();
        for place in blob.len() / 2..blob.len() {
            let mut changed = blob.clone();
            changed[place] ^= 0x01;
            let refused = unprotect(&changed).err();
            let call = "CryptUnprotectData";
            assert!(matches!(refused, Some(Error::Windows { call: c, .. }) if c == call));
        }
    }

    #[test]
    fn a_shortened_blob_does_not_open() {
        let blob = protect(SECRET).unwrap();
        assert!(unprotect(&blob[..blob.len() - 1]).is_err());
        assert!(unprotect(&blob[..blob.len() / 2]).is_err());
    }

    #[test]
    fn what_was_never_protected_does_not_open() {
        assert!(unprotect(b"").is_err());
        assert!(unprotect(SECRET).is_err());
        assert!(unprotect(&[0u8; 300]).is_err());
    }

    #[test]
    fn an_error_does_not_hold_the_data() {
        let refused = unprotect(SECRET).unwrap_err();
        assert!(!refused.to_string().contains("invented"));
        assert!(!format!("{refused:?}").contains("invented"));
    }
}
