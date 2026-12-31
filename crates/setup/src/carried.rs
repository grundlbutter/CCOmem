//! The program files that this build of setup carries inside itself.
//!
//! The build script puts them in while setup is built: the bytes of each file and its
//! SHA-256. A build that was given no files carries none, and such a build cannot install.

#![forbid(unsafe_code)]

mod names;
#[cfg(test)]
mod payload;

pub use names::NAMES;

/// One program file that setup carries.
pub struct Carried {
    /// The name that the file gets in the install folder.
    pub name: &'static str,
    /// The file itself.
    pub bytes: &'static [u8],
    /// The SHA-256 of the file, made when setup was built.
    pub sha256: [u8; 32],
}

// The list that the build script made: `static CARRIED: [Carried; N]`, with N being 3 or 0.
include!(concat!(env!("OUT_DIR"), "/carried.rs"));

/// The program files that this build carries, in the order of [`NAMES`]: all three, or none
/// when the build was given none.
pub fn carried() -> &'static [Carried] {
    &CARRIED
}

#[cfg(test)]
mod tests {
    use super::{carried, payload, NAMES};
    use crate::sha256::Sha256;

    #[test]
    fn the_names_are_the_three_programs() {
        assert_eq!(NAMES, ["ccomem-reader.exe", "ccomem.exe", "ccomemw.exe"]);
    }

    /// The build carries what the variable named when it was made: nothing without it.
    #[test]
    fn a_build_carries_all_three_or_none() {
        let named = option_env!("CCOMEM_PAYLOAD").is_some();

        let names: Vec<&str> = carried().iter().map(|file| file.name).collect();

        if named {
            assert_eq!(names, NAMES);
        } else {
            assert!(names.is_empty(), "{names:?}");
        }
    }

    /// Whatever is carried is as the build script must have found it, and its SHA-256 is
    /// the one of its bytes.
    #[test]
    fn what_is_carried_has_its_own_sha256() {
        for file in carried() {
            assert!(file.bytes.starts_with(b"MZ"), "{}", file.name);
            assert!(
                (file.bytes.len() as u64) < payload::TOO_LARGE,
                "{}",
                file.name
            );

            let mut sha256 = Sha256::new();
            sha256.update(file.bytes);
            assert_eq!(sha256.finish(), file.sha256, "{}", file.name);
        }
    }
}
