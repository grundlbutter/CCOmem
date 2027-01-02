//! Whether the app starts when this person signs in to Windows, and switching that on and off.
//!
//! Nothing of it is there yet: both functions say so, and nothing calls them. Package B puts the
//! real ones in their place.

#![forbid(unsafe_code)]

use crate::{not_there_yet, Result};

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
    Err(not_there_yet("RegGetValueW"))
}

/// Writes that entry with this command, or removes it with `None`.
pub fn set_sign_in(command: Option<&str>) -> Result<()> {
    let _package_b = command;
    Err(not_there_yet("RegSetKeyValueW"))
}
