//! SHA-256, worked out by Windows' own hashing.

use crate::{check, len32, Result};
use std::ptr::null;
use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};

/// The SHA-256 hash of `data`.
///
/// Data of 4 GiB or more is refused, because the call takes a 32-bit length.
pub fn sha256(data: &[u8]) -> Result<[u8; 32]> {
    const CALL: &str = "BCryptHash";
    let length = len32(CALL, data.len())?;
    let mut hash = [0u8; 32];
    // SAFETY: `data` is readable for `length` bytes, `hash` is writable for its 32, and no secret is passed.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            data.as_ptr(),
            length,
            hash.as_mut_ptr(),
            32,
        )
    };
    check(CALL, status)?;
    Ok(hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SHA-256 of nothing, as the standard that defines the hash gives it.
    const OF_NOTHING: [u8; 32] = [
        0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f, 0xb9,
        0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b, 0x78, 0x52,
        0xb8, 0x55,
    ];

    /// SHA-256 of the three letters "abc".
    const OF_ABC: [u8; 32] = [
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22,
        0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00,
        0x15, 0xad,
    ];

    /// SHA-256 of one million times the letter "a".
    const OF_A_MILLION_A: [u8; 32] = [
        0xcd, 0xc7, 0x6e, 0x5c, 0x99, 0x14, 0xfb, 0x92, 0x81, 0xa1, 0xc7, 0xe2, 0x84, 0xd7, 0x3e,
        0x67, 0xf1, 0x80, 0x9a, 0x48, 0xa4, 0x97, 0x20, 0x0e, 0x04, 0x6d, 0x39, 0xcc, 0xc7, 0x11,
        0x2c, 0xd0,
    ];

    #[test]
    fn hashes_the_standard_examples() {
        assert_eq!(sha256(b""), Ok(OF_NOTHING));
        assert_eq!(sha256(b"abc"), Ok(OF_ABC));
        assert_eq!(sha256(&vec![b'a'; 1_000_000]), Ok(OF_A_MILLION_A));
    }

    #[test]
    fn another_input_gives_another_hash() {
        // The letters "c" and "b" differ in one bit.
        assert_ne!(sha256(b"abc"), sha256(b"abb"));
        assert_ne!(sha256(b"abc"), sha256(b"abc\0"));
        assert_ne!(sha256(b"abc"), sha256(b""));
    }
}
