//! `ccomem` without a word: where things stand, and the one thing to do next.
//! [`screen`] is made of facts alone. Asking for them starts nothing.

use crate::gate;
use crate::home_assistant::{self, Tried};
use crate::looking::Nobody;
use crate::outside::Outside;
use crate::send::{seconds, End};
use crate::show::ago;
use crate::state::{Choice, Home, Link, StateError};

/// How the reader starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Starts {
    WithWindows,
    WhenAsked,
    /// There is no service.
    WindowsAsks,
}

/// The link of this PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linked {
    /// Both names are fit to be shown.
    pub account: String,
    pub site: String,
    /// Why nothing goes there any more.
    pub ended: Option<End>,
    pub characters: Characters,
}

/// How many characters there are of each kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Characters {
    pub sent: usize,
    pub never: usize,
    pub skipped: usize,
    /// How many wait for an answer. `None` when the reader did not say.
    pub waiting: Option<usize>,
}

/// Where things stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub installed: bool,
    pub starts: Starts,
    pub agreed: bool,
    pub link: Option<Linked>,
    /// Why the reader knows no character, where it was asked and says so.
    pub nobody: Option<Nobody>,
    pub running: bool,
    /// Whether Home Assistant is on, and what came of the last message.
    pub home_assistant: Option<Option<Tried>>,
    /// Whether the person let other programs read the game through the reader.
    pub others_read: bool,
    /// This PC's clock in Unix seconds.
    pub now: u64,
}

impl Characters {
    /// Counts what the person said, and with a book also who waits.
    pub fn of(link: &Link, known: Option<&[u64]>) -> Characters {
        let waits = |&&uid: &&u64| link.choice(uid) == Choice::NotAsked;
        let sent = |&&uid: &&u64| link.choice(uid) == Choice::Send;
        Characters {
            sent: link.allowed.iter().filter(sent).count(),
            never: link.refused.len(),
            skipped: link.skip.len(),
            waiting: known.map(|known| known.iter().filter(waits).count()),
        }
    }

    pub(crate) fn line(&self) -> String {
        let skipped = match self.skipped {
            0 => String::new(),
            count => format!(", skipped as the site said: {count}"),
        };
        let waiting = match self.waiting {
            Some(count) => count.to_string(),
            None => String::from("not known while the reader is not asked"),
        };
        format!(
            "Characters: sent: {}, never sent: {}{skipped}, waiting for your answer: {waiting}.",
            self.sent, self.never
        )
    }

    /// Whether the person has something to answer.
    fn ask(&self) -> bool {
        let nobody = self.sent + self.never + self.skipped == 0;
        self.waiting.map_or(nobody, |waiting| waiting > 0)
    }
}

impl Facts {
    pub(crate) fn reader_line(&self) -> &'static str {
        match (self.installed, self.starts) {
            (false, _) => "Installed: no.",
            (_, Starts::WithWindows) => "Installed: yes. The reader starts with Windows.",
            (_, Starts::WhenAsked) => "Installed: yes. The reader starts when you ask.",
            (_, Starts::WindowsAsks) => {
                "Installed: yes. The reader has no service: Windows asks each time."
            }
        }
    }

    pub(crate) fn running_line(&self) -> &'static str {
        match self.running {
            true => "Running: yes.",
            false => "Running: no.",
        }
    }

    pub(crate) fn home_assistant_line(&self) -> String {
        match &self.home_assistant {
            None => String::from("Home Assistant: off."),
            Some(None) => String::from("Home Assistant: on. Nothing was sent there yet."),
            Some(Some(tried)) => format!(
                "Home Assistant: on. Last message: {}, {}.",
                ago(self.now, tried.time),
                tried.text()
            ),
        }
    }

    /// The first thing that is still to be done.
    fn next(&self) -> &'static str {
        if !self.installed {
            return "Next: run ccomem-setup.exe";
        }
        if !self.agreed {
            return "Next: ccomem consent";
        }
        match &self.link {
            None if self.home_assistant.is_none() => return "Next: ccomem link",
            None => {}
            Some(link) => match link.ended {
                Some(End::TooOld) => return "Next: get a newer version of CCOmem",
                Some(end) if end.said_by_site() => return "Next: ccomem link",
                Some(_) => return "Next: ccomem unlink, then ccomem link",
                None if link.characters.ask() => return "Next: ccomem characters",
                None => {}
            },
        }
        match self.running {
            false => "Next: ccomem start",
            true => "Everything is set.",
        }
    }
}

