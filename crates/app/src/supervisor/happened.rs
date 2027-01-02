//! What happened, as sentences for the person. The lines of the log file say it in the program's
//! own words and with counts, also of the time before this start. Who it was about is known only
//! as long as the program runs: that is found by holding what is shown against what was shown
//! before.

use crate::home_assistant::Tried;
use crate::kept::LOG;
use crate::shown::{Character, Entry, Shown};
use crate::state::{Choice, Home};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// How many entries are shown.
const MOST: usize = 200;

/// How much of the end of the log file is read. A line has less than a hundred bytes.
const END: u64 = 32 * 1024;

/// The entries, from both.
#[derive(Default)]
pub(super) struct Happened {
    /// What the log file has, in its order.
    kept: Vec<Entry>,
    /// What was seen since the start, in its order.
    seen: Vec<Entry>,
    /// When the program started. What it saw itself is not taken from the file again.
    since: u64,
    /// The link that the next one is about, and its characters that were shown before.
    link: Option<String>,
    met: BTreeSet<u64>,
}

impl Happened {
    pub(super) fn since(since: u64) -> Happened {
        Happened {
            since,
            ..Happened::default()
        }
    }

    /// Reads the log file again.
    pub(super) fn read(&mut self, home: &Home) {
        let text = end_of_log(home).unwrap_or_default();
        let lines = text.lines().filter_map(|line| entry(line, self.since));
        self.kept = lines.collect();
    }

    /// Takes down who is new and what was answered for whom. `met` are the characters that the
    /// link knew before this start.
    pub(super) fn compare(&mut self, before: &Shown, after: &Shown, met: &[u64]) {
        if let (Some(before), Some(now)) = (before.others_read, after.others_read) {
            let text = match now {
                true => "Other programs on this PC may read the game itself through CCOmem now.",
                false => "Other programs may not read the game itself through CCOmem any more.",
            };
            self.seen.extend((before != now).then(|| Entry {
                time: after.now,
                text: text.to_owned(),
            }));
        }
        let key_id = |shown: &Shown| shown.link.as_ref().map(|link| link.key_id.clone());
        let link = key_id(after);
        if link != self.link {
            self.met = met.iter().copied().collect();
            self.link.clone_from(&link);
        }
        if link.is_none() {
            return;
        }
        let same = key_id(before) == link;
        for one in &after.characters {
            let old = before.characters.iter().find(|old| old.uid == one.uid);
            let text = match old.filter(|_| same) {
                Some(old) if old.choice != one.choice => answered(one),
                _ if one.seen.is_some() && !self.met.contains(&one.uid) => new(one),
                _ => None,
            };
            if one.seen.is_some() {
                self.met.insert(one.uid);
            }
            self.seen.extend(text.map(|text| Entry {
                time: after.now,
                text,
            }));
        }
        let over = self.seen.len().saturating_sub(MOST);
        self.seen.drain(..over);
    }

    /// All of it, the newest first.
    pub(super) fn entries(&self) -> Vec<Entry> {
        let mut all = [&self.kept[..], &self.seen].concat();
        // What is of the same second stays in its order.
        all.sort_by_key(|entry| entry.time);
        all.reverse();
        all.truncate(MOST);
        all
    }
}

fn name(one: &Character) -> Option<&str> {
    one.seen.as_ref().map(|seen| seen.name.as_str())
}

fn answered(one: &Character) -> Option<String> {
    let name = name(one)?;
    Some(match one.choice {
        Choice::Send => format!("You allowed {name} to be sent."),
        Choice::Never => format!("You said that {name} is not sent."),
        Choice::Skipped => format!("The site takes nothing of {name} any more."),
        Choice::NotAsked => return None,
    })
}

fn new(one: &Character) -> Option<String> {
    let name = name(one)?;
    match one.choice {
        Choice::NotAsked => Some(format!("New character: {name}. It waits for your answer.")),
        Choice::Send => Some(format!(
            "New character: {name}. It is sent without a question, as you chose."
        )),
        Choice::Never | Choice::Skipped => None,
    }
}

/// The last lines of the log file. The first of them may be cut.
fn end_of_log(home: &Home) -> Option<String> {
    let mut file = File::open(home.place(LOG)).ok()?;
    let length = file.metadata().ok()?.len();
    let from = length.saturating_sub(END);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.take(END).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if from == 0 {
        return Some(text);
    }
    text.split_once('\n').map(|(_, rest)| rest.to_owned())
}

