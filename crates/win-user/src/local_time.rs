//! A moment as the clock of this PC shows it, with its time zone.
//!
//! It is not there yet: the function says so, and nothing calls it. Package B puts the real one
//! in its place.

#![forbid(unsafe_code)]

use crate::{not_there_yet, Result};

/// A moment in the time zone of this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocalTime {
    pub year: u16,
    /// 1 to 12.
    pub month: u8,
    /// 1 to 31.
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// What the clock of this PC showed at this moment, given in Unix seconds: with the summer time
/// of that day, and not of today.
pub fn local_time(unix: u64) -> Result<LocalTime> {
    let _package_b = unix;
    Err(not_there_yet("SystemTimeToTzSpecificLocalTimeEx"))
}
