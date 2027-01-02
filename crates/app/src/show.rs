//! The commands that show a person where things stand and take their choices:
//! `characters`, `status`, `preview` and `sent`.

use crate::batch::{self, Broken, BODY_MOST};
use crate::ensure::{self, NoReader};
use crate::gate;
use crate::home_assistant;
use crate::kept::Last;
use crate::looking::{self, Nobody};
use crate::outside::{forget_typed, Heard, Outside};
use crate::overview::{self, Characters, Facts};
use crate::proto::shown;
use crate::reader::{Book, Reader, ReaderError};
use crate::send::{left, seconds, End};
use crate::state::{Choice, Home, Link, StateError};
use ccomem_win_user::sha256;
use std::collections::BTreeSet;
use std::time::Duration;

/// How long the person has for each answer.
const ANSWER: Duration = Duration::from_secs(10 * 60);

const NOT_LINKED: &str = "This PC is not linked. Link it first: ccomem link";

/// What is missing while the reader has not found the game's messages.
const NOT_HEARD: &str =
    "The reader does not hear every game client yet, which can take a minute or two. Until then \
     it misses what you open there: warehouses, the Treasure Bank and the Compose Bank.";

/// The same where the app does not run. The reader looks for them only for a program that
/// stays, so they are not found later either.
const NOT_HEARD_WITHOUT_APP: &str =
    "The reader hears the game's messages only while CCOmem runs. Until then it misses what you \
     open there: warehouses, the Treasure Bank and the Compose Bank.";

/// The link of this PC. Says so when there is none.
fn linked(outside: &Outside, home: &Home) -> Option<Link> {
    match home.link() {
        Ok(Some(link)) => return Some(link),
        Ok(None) => outside.console.say(NOT_LINKED),
        Err(error) => outside.console.say(&format!("{error}.")),
    }
    None
}

type Connected = (Box<dyn Reader>, Book);

fn ask_reader(outside: &Outside) -> Result<Connected, NoReader> {
    let mut reader = ensure::reader(outside, false)?;
    let book = reader.book().map_err(NoReader::Failed)?;
    Ok((reader, book))
}

/// The reader and its book. Says so when it cannot be asked.
fn reader_and_book(outside: &Outside) -> Option<Connected> {
    let asked = ask_reader(outside);
    if let Err(error) = &asked {
        outside.console.say(&error.to_string());
    }
    asked.ok()
}

/// Why nobody can say what would be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoPreview {
    /// This PC is not linked.
    NotLinked,
    /// The reader could not be asked.
    Reader(NoReader),
    /// A file of the program could not be used.
    File(StateError),
    /// What the reader knows cannot be sent: it is not as it must be.
    NotFit(Broken),
    /// The reader does not know this character now.
    NotKnown,
}

/// The exact bytes that would be sent next, or `None` when that is nothing. With `uid` they hold
/// that character alone, as if it were allowed and nothing of it was sent before. Nothing is
/// sent and no file is changed.
///
/// It asks the reader, which can take some seconds while that one starts. Before the person
/// agreed to the notice it asks nobody.
pub fn preview_of(
    outside: &Outside,
    home: &Home,
    uid: Option<u64>,
) -> Result<Option<Vec<u8>>, NoPreview> {
    let Some(mut link) = home.link().map_err(NoPreview::File)? else {
        return Err(NoPreview::NotLinked);
    };
    if !gate::is_open(home) {
        return Err(NoPreview::Reader(NoReader::Failed(ReaderError::NotAgreed)));
    }
    let (_, book) = ask_reader(outside).map_err(NoPreview::Reader)?;
    let last = match uid {
        None => home.last(&link.key_id).map_err(NoPreview::File)?,
        Some(uid) => {
            if !book.characters.iter().any(|one| one.uid == uid) {
                return Err(NoPreview::NotKnown);
            }
            // Only this copy in memory allows it, and nobody else.
            (link.allowed, link.refused, link.skip) = (vec![uid], Vec::new(), Vec::new());
            Last::default()
        }
    };
    match batch::next(&book, &link, &last, true, BODY_MOST, &sha256) {
        Ok(batch) => Ok(batch.map(|batch| batch.body(seconds(outside)))),
        Err(broken) => Err(NoPreview::NotFit(broken)),
    }
}

