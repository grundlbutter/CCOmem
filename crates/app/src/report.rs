//! The text that a person copies when they ask somebody for help.
//!
//! It is made for other people's eyes: fixed words, counts, times and error numbers. What names a
//! person, a character, an account, a place or a key is not in it, whatever the files say. It may
//! say that there is such a thing.

use crate::show::moment;
use crate::shown::{Character, HomeAssistant, Shown};
use crate::state::Choice;
use std::fmt::Write;

/// The most lines of the log in a report, the newest ones.
const LINES: usize = 200;

/// The most letters of one word of the log.
const WORD: usize = 24;

/// The largest number of the log that is shown. The id of a character is larger.
const NUMBER: u64 = 999_999;

/// Makes the text, from how everything stands and from the lines of the log file.
pub fn text(shown: &Shown, log: &str) -> String {
    let mut text = String::new();
    let mut line = |words: &str, what: String| {
        let _a_text_takes_all = writeln!(text, "{words}: {what}");
    };
    let yes = |is: bool| String::from(if is { "yes" } else { "no" });
    let time = |time: Option<u64>| time.map_or(String::from("never"), moment);

    line("CCOmem", crate::version().to_owned());
    if crate::DEVELOPMENT.is_some() {
        line("Development build", yes(true));
    }
    line("Made", moment(shown.now));
    line("Program", format!("{:?}", shown.life));
    line("Notice agreed", yes(shown.agreed));
    for error in [shown.trouble, shown.facts.trouble].into_iter().flatten() {
        line("File", error.to_string());
    }
    let start = shown.sign_in.map(|start| format!("{start:?}"));
    line("Starts at sign-in", start.unwrap_or("not known".into()));
    let starts = shown.reader_starts.map(|starts| format!("{starts:?}"));
    line("Game reader starts", starts.unwrap_or("not known".into()));
    let others = shown.others_read.map(yes);
    line(
        "Other programs may read the game",
        others.unwrap_or("not known".into()),
    );
    line("Game reader", format!("{:?}", shown.facts.reader));
    line(
        "Windows of the game",
        match shown.facts.game {
            None => String::from("not known"),
            Some(of) => format!(
                "{}, read {}, no character {}, unknown build {}, unreadable {}, stopped {}, \
                 refused {}, administrator {}, listening {}",
                of.seen,
                of.read,
                of.no_character,
                of.unknown_build,
                of.unreadable,
                of.stopped,
                of.refused,
                of.elevated,
                of.listening
            ),
        },
    );
    line(
        "Newer versions of the game known",
        yes(shown.facts.newer_builds),
    );
    let of = |choice: Choice| {
        let is = |one: &&Character| one.choice == choice;
        shown.characters.iter().filter(is).count()
    };
    line(
        "Characters",
        format!(
            "{}, sent {}, never {}, not asked {}, kept away {}, in the world {}",
            shown.characters.len(),
            of(Choice::Send),
            of(Choice::Never),
            of(Choice::NotAsked),
            of(Choice::Skipped),
            shown.facts.in_world.len()
        ),
    );
    match &shown.link {
        None => line("Linked", yes(false)),
        Some(link) => {
            line("Linked", yes(true));
            line(
                "Linked since",
                link.since.map_or("not known".into(), moment),
            );
            line("New characters are sent", yes(link.send_new));
            let ended = link.ended.map(|ended| format!("{ended:?}"));
            line("Link ended", ended.unwrap_or(yes(false)));
            let upload = &shown.facts.upload;
            line("Last upload", time(upload.time));
            line(
                "What came of it",
                format!("{:?}, characters {}", upload.came, upload.characters),
            );
            line("Taken before", yes(upload.taken_before));
            line("Waits until", upload.next.map_or("no".into(), moment));
            line("Clock was ahead", yes(upload.later.is_some()));
        }
    }
    line(
        "Home Assistant",
        String::from(match &shown.home_assistant {
            HomeAssistant::Off => "off",
            HomeAssistant::On {
                encrypted: true, ..
            } => "on, encrypted",
            HomeAssistant::On { .. } => "on, not encrypted",
            HomeAssistant::KeyNotRead => "on, and its key could not be read",
        }),
    );
    if let Some(tried) = shown.facts.tried {
        let (when, what) = (moment(tried.time), tried.text());
        line("Last message there", format!("{when}, {what}"));
    }

    text.push_str("\nLog, the newest line last:\n");
    let lines: Vec<&str> = log.lines().collect();
    let from = lines.len().saturating_sub(LINES);
    let (mut left_out, lines) = (0, lines.iter().skip(from));
    for kept in lines {
        match log_line(kept) {
            Some(line) => text.extend([line.as_str(), "\n"]),
            None => left_out += 1,
        }
    }
    if left_out > 0 {
        let _a_text_takes_all = writeln!(text, "Lines that were left out: {left_out}");
    }
    text
}

