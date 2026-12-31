//! The pure rules of the CCOmem reader: how to find and decode the messages
//! that the running Classic Conquer client has already received, and what
//! state to keep from them. CCOmem only reads. This crate makes no Windows
//! calls and has no dependencies. It reaches the client's memory only through
//! the [`mem::Memory`] trait, so all of it can be tested without the game.

#![forbid(unsafe_code)]

pub mod book;
pub mod bookfile;
pub mod builds;
pub mod frames;
mod gbk;
pub mod hero;
pub mod items;
pub mod json;
pub mod kinds;
pub mod look;
pub mod mem;
pub mod pb;
pub mod ring;
pub mod source;
pub mod textout;

/// The version of this crate, as the workspace manifest declares it.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn the_version_is_the_declared_one() {
        // The workspace manifest sits three folders above this file.
        let manifest = include_str!("../../../Cargo.toml");
        let declared = manifest
            .lines()
            .filter_map(|line| line.trim().strip_prefix("version"))
            .find_map(|rest| rest.trim_start().strip_prefix('='))
            .map(|value| value.trim().trim_matches('"'));
        assert_eq!(declared, Some(version()));
    }
}