/// Stands there only while it is so.
pub(crate) const OTHERS_READ: &str =
    "Other programs on this PC can read the game through CCOmem. To end that: ccomem raw off";

/// The whole screen.
pub fn screen(facts: &Facts) -> String {
    let mut lines = vec![
        format!("CCOmem {}", crate::version()),
        facts.reader_line().to_owned(),
        String::from(match facts.agreed {
            true => "Notice: you agreed to it.",
            false => "Notice: not agreed yet.",
        }),
    ];
    match &facts.link {
        None => lines.push(String::from("Link: this PC is not linked.")),
        Some(link) => {
            let Linked { account, site, .. } = link;
            lines.push(match link.ended {
                None => format!("Link: this PC is linked to the account {account} at {site}."),
                Some(_) => format!("Link: this PC was linked to the account {account} at {site}."),
            });
            lines.push(link.characters.line());
        }
    }
    lines.extend(facts.nobody.map(|why| why.to_string()));
    lines.push(facts.running_line().to_owned());
    lines.push(facts.home_assistant_line());
    lines.extend(facts.others_read.then(|| OTHERS_READ.to_owned()));
    lines.push(facts.next().to_owned());
    lines.join("\n")
}

/// Asks Windows how the reader starts.
pub(crate) fn starts(outside: &Outside) -> Starts {
    match outside.programs.with_windows() {
        Some(true) => Starts::WithWindows,
        Some(false) => Starts::WhenAsked,
        None => Starts::WindowsAsks,
    }
}

/// Asks where things stand. `known` are the characters of the reader's book,
/// where it was asked.
pub(crate) fn facts(
    outside: &Outside,
    home: &Home,
    known: Option<&[u64]>,
) -> Result<Facts, StateError> {
    let link = home.link()?;
    let site = home.site_in_use()?;
    let linked = match &link {
        None => None,
        Some(link) => Some(Linked {
            account: link.account.clone(),
            site: link.site_name.clone(),
            ended: End::kept(&home.last(&link.key_id)?),
            characters: Characters::of(link, known),
        }),
    };
    Ok(Facts {
        installed: outside.programs.reader_there(),
        starts: starts(outside),
        agreed: gate::agreed(&home.store()?, &site),
        link: linked,
        nobody: None,
        running: home.running_app().is_some(),
        home_assistant: home_assistant::target(home).map(|_| home.tried()),
        others_read: others_read(outside),
        now: seconds(outside),
    })
}

/// Whether other programs may read the game. Where Windows does not say, nothing is said of it.
pub(crate) fn others_read(outside: &Outside) -> bool {
    outside.programs.others_read() == Some(true)
}