/// What a line of the log says to a person. `None` for a line that only a report is made of.
fn entry(line: &str, since: u64) -> Option<Entry> {
    let mut parts = line.splitn(4, ' ');
    let time: u64 = parts.next()?.parse().ok()?;
    let (event, detail) = (parts.next()?, parts.next()?);
    let number: u64 = parts.next()?.parse().ok()?;
    let many = |one: &str, more: &str| match number {
        1 => format!("1 {one}"),
        _ => format!("{number} {more}"),
    };
    let plain = |text: &str| Some(text.to_owned());
    let text = match (event, detail) {
        ("run", "started") => plain("CCOmem started."),
        ("run", "ended" | "cut-short") => plain("CCOmem ended."),
        ("run", "failed") => plain("CCOmem failed and ended."),
        // These are told with the names, as long as the program runs that saw them.
        ("waiting" | "new", _) if time >= since => None,
        ("waiting", _) if number > 0 => Some(format!(
            "{} for your answer.",
            many("character waits", "characters wait")
        )),
        ("new", _) => Some(format!(
            "{} sent without a question, as you chose.",
            many("new character is", "new characters are")
        )),
        // The first one after a start can be empty: it only tells the site what is known.
        ("sent", _) => plain("Sent. The site has it."),
        ("skip", _) => Some(format!(
            "The site takes nothing of {} any more.",
            many("character", "characters")
        )),
        ("not-sent", "no-answer") => plain("The site did not answer. It is tried again."),
        ("not-sent" | "bad-request" | "too-large" | "book-not-sent", _) => {
            plain("Something could not be sent.")
        }
        ("slow-down" | "try-later", _) => plain("The site asked to wait."),
        ("time" | "clock", _) => plain("The clock of this PC is wrong, says the site."),
        ("ended", "too-old") | ("loop", "too-old") => {
            plain("The site takes nothing from this version of CCOmem any more.")
        }
        ("ended" | "signature" | "unknown-key" | "not-confirmed" | "number", _) => {
            plain("The link with the site ended.")
        }
        ("loop", "key") => plain("The key of this PC's link could not be used."),
        ("loop", "started") => plain("CCOmem looks at the game now."),
        ("loop", "nothing-to-do") => plain("CCOmem waits until this PC is linked."),
        ("loop", "not-agreed") => plain("CCOmem waits until you agreed to the notice."),
        ("reader", "there") => plain("The game reader is there."),
        ("reader", "stranger") => plain("Another program answered in place of the game reader."),
        ("reader", _) | ("loop", "not-installed") => plain("The game reader does not answer."),
        ("game", "no-client") => plain("The game does not run."),
        ("game", "not-in-world") => plain("The game runs, and no character is in the world."),
        ("game", "read") => Some(format!("{} read.", many("character is", "characters are"))),
        ("game", "unknown-build") => plain("CCOmem does not know this version of the game."),
        ("game", "refused") => plain("Windows did not let the reader open the game."),
        ("game", "stopped" | "unreadable") => plain("The game could not be read."),
        ("home-assistant", word) => {
            let tried = Tried::read(time, word)?;
            Some(format!("Home Assistant: {}.", tried.text()))
        }
        ("file-trouble", _) => plain("A file of CCOmem could not be used."),
        _ => None,
    }?;
    Some(Entry { time, text })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shown::{Linked, Seen};

    fn character(uid: u64, name: &str, choice: Choice) -> Character {
        Character {
            uid,
            seen: Some(Seen {
                uid,
                name: name.to_owned(),
                ..Seen::default()
            }),
            in_world: true,
            choice,
            sent: None,
        }
    }

    fn shown(now: u64, characters: Vec<Character>) -> Shown {
        Shown {
            now,
            link: Some(Linked {
                key_id: String::from("one"),
                ..Linked::default()
            }),
            characters,
            ..Shown::default()
        }
    }

    fn texts(happened: &Happened) -> Vec<String> {
        let entries = happened.entries().into_iter();
        entries.map(|entry| entry.text).collect()
    }

    #[test]
    fn what_is_new_is_told_once() {
        let mut happened = Happened::since(5);
        let waits = |uid, name| character(uid, name, Choice::NotAsked);
        let first = shown(10, vec![waits(1, "Alpha"), waits(2, "Bravo")]);
        // Alpha was met before this start, so only Bravo is new.
        happened.compare(&Shown::default(), &first, &[1]);
        happened.compare(&first, &first, &[]);
        let bravo = "New character: Bravo. It waits for your answer.";
        assert_eq!(texts(&happened), [bravo]);
        let second = shown(
            20,
            vec![
                character(1, "Alpha", Choice::Send),
                waits(2, "Bravo"),
                character(3, "Charlie", Choice::Send),
            ],
        );
        happened.compare(&first, &second, &[]);
        happened.compare(&second, &second, &[]);
        assert_eq!(
            texts(&happened),
            [
                "New character: Charlie. It is sent without a question, as you chose.",
                "You allowed Alpha to be sent.",
                bravo
            ]
        );
    }

    #[test]
    fn who_may_read_is_told_when_it_changes() {
        let mut happened = Happened::since(5);
        let is = |others_read| Shown {
            others_read,
            ..Shown::default()
        };
        let all = [None, Some(true), Some(true), None, Some(true), Some(false)].map(is);
        for two in all.windows(2) {
            happened.compare(&two[0], &two[1], &[]);
        }
        let ended = "Other programs may not read the game itself through CCOmem any more.";
        assert_eq!(texts(&happened), [ended]);
        happened.compare(&is(Some(false)), &is(Some(true)), &[]);
        let begun = "Other programs on this PC may read the game itself through CCOmem now.";
        assert_eq!(texts(&happened), [begun, ended]);
    }

    #[test]
    fn a_line_of_the_log_is_a_sentence() {
        let said = |line: &str| entry(line, 100).map(|entry| entry.text);
        for (line, text) in [
            ("7 sent  512", "Sent. The site has it."),
            ("7 waiting  1", "1 character waits for your answer."),
            (
                "7 new sent 2",
                "2 new characters are sent without a question, as you chose.",
            ),
            (
                "7 home-assistant taken 0",
                "Home Assistant: it took the message.",
            ),
            ("7 game read 1", "1 character is read."),
        ] {
            assert_eq!(said(line).as_deref(), Some(text));
        }
        for line in [
            "",
            "7",
            "x sent  1",
            "7 sent ",
            "7 made-up word 0",
            "7 home-assistant made-up 0",
            // Who it was is told from what was seen.
            "100 waiting  1",
            "100 new sent 1",
        ] {
            assert_eq!(said(line), None, "{line}");
        }
    }
}