/// The exact bytes of the body that was sent last, or `None` when nothing was sent yet.
pub fn last_sent(home: &Home) -> Result<Option<Vec<u8>>, StateError> {
    match home.sent_numbers().first() {
        Some(&number) => home.sent_body(number).map(Some),
        None => Ok(None),
    }
}

/// What came of an answer about a character: see [`choose`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chosen {
    /// It is kept.
    Kept,
    /// The link that it was given for is not there any more. Nothing was changed.
    OtherLink,
    /// The person gave another answer for that character since, which stands.
    Outdated,
    /// A yes to one that the reader keeps away, and the reader could not be told to read it
    /// again. Nothing was changed.
    NoReader(NoReader),
}

/// Whether the reader keeps this character away, because this site said so or the one of a link
/// that is gone. A yes to such a one has to ask the reader, and so may take some seconds.
pub(crate) fn is_kept_away(home: &Home, uid: u64) -> Result<bool, StateError> {
    let link = home.link()?;
    let now = link.is_some_and(|link| link.choice(uid) == Choice::Skipped);
    Ok(now || home.old_skips()?.contains(&uid))
}

/// Keeps the person's yes or never for a character, in the link with this key and in no other.
///
/// It waits for a file, and for the reader where [`is_kept_away`] says so. The person may answer
/// again meanwhile: `stands` says whether this is still their last answer. It is asked at the
/// moment when the file is changed, so that a yes never undoes a later never.
pub fn choose(
    outside: &Outside,
    home: &Home,
    key_id: &str,
    uid: u64,
    send: bool,
    stands: &dyn Fn() -> bool,
) -> Result<Chosen, StateError> {
    let Some(link) = home.link()?.filter(|link| link.key_id == key_id) else {
        return Ok(Chosen::OtherLink);
    };
    let skipped_now = link.choice(uid) == Choice::Skipped;
    if skipped_now && !send {
        // It stays on the list of the skipped ones, which is as good as never.
        return Ok(Chosen::Kept);
    }
    let kept_away = send && (skipped_now || home.old_skips()?.contains(&uid));
    if kept_away {
        let told = ensure::reader(outside, false)
            .and_then(|mut reader| reader.unskip(uid).map_err(NoReader::Failed));
        if let Err(why) = told {
            return Ok(Chosen::NoReader(why));
        }
    }
    let change = |link: &mut Link| {
        let stands = stands();
        if stands {
            link.choose(uid, send);
        }
        stands
    };
    Ok(match home.change_link(key_id, change)? {
        None => Chosen::OtherLink,
        Some(false) => Chosen::Outdated,
        Some(true) => {
            if kept_away {
                home.lift_old_skip(uid)?;
            }
            Chosen::Kept
        }
    })
}

/// `ccomem preview`: writes the exact bytes of the next batch, and nothing
/// around them. Nothing is sent and no file is changed.
pub fn preview(outside: &Outside, home: &Home) -> bool {
    let say = |text: &str| outside.console.say(text);
    let Some(link) = linked(outside, home) else {
        return false;
    };
    let Some((_, book)) = reader_and_book(outside) else {
        return false;
    };
    let last = match home.last(&link.key_id) {
        Ok(last) => last,
        Err(error) => {
            say(&format!("Nothing is sent: {error}."));
            return false;
        }
    };
    match batch::next(&book, &link, &last, true, BODY_MOST, &sha256) {
        Ok(Some(batch)) => outside.console.show(&batch.body(seconds(outside))),
        Ok(None) => say("There is nothing to send now."),
        Err(broken) => {
            say(&format!("Nothing is sent: {broken}."));
            return false;
        }
    }
    true
}

/// `ccomem sent`: lists the bodies that were sent last, or writes one of
/// them. The newest is number 1.
pub fn sent(outside: &Outside, home: &Home, which: Option<usize>) -> bool {
    let say = |text: &str| outside.console.say(text);
    let numbers = home.sent_numbers();
    if let Some(which) = which {
        let Some(&number) = which.checked_sub(1).and_then(|at| numbers.get(at)) else {
            say("There is no such number in the list of ccomem sent.");
            return false;
        };
        return match home.sent_body(number) {
            Ok(body) => {
                outside.console.show(&body);
                true
            }
            Err(error) => {
                say(&format!("{error}."));
                false
            }
        };
    }
    if numbers.is_empty() {
        say("Nothing was sent yet.");
    }
    for (place, &number) in numbers.iter().enumerate() {
        // A request's number is the clock in milliseconds, as long as the clock runs right.
        let when = ago(seconds(outside), number / 1000);
        let size = home.sent_body(number).map_or(0, |body| body.len());
        say(&format!("{}: {when}, {size} bytes", place + 1));
    }
    if !numbers.is_empty() {
        say("To see one of them: ccomem sent <number>");
    }
    true
}