/// `ccomem`. A reader that runs is asked who is in its book. None is started.
pub(crate) fn overview(outside: &Outside, home: &Home) -> bool {
    let asked = outside.readers.connect().and_then(|mut one| {
        let book = one.book()?;
        let nobody = match book.characters.is_empty() {
            true => Nobody::at_once(one.counts()?.as_ref()),
            false => None,
        };
        Ok((book, nobody))
    });
    let (book, nobody) = asked.ok().unzip();
    let known: Option<Vec<u64>> =
        book.map(|book| book.characters.iter().map(|one| one.uid).collect());
    match facts(outside, home, known.as_deref()) {
        Ok(mut facts) => {
            facts.nobody = nobody.flatten();
            outside.console.say(&screen(&facts));
            true
        }
        Err(error) => {
            outside.console.say(&format!("{error}."));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_798_700_000;

    fn all_set() -> Facts {
        Facts {
            installed: true,
            starts: Starts::WhenAsked,
            agreed: true,
            link: Some(Linked {
                account: String::from("alpha"),
                site: String::from("Example"),
                ended: None,
                characters: Characters {
                    sent: 1,
                    never: 2,
                    skipped: 0,
                    waiting: Some(0),
                },
            }),
            nobody: None,
            running: true,
            home_assistant: Some(Tried::read(NOW - 300, "taken")),
            others_read: false,
            now: NOW,
        }
    }

    fn next(change: impl FnOnce(&mut Facts)) -> String {
        let mut facts = all_set();
        change(&mut facts);
        screen(&facts).lines().last().unwrap().to_owned()
    }

    fn characters(facts: &mut Facts) -> &mut Characters {
        &mut facts.link.as_mut().unwrap().characters
    }

    #[test]
    fn the_whole_screen() {
        let expected = format!(
            "CCOmem {}\n\
             Installed: yes. The reader starts when you ask.\n\
             Notice: you agreed to it.\n\
             Link: this PC is linked to the account alpha at Example.\n\
             Characters: sent: 1, never sent: 2, waiting for your answer: 0.\n\
             Running: yes.\n\
             Home Assistant: on. Last message: 5 minutes ago, it took the message.\n\
             Everything is set.",
            crate::version()
        );
        assert_eq!(screen(&all_set()), expected);
        let mut facts = all_set();
        facts.starts = Starts::WindowsAsks;
        facts.link = None;
        facts.running = false;
        facts.home_assistant = Some(None);
        let text = screen(&facts);
        for line in [
            "Installed: yes. The reader has no service: Windows asks each time.",
            "Link: this PC is not linked.",
            "Running: no.",
            "Home Assistant: on. Nothing was sent there yet.",
        ] {
            assert!(text.lines().any(|one| one == line), "{text}");
        }
        assert!(!text.contains("Characters:"));
        facts.others_read = true;
        let with = screen(&facts);
        assert!(
            with.contains(OTHERS_READ) && !text.contains(OTHERS_READ),
            "{with}"
        );
    }

    #[test]
    fn the_first_thing_to_do_is_named() {
        // Each of these states lacks everything that a later one lacks too.
        let mut facts = all_set();
        facts.running = false;
        let mut steps = vec![screen(&facts)];
        characters(&mut facts).waiting = Some(1);
        steps.push(screen(&facts));
        facts.link = None;
        facts.home_assistant = None;
        steps.push(screen(&facts));
        facts.agreed = false;
        steps.push(screen(&facts));
        facts.installed = false;
        steps.push(screen(&facts));
        let last: Vec<&str> = steps
            .iter()
            .map(|text| text.lines().last().unwrap())
            .collect();
        assert_eq!(
            last,
            [
                "Next: ccomem start",
                "Next: ccomem characters",
                "Next: ccomem link",
                "Next: ccomem consent",
                "Next: run ccomem-setup.exe",
            ]
        );
    }

    #[test]
    fn home_assistant_alone_needs_no_link() {
        assert_eq!(next(|facts| facts.link = None), "Everything is set.");
        let next = next(|facts| {
            facts.link = None;
            facts.running = false;
        });
        assert_eq!(next, "Next: ccomem start");
    }

    #[test]
    fn unasked_characters_come_first() {
        // While the reader is not asked, only a person who never answered has to.
        assert_eq!(
            next(|facts| characters(facts).waiting = None),
            "Everything is set."
        );
        let nobody = Characters::default();
        assert_eq!(
            next(|facts| *characters(facts) = nobody),
            "Next: ccomem characters"
        );
    }

    #[test]
    fn an_ended_link_is_no_good_state() {
        let ended = |end| next(|facts| facts.link.as_mut().unwrap().ended = Some(end));
        for end in [End::Unlinked, End::NotConfirmed] {
            assert_eq!(ended(end), "Next: ccomem link");
        }
        // The site still has this one, and unlinking tells it.
        assert_eq!(
            ended(End::OutOfStep),
            "Next: ccomem unlink, then ccomem link"
        );
        assert_eq!(ended(End::TooOld), "Next: get a newer version of CCOmem");
    }
}
