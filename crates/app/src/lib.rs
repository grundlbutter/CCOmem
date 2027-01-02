//! The app half of CCOmem: the part that runs with the person's ordinary
//! rights. It links the PC to their account on a site and sends their own
//! characters' data there.
//!
//! This library holds the logic. The logic makes no Windows call and has no
//! unsafe code: what it needs from outside is passed in or reached through a
//! small trait, so all of it can be tested without Windows. Next to such a
//! trait stands the real thing, which only passes on to `ccomem-win-user`.
//! [`program`] wires the two together, for the program `ccomem` and for
//! `ccomemw`, the same without a console window.

#![forbid(unsafe_code)]

pub mod address;
pub mod batch;
pub mod commands;
pub mod door;
pub mod ensure;
pub mod gate;
pub mod home_assistant;
pub mod jobs;
pub mod kept;
pub mod link;
pub mod listener;
pub mod looking;
pub mod outside;
pub mod overview;
pub mod ports;
pub mod program;
pub mod programs;
pub mod proto;
pub mod reader;
pub mod report;
pub mod run;
pub mod send;
pub mod show;
pub mod shown;
#[cfg(feature = "stand-in")]
pub mod stand_in;
pub mod startstop;
pub mod state;
pub mod supervisor;
pub mod web;
pub mod window;

/// The version of the program, as the workspace manifest declares it.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// What a build that is not for a release says of itself, first of all and
/// in `ccomem status`. `None` in a release.
pub const DEVELOPMENT: Option<&str> = if cfg!(feature = "stand-in") {
    Some("DEVELOPMENT BUILD: this program is for tests. Do not use it with your account.")
} else {
    None
};

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn version_is_what_the_workspace_declares() {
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
