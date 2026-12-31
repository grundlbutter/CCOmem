//! The app half of CCOmem: the part that runs with the person's ordinary
//! rights. It links the PC to their account on a site and sends their own
//! characters' data there.
//!
//! This library holds the logic. It makes no Windows call and has no unsafe
//! code: what it needs from outside is passed in, so all of it can be tested
//! without Windows. The program `ccomem` only wires it to the real things.

#![forbid(unsafe_code)]

pub mod proto;

/// The version of the program, as the workspace manifest declares it.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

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