/// A line of the log as [`Home::note`](crate::state::Home::note) writes it: a time, one or two words of the program, and a
/// number. `None` for any other, for nobody knows what is in it.
fn log_line(line: &str) -> Option<String> {
    let parts: Vec<&str> = line.split(' ').collect();
    let [time, event, detail, number] = parts.as_slice() else {
        return None;
    };
    let plain = |word: &str| {
        word.len() <= WORD
            && word.starts_with(|first: char| first.is_ascii_lowercase())
            && word
                .bytes()
                .all(|one| one.is_ascii_lowercase() || b"-_.".contains(&one))
    };
    if !plain(event) || !(detail.is_empty() || plain(detail)) {
        return None;
    }
    let number: u64 = number.parse().ok()?;
    let number = match number {
        0 => String::new(),
        1..=NUMBER => format!(" {number}"),
        _ => String::from(" (a large number)"),
    };
    let time = moment(time.parse().ok()?);
    let gap = if detail.is_empty() { "" } else { " " };
    Some(format!("{time} {event}{gap}{detail}{number}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shown::{Entry, Facts, Linked, Seen, Upload};

    const NOW: u64 = 1_798_700_000;
    const ID: u64 = 1_000_001;

    /// Everything that names somebody is filled in, and the log holds lines that no part of this
    /// program writes.
    #[test]
    fn nobody_is_named() {
        let secret = || String::from("zulu");
        let seen = Seen {
            uid: ID,
            name: secret(),
            ..Seen::default()
        };
        let shown = Shown {
            now: NOW,
            site: secret(),
            label: secret(),
            link: Some(Linked {
                key_id: secret(),
                account: secret(),
                site_name: secret(),
                goes_to: secret(),
                ..Linked::default()
            }),
            characters: vec![Character {
                uid: ID,
                seen: Some(seen.clone()),
                in_world: true,
                choice: Choice::Send,
                sent: Some(NOW),
            }],
            home_assistant: HomeAssistant::On {
                address: secret(),
                encrypted: true,
            },
            facts: Facts {
                characters: vec![seen],
                in_world: vec![ID],
                upload: Upload {
                    time: Some(NOW),
                    later: Some(NOW),
                    ..Upload::default()
                },
                newest: Some(secret()),
                ..Facts::default()
            },
            log: vec![Entry {
                time: NOW,
                text: secret(),
            }],
            ..Shown::default()
        };
        let odd = [
            "1798700000 sent Zulu 5",
            "1798700000 sent zulu5 5",
            "1798700000 https://example.com/zulu  5",
            "1798700000 sent  5 zulu",
            "1798700000 sent  zulu",
            "zulu sent  5",
            "1798700000 sent zulu+ 5",
            "1798700000 zulu-with-far-too-many-letters  5",
            "1798700000\tzulu\t\t5",
            "1798700000",
            "{\"zulu\": 1}",
        ];
        let id = format!("1798700000 skip  {ID}");
        let report = text(&shown, &format!("{}\n{id}\n", odd.join("\n")));
        assert!(!report.to_lowercase().contains("zulu"), "{report}");
        assert!(!report.contains(&ID.to_string()), "{report}");
        assert!(report.contains(&format!("Lines that were left out: {}\n", odd.len())));
        assert!(report.contains("skip (a large number)"));
        assert!(report.contains("Characters: 1, sent 1, never 0, not asked 0, kept away 0"));
        assert!(report.contains("Home Assistant: on, encrypted"));
    }

    #[test]
    fn the_newest_lines_of_the_log_are_in_it() {
        let lines: Vec<String> = (1..=300)
            .map(|number| format!("{NOW} file-trouble link.json {number}\n"))
            .collect();
        let report = text(&Shown::default(), &lines.concat());
        assert!(report.ends_with(" file-trouble link.json 300\n"));
        assert!(report.contains(" link.json 101\n") && !report.contains(" link.json 100\n"));
        assert!(!report.contains("left out"));
    }
}
