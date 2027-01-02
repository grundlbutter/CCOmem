//! Numbers, names and times in the words of a person.

use ccomem_win_user::LocalTime;

/// What the clock of this PC showed at a moment in Unix seconds. `None` when Windows did not
/// say: then a sentence does without the hour.
pub type Clock<'a> = &'a dyn Fn(u64) -> Option<LocalTime>;

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The most signs of a name in a sentence that has to stay short. The game's own names have
/// fewer.
const NAME: usize = 24;

/// "1 character", "2 characters".
pub fn count(number: u64, one: &str, more: &str) -> String {
    match number {
        1 => format!("1 {one}"),
        _ => format!("{number} {more}"),
    }
}

/// A name for a sentence that has to stay short.
pub fn short(name: &str) -> String {
    if name.chars().count() <= NAME {
        return name.to_owned();
    }
    let start: String = name.chars().take(NAME - 1).collect();
    format!("{}\u{2026}", start.trim_end())
}

/// "Alpha", "Alpha and Bravo", "Alpha, Bravo and 2 more".
pub fn names(all: &[&str]) -> String {
    match all {
        [] => String::new(),
        [one] => short(one),
        [one, two] => format!("{} and {}", short(one), short(two)),
        [one, two, three] => format!("{}, {} and {}", short(one), short(two), short(three)),
        [one, two, rest @ ..] => {
            format!("{}, {} and {} more", short(one), short(two), rest.len())
        }
    }
}

/// How long ago something was. A moment that is still to come was just now: the clock was set.
pub fn ago(now: u64, then: u64) -> String {
    match now.saturating_sub(then) {
        0..MINUTE => String::from("just now"),
        gone @ MINUTE..HOUR => format!("{} ago", count(gone / MINUTE, "minute", "minutes")),
        gone @ HOUR..DAY => format!("{} ago", count(gone / HOUR, "hour", "hours")),
        gone if gone < 2 * DAY => String::from("yesterday"),
        gone => format!("{} days ago", gone / DAY),
    }
}

/// "in 4 minutes". It never says less than there is.
pub fn in_time(now: u64, then: u64) -> String {
    let left = then.saturating_sub(now);
    match left {
        0..=MINUTE => String::from("in a minute"),
        _ if left <= HOUR => format!("in {} minutes", left.div_ceil(MINUTE)),
        _ if left <= DAY => format!("in {} hours", left.div_ceil(HOUR)),
        _ => format!("in {} days", left.div_ceil(DAY)),
    }
}

fn hour(time: &LocalTime) -> String {
    format!("{:02}:{:02}", time.hour, time.minute)
}

fn day(time: &LocalTime) -> String {
    let month = usize::from(time.month).saturating_sub(1);
    format!("{} {}", time.day, MONTHS.get(month).unwrap_or(&""))
}

fn date(time: &LocalTime) -> (u16, u8, u8) {
    (time.year, time.month, time.day)
}

/// "22:50", with the day when that is not today, and only the day in another year.
pub fn at(now: u64, then: u64, clock: Clock) -> Option<String> {
    let (now, then) = (clock(now)?, clock(then)?);
    Some(if date(&now) == date(&then) {
        hour(&then)
    } else if now.year == then.year {
        format!("{}, {}", day(&then), hour(&then))
    } else {
        format!("{} {}", day(&then), then.year)
    })
}

/// The time beside a row of the log: to the second, and with the day when that is not today.
pub fn row_time(now: u64, then: u64, clock: Clock) -> String {
    let (Some(today), Some(time)) = (clock(now), clock(then)) else {
        return ago(now, then);
    };
    match date(&today) == date(&time) {
        true => format!("{}:{:02}", hour(&time), time.second),
        false => format!("{}, {}", day(&time), hour(&time)),
    }
}

/// "4:31".
pub fn left(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clock that shows the seconds since a made-up midnight of 31 December.
    fn clock(unix: u64) -> Option<LocalTime> {
        let days = unix / DAY;
        let (year, month, day) = match days {
            0 => (2026, 12, 30),
            1 => (2026, 12, 31),
            _ => (2027, 1, 1),
        };
        Some(LocalTime {
            year,
            month,
            day,
            hour: (unix % DAY / HOUR) as u8,
            minute: (unix % HOUR / MINUTE) as u8,
            second: (unix % MINUTE) as u8,
        })
    }

    #[test]
    fn one_and_many() {
        assert_eq!(count(1, "window", "windows"), "1 window");
        assert_eq!(count(0, "window", "windows"), "0 windows");
        assert_eq!(count(2, "window", "windows"), "2 windows");
        assert_eq!(names(&["Alpha"]), "Alpha");
        assert_eq!(names(&["Alpha", "Bravo"]), "Alpha and Bravo");
        let all = ["Alpha", "Bravo", "Charlie", "Delta"];
        assert_eq!(names(&all[..3]), "Alpha, Bravo and Charlie");
        assert_eq!(names(&all), "Alpha, Bravo and 2 more");
    }

    #[test]
    fn a_long_name_is_cut_by_its_signs() {
        let long = "\u{4e2d}".repeat(64);
        assert_eq!(short(&long).chars().count(), NAME);
        assert_eq!(short("Alpha"), "Alpha");
    }

    #[test]
    fn how_long_ago() {
        for (gone, words) in [
            (0, "just now"),
            (59, "just now"),
            (60, "1 minute ago"),
            (179, "2 minutes ago"),
            (HOUR, "1 hour ago"),
            (DAY - 1, "23 hours ago"),
            (DAY, "yesterday"),
            (2 * DAY, "2 days ago"),
        ] {
            assert_eq!(ago(10 * DAY, 10 * DAY - gone), words);
        }
        assert_eq!(ago(5, 9), "just now");
    }

    #[test]
    fn how_long_still() {
        for (left, words) in [
            (0, "in a minute"),
            (60, "in a minute"),
            (61, "in 2 minutes"),
            (240, "in 4 minutes"),
            (HOUR, "in 60 minutes"),
            (HOUR + 1, "in 2 hours"),
            (DAY + 1, "in 2 days"),
        ] {
            assert_eq!(in_time(7, 7 + left), words);
        }
        assert_eq!(left(271), "4:31");
    }

    #[test]
    fn an_hour_of_another_day_has_its_day() {
        let now = DAY + 22 * HOUR;
        assert_eq!(at(now, now + 50 * 60, &clock).unwrap(), "22:50");
        assert_eq!(at(now, 9 * HOUR, &clock).unwrap(), "30 Dec, 09:00");
        assert_eq!(at(now, 2 * DAY + 5, &clock).unwrap(), "1 Jan 2027");
        assert_eq!(at(now, now, &|_| None), None);
        assert_eq!(row_time(now, now - 29, &clock), "21:59:31");
        assert_eq!(row_time(now, 9 * HOUR, &clock), "30 Dec, 09:00");
        assert_eq!(row_time(now, now - 120, &|_| None), "2 minutes ago");
    }
}