/// How many characters the person has to answer for.
pub(crate) fn waiting_text(count: usize) -> String {
    let who = match count {
        1 => String::from("1 character waits"),
        _ => format!("{count} characters wait"),
    };
    format!("{who} for your answer: run ccomem characters")
}

/// How long ago something was, in words.
pub(crate) fn ago(now: u64, then: u64) -> String {
    match now.saturating_sub(then) {
        0..120 => String::from("just now"),
        gone @ 120..7200 => format!("{} minutes ago", gone / 60),
        gone @ 7200..172_800 => format!("{} hours ago", gone / 3600),
        gone => format!("{} days ago", gone / 86400),
    }
}

/// A moment as a date and a time in UTC.
pub(crate) fn moment(seconds: u64) -> String {
    let (day, rest) = (seconds / 86400, seconds % 86400);
    // The days are counted from 1 March of the year 0, so that a leap day is
    // the last day of its year. 400 years always have 146,097 days.
    let day = day + 719_468;
    let (era, day) = (day / 146_097, day % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (year, month) = match month {
        0..10 => (era * 400 + year, month + 3),
        _ => (era * 400 + year + 1, month - 9),
    };
    let (hour, minute) = (rest / 3600, rest % 3600 / 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// A wait of more than this many seconds is said to the person.
const LONG_WAIT: u64 = 3600;

/// What the kept word for the result of a batch means.
fn result(word: &str) -> &'static str {
    match word {
        "accepted" => "the site has it",
        "no-answer" => "the site did not answer",
        "not-understood" => "the site's answer was not understood",
        "bad-request" | "too-large" => "the site could not take it",
        "time" | "clock" => "this PC's clock is not right",
        "unlinked" | "signature" | "unknown-key" => "this PC is no longer linked at the site",
        "withdrawn" => "it was held back, for you changed what may be sent",
        "slow-down" | "try-later" => "the site asked to wait",
        _ => "the site refused it",
    }
}

/// `ccomem status`: one screen of facts. It sends nothing.
pub fn status(outside: &Outside, home: &Home) -> bool {
    let say = |text: String| outside.console.say(&text);
    say(format!("CCOmem {}", crate::version()));
    if let Some(what) = crate::DEVELOPMENT {
        say(what.to_owned());
    }
    let (settings, store, link) = match (home.settings(), home.store(), home.link()) {
        (Ok(settings), Ok(store), Ok(link)) => (settings, store, link),
        (Err(error), ..) | (_, Err(error), _) | (.., Err(error)) => {
            say(format!("{error}."));
            return false;
        }
    };
    let site = link.as_ref().map_or(settings.site(), |link| &link.site);
    say(match gate::agreed(&store, site) {
        true => String::from("Notice: you agreed to it."),
        false => String::from("Notice: not agreed yet. Read it: ccomem consent"),
    });
    let last = link.as_ref().map(|link| home.last(&link.key_id));
    let last = match last.transpose() {
        Ok(last) => last,
        Err(error) => {
            say(format!("Nothing is sent: {error}."));
            None
        }
    };
    let end = last.as_ref().and_then(End::kept);
    let facts = Facts {
        installed: outside.programs.reader_there(),
        starts: overview::starts(outside),
        agreed: gate::agreed(&store, site),
        link: None,
        nobody: None,
        running: home.running_app().is_some(),
        home_assistant: home_assistant::target(home).map(|_| home.tried()),
        others_read: overview::others_read(outside),
        now: seconds(outside),
    };
    say(facts.reader_line().to_owned());
    say(match &link {
        Some(link) if end.is_some() => format!(
            "Link: this PC was linked to the account {} at {} ({}).",
            link.account, link.site_name, link.site
        ),
        Some(link) => format!(
            "Link: this PC sends to the account {} at {} ({}).",
            link.account, link.site_name, link.site
        ),
        None => String::from("Link: this PC is not linked. To link it: ccomem link"),
    });
    let sends = link.is_some() && end.is_none() || facts.home_assistant.is_some();
    if let Some(end) = end {
        say(end.to_string());
    }
    let mut whole = true;
    let asked = ensure::reader(outside, false).and_then(|mut reader| {
        let seen = looking::settle(outside, &mut *reader).map_err(NoReader::Failed);
        let (counts, book) = seen?;
        let clients = reader.clients().map_err(NoReader::Failed)?;
        Ok((clients, counts, book))
    });
    let book = match asked {
        Ok((clients, counts, book)) => {
            // A client that was not looked at yet is not known either. The counts tell the two apart.
            let unknown = match &counts {
                Some(counts) => counts.unknown_build,
                None => clients.iter().filter(|client| !client.known).count() as u64,
            };
            let playing = clients
                .iter()
                .filter(|client| client.character.is_some())
                .count();
            // One that Windows did not let the reader open is in the counts only.
            let seen = match &counts {
                Some(counts) => counts.seen,
                None => clients.len() as u64,
            };
            say(format!(
                "Reader: it runs. Game clients: {seen}, with a character in the world: {playing}."
            ));
            let why = match &counts {
                _ if book.characters.is_empty() => Nobody::settled(counts.as_ref()),
                Some(counts) => Nobody::not_read(counts),
                None => (unknown > 0).then_some(Nobody::UnknownBuild),
            };
            if let Some(why) = why {
                if why == Nobody::UnknownBuild && seen > 1 {
                    say(format!(
                        "Game clients of an unknown build: {unknown} of {seen}."
                    ));
                }
                say(why.to_string());
                let images = clients.iter().filter(|client| !client.known);
                let images: BTreeSet<_> = images.filter_map(|client| client.image).collect();
                for (stamp, size) in images {
                    if why == Nobody::UnknownBuild {
                        say(format!(
                            "Its numbers, for a report: {stamp:08x} {size:08x}."
                        ));
                    }
                }
            }
            if let Some(counts) = counts {
                say(format!(
                    "The reader counts: seen: {}, read: {}, without a character in the world: {}, \
                     of an unknown build: {}, not readable: {}, stopped: {}, refused by Windows: \
                     {}. Of those it reads: with administrator rights: {}, whose messages it \
                     hears: {}, confirmed by the server as your own character: {}.",
                    counts.seen,
                    counts.read,
                    counts.no_character,
                    counts.unknown_build,
                    counts.unreadable,
                    counts.stopped,
                    counts.refused,
                    counts.elevated,
                    counts.listening,
                    counts.own_message
                ));
                if counts.listening < counts.read {
                    say(match facts.running {
                        true => NOT_HEARD.to_owned(),
                        false if sends => {
                            format!("{NOT_HEARD_WITHOUT_APP} To start it: ccomem start")
                        }
                        false => NOT_HEARD_WITHOUT_APP.to_owned(),
                    });
                }
            }
            Some(book)
        }
        Err(why) => {
            whole = why != NoReader::NotInstalled;
            say(match why {
                NoReader::Failed(error) => format!("Reader: {error}."),
                why => why.to_string(),
            });
            None
        }
    };
    let known = book.as_ref().map(|book| {
        let ids = book.characters.iter().map(|one| one.uid);
        ids.collect::<Vec<u64>>()
    });
    say(facts.running_line().to_owned());
    say(facts.home_assistant_line());
    if facts.others_read {
        say(overview::OTHERS_READ.to_owned());
    }
    if let Some(link) = &link {
        say(Characters::of(link, known.as_deref()).line());
    }
    let (link, last) = match (link, last) {
        (Some(link), Some(last)) => (link, last),
        // A link whose last batch cannot be told is not in order.
        (link, _) => return whole && link.is_none(),
    };
    say(match last.time {
        0 => String::from("Last batch: none yet."),
        time => format!(
            "Last batch: {}, {}.",
            ago(seconds(outside), time),
            result(&last.result)
        ),
    });
    let wait = left(&last, seconds(outside));
    if end.is_none() && wait > LONG_WAIT {
        let until = moment(seconds(outside).saturating_add(wait));
        say(format!(
            "The site asked to wait. Nothing is sent before {until}."
        ));
    }
    let Some(book) = book.filter(|_| end.is_none()) else {
        return whole;
    };
    say(
        match batch::next(&book, &link, &last, false, BODY_MOST, &sha256) {
            Ok(Some(_)) => String::from("Waiting to be sent: yes. To see it: ccomem preview"),
            Ok(None) => String::from("Waiting to be sent: nothing."),
            Err(broken) => format!("Nothing is sent: {broken}."),
        },
    );
    let ids = book.characters.iter().map(|one| one.uid);
    let waiting = ids
        .filter(|&uid| link.choice(uid) == Choice::NotAsked)
        .count();
    if waiting > 0 {
        say(waiting_text(waiting));
    }
    true
}

/// `ccomem characters`: shows what becomes of each character, asks about the
/// ones the person was not asked about, and lets them change an answer. A
/// reader that knows nobody yet is given a moment.
pub fn characters(outside: &Outside, home: &Home) -> bool {
    let say = |text: &str| outside.console.say(text);
    let Some(link) = linked(outside, home) else {
        return bring_back(outside, home);
    };
    let Some((mut reader, book)) = reader_and_book(outside) else {
        return false;
    };
    let old_skips = home.old_skips().unwrap_or_else(|error| {
        say(&format!("{error}."));
        Vec::new()
    });
    let skipped = [&link.skip[..], &old_skips].concat();
    let (book, nobody) = match looking::wait(outside, &mut *reader, book, &skipped) {
        Ok(seen) => seen,
        Err(error) => {
            say(&NoReader::Failed(error).to_string());
            return false;
        }
    };
    if let Some(why) = nobody {
        say(&why.to_string());
    }
    let mut names: Vec<(u64, String)> = book
        .characters
        .iter()
        .map(|one| (one.uid, shown(&one.name)))
        .collect();
    // The reader keeps nothing of a skipped character, so its name is not known.
    for &uid in &skipped {
        if !names.iter().any(|(known, _)| *known == uid) {
            names.push((uid, format!("the character with the id {uid}")));
        }
    }
    if names.is_empty() {
        return true;
    }
    let mut asking = Asking {
        outside,
        home,
        link,
        old_skips,
        reader: &mut *reader,
    };
    match asking.all(&names) {
        Ok(()) => true,
        Err(error) => {
            say(&format!("{error}."));
            false
        }
    }
}

/// Without a link there is nobody to send to. But the reader still keeps away what a site said to
/// skip on a link that is gone, and so the person's own Home Assistant misses it: asks about each
/// of those. `false` when nothing was asked, or nobody answers.
fn bring_back(outside: &Outside, home: &Home) -> bool {
    let say = |text: &str| outside.console.say(text);
    let old_skips = match home.old_skips() {
        Ok(ids) => ids,
        Err(error) => {
            say(&format!("{error}."));
            return false;
        }
    };
    if old_skips.is_empty() || !outside.console.attended() {
        return false;
    }
    let Some((mut reader, _)) = reader_and_book(outside) else {
        return false;
    };
    forget_typed(outside.console);
    for uid in old_skips {
        say(&format!(
            "The character with the id {uid} is kept away on this PC. A site that this PC was linked to \
             said to skip it, usually because you deleted it there."
        ));
        say("Read it again? No site gets it without a new link and your yes there. (yes/no)");
        let again = loop {
            let Heard::Line(line) = outside.console.hear(ANSWER) else {
                return false;
            };
            match line.trim().to_ascii_lowercase().as_str() {
                "yes" | "y" => break true,
                "no" | "n" | "never" | "" => break false,
                _ => say("Please type yes or no."),
            }
        };
        if !again {
            continue;
        }
        if let Err(error) = reader.unskip(uid) {
            say(&format!("Nothing was changed: {error}."));
            return false;
        }
        if let Err(error) = home.lift_old_skip(uid) {
            say(&format!("{error}."));
            return false;
        }
    }
    true
}

/// The person at the console, being asked about their characters.
struct Asking<'a> {
    outside: &'a Outside<'a>,
    home: &'a Home,
    link: Link,
    /// Skipped on a link that is gone. The reader keeps them away all the same.
    old_skips: Vec<u64>,
    reader: &'a mut dyn Reader,
}

impl Asking<'_> {
    fn say(&self, text: &str) {
        self.outside.console.say(text);
    }

    /// The next typed line. `None` when nobody answers.
    fn hear(&self) -> Option<String> {
        match self.outside.console.hear(ANSWER) {
            Heard::Line(line) => Some(line.trim().to_ascii_lowercase()),
            Heard::Nothing | Heard::Closed => None,
        }
    }

    fn all(&mut self, names: &[(u64, String)]) -> Result<(), StateError> {
        // The reader can need some seconds before this. Answers out of a file are there by then
        // too, and count.
        if self.outside.console.attended() {
            forget_typed(self.outside.console);
        }
        for (uid, name) in names {
            if self.link.choice(*uid) == Choice::NotAsked && !self.ask(*uid, name)? {
                break;
            }
        }
        loop {
            for (place, (uid, name)) in names.iter().enumerate() {
                let what = match self.link.choice(*uid) {
                    Choice::Send => "send",
                    Choice::Never => "never",
                    Choice::NotAsked => "not asked, so it is not sent",
                    Choice::Skipped => "skipped, as the site said",
                };
                self.say(&format!("{}: {name}: {what}", place + 1));
            }
            self.say("To change one, type its number. To end, press Enter.");
            let Some(line) = self.hear().filter(|line| !line.is_empty()) else {
                return Ok(());
            };
            let place = line.parse().ok().and_then(|at: usize| at.checked_sub(1));
            match place.and_then(|at| names.get(at)) {
                Some((uid, name)) => {
                    if !self.ask(*uid, name)? {
                        return Ok(());
                    }
                }
                None => self.say("There is no such number."),
            }
        }
    }

    /// Asks about one character and keeps the answer. `false` when nobody
    /// answers any more.
    fn ask(&mut self, uid: u64, name: &str) -> Result<bool, StateError> {
        let skipped_now = self.link.choice(uid) == Choice::Skipped;
        let skipped = skipped_now || self.old_skips.contains(&uid);
        if skipped {
            self.say(&format!(
                "The site said to skip {name}, usually because you deleted it there. Then the \
                 site takes it again only after you chose Take again there too."
            ));
        }
        let again = if skipped { " again" } else { "" };
        self.say(&format!(
            "Send {name} to the account {}{again}? (yes/never)",
            self.link.account
        ));
        let send = loop {
            match self.hear().as_deref() {
                Some("yes" | "y") => break true,
                Some("never" | "no" | "n") => break false,
                Some("") => return Ok(true),
                Some(_) => self.say("Please type yes or never, or press Enter to leave it."),
                None => return Ok(false),
            }
        };
        if skipped_now && !send {
            // It stays on the list of the skipped ones, which is as good as never.
            return Ok(true);
        }
        if skipped && send {
            if let Err(error) = self.reader.unskip(uid) {
                self.say(&format!("Nothing was changed: {error}."));
                return Ok(true);
            }
        }
        let change = |link: &mut Link| {
            link.choose(uid, send);
            link.clone()
        };
        match self.home.change_link(&self.link.key_id, change)? {
            Some(link) => {
                self.link = link;
                if send && self.old_skips.contains(&uid) {
                    self.old_skips.retain(|&kept| kept != uid);
                    self.home.lift_old_skip(uid)?;
                }
                Ok(true)
            }
            None => {
                self.say(NOT_LINKED);
                Ok(false)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ago, moment};

    #[test]
    fn a_moment_is_said_as_a_date() {
        for (seconds, text) in [
            (0, "1970-01-01 00:00 UTC"),
            (951_782_399, "2000-02-28 23:59 UTC"),
            (951_782_400, "2000-02-29 00:00 UTC"),
            (951_868_800, "2000-03-01 00:00 UTC"),
            (1_735_689_599, "2024-12-31 23:59 UTC"),
            (1_798_700_000, "2026-12-31 06:53 UTC"),
            (4_107_542_400, "2100-03-01 00:00 UTC"),
        ] {
            assert_eq!(moment(seconds), text);
        }
        // The largest number that is ever kept is no trouble either.
        assert!(moment(crate::proto::MAX_WHOLE).ends_with(" UTC"));
    }

    #[test]
    fn a_time_is_said_in_words() {
        for (gone, text) in [
            (0, "just now"),
            (119, "just now"),
            (120, "2 minutes ago"),
            (7199, "119 minutes ago"),
            (7200, "2 hours ago"),
            (172_800, "2 days ago"),
        ] {
            assert_eq!(ago(1_000_000, 1_000_000 - gone), text);
        }
        assert_eq!(ago(5, 9), "just now");
    }
}
