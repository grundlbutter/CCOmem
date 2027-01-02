//! A moment as the clock of this PC shows it, with its time zone.

use crate::{last_error, Error, Result};
use std::ptr::null;
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx};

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

/// Windows counts from the year 1601, in steps of which a second has this many.
const STEPS: u64 = 10_000_000;

/// The seconds from there to 1970.
const TO_1970: u64 = 11_644_473_600;

/// What the clock of this PC showed at this moment, given in Unix seconds: with the summer time
/// of that day, and not of today.
pub fn local_time(unix: u64) -> Result<LocalTime> {
    let there = world_time(unix)?;
    let mut here = SYSTEMTIME::default();
    // SAFETY: the null stands for the time zone of this PC, and the two others are places for one time each.
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(null(), &there, &mut here) } == 0 {
        return Err(last_error("SystemTimeToTzSpecificLocalTimeEx"));
    }
    plain(&here)
}

fn world_time(unix: u64) -> Result<SYSTEMTIME> {
    const CALL: &str = "FileTimeToSystemTime";
    let steps = unix
        .checked_add(TO_1970)
        .and_then(|all| all.checked_mul(STEPS));
    let steps = steps.ok_or(Error::Input { call: CALL })?;
    let moment = FILETIME {
        dwLowDateTime: (steps & 0xffff_ffff) as u32,
        dwHighDateTime: (steps >> 32) as u32,
    };
    let mut there = SYSTEMTIME::default();
    // SAFETY: both are places for one time each.
    if unsafe { FileTimeToSystemTime(&moment, &mut there) } == 0 {
        return Err(last_error(CALL));
    }
    Ok(there)
}

fn plain(time: &SYSTEMTIME) -> Result<LocalTime> {
    let small = |part: u16| {
        u8::try_from(part).map_err(|_| Error::Answer {
            call: "SystemTimeToTzSpecificLocalTimeEx",
        })
    };
    Ok(LocalTime {
        year: time.wYear,
        month: small(time.wMonth)?,
        day: small(time.wDay)?,
        hour: small(time.wHour)?,
        minute: small(time.wMinute)?,
        second: small(time.wSecond)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(time: LocalTime) -> [u16; 6] {
        let [month, day, hour, minute, second] =
            [time.month, time.day, time.hour, time.minute, time.second].map(u16::from);
        [time.year, month, day, hour, minute, second]
    }

    #[test]
    fn the_seconds_are_counted_from_1970() {
        for (unix, parts_of_it) in [
            (0, [1970, 1, 1, 0, 0, 0]),
            // The last day of February in a year that has it.
            (1_709_251_199, [2024, 2, 29, 23, 59, 59]),
            (1_798_761_600, [2027, 1, 1, 0, 0, 0]),
        ] {
            assert_eq!(
                parts(plain(&world_time(unix).unwrap()).unwrap()),
                parts_of_it
            );
        }
    }

    /// Which time zone this PC has is not known here. But no clock is further away than 14
    /// hours, and all show the same seconds.
    #[test]
    fn the_time_zone_of_this_pc_is_used() {
        let unix = 1_798_761_600 + 12 * 3600 + 34 * 60 + 56;
        let here = local_time(unix).unwrap();
        let there = plain(&world_time(unix).unwrap()).unwrap();
        assert_eq!(here.second, there.second);
        assert!(here >= plain(&world_time(unix - 14 * 3600).unwrap()).unwrap());
        assert!(here <= plain(&world_time(unix + 14 * 3600).unwrap()).unwrap());
        // An hour later it shows an hour more, on a day without a change of the clock.
        let later = local_time(unix + 3600).unwrap();
        assert_eq!((later.hour + 24 - here.hour) % 24, 1);
    }

    #[test]
    fn a_time_that_no_clock_shows_is_an_error() {
        assert!(local_time(u64::MAX).is_err());
        assert!(local_time(u64::MAX / STEPS).is_err());
    }
}
