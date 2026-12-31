//! Random bytes from Windows' own random source.

use crate::{check, Error, Result};
use std::ptr::null_mut;
use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};

/// `n` random bytes, fit for keys and for values nobody may guess.
pub fn random(n: usize) -> Result<Vec<u8>> {
    const CALL: &str = "BCryptGenRandom";
    let mut bytes = Vec::new();
    // A length that no memory can hold is an error here, not the end of the program.
    bytes
        .try_reserve_exact(n)
        .map_err(|_| Error::Input { call: CALL })?;
    bytes.resize(n, 0u8);
    // The call takes a 32-bit length, so a longer answer is filled piece by piece.
    for piece in bytes.chunks_mut(u32::MAX as usize) {
        // SAFETY: `piece` is writable for exactly the length given, which fits in 32 bits.
        let status = unsafe {
            BCryptGenRandom(
                null_mut(),
                piece.as_mut_ptr(),
                piece.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        check(CALL, status)?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_as_many_bytes_as_asked() {
        for n in [0, 1, 16, 33, 4096] {
            assert_eq!(random(n).unwrap().len(), n);
        }
    }

    #[test]
    fn two_answers_differ() {
        assert_ne!(random(32).unwrap(), random(32).unwrap());
    }

    #[test]
    fn the_bytes_take_many_values() {
        // Among 4096 random bytes, fewer than half of the 256 possible values
        // does not happen by chance.
        let mut seen = [false; 256];
        for byte in random(4096).unwrap() {
            seen[usize::from(byte)] = true;
        }
        assert!(seen.iter().filter(|&&was_seen| was_seen).count() >= 128);
    }

    #[test]
    fn a_length_no_memory_can_hold_is_an_error() {
        assert_eq!(
            random(usize::MAX),
            Err(Error::Input {
                call: "BCryptGenRandom"
            })
        );
    }
}
