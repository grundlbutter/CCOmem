//! Sending batches, and what each answer of the door makes the program do
//! (PROTOCOL 5 and 6).
//!
//! An answer is not signed, so it is not trusted: the worst that a false one
//! can do is to make the program send less. Nothing in an answer reaches the
//! request's number, the key, the choices of the person or the address that
//! is talked to.

use crate::batch::{self, Batch, Broken, BODY_MOST};
use crate::door::{DoorError, SignedDoor};
use crate::kept::{Hashes, Last};
use crate::outside::Outside;
use crate::proto::{self, Refusal, Standing};
use crate::reader::Book;
use crate::shown::{Came, Upload};
use crate::state::{Home, Link, StateError, Trouble};
use crate::web::{Step, WebError};
use ccomem_win_user::sha256;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::time::Duration;

/// The least time between two batches, in seconds.
const INTERVAL_LEAST: u64 = 60;

/// How long the door is left alone after each failure in a row, in minutes.
const LATER: [u64; 5] = [1, 2, 4, 8, 15];

/// A batch is not made smaller than this when the door calls it too large.
/// Every single section fits into it.
const PART_LEAST: usize = 64 * 1024;

/// Why no more batches are sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The service does not take this PC's key any more.
    Unlinked,
    /// The link was never confirmed.
    NotConfirmed,
    /// The service refused two fresh numbers in a row.
    OutOfStep,
    /// The service wants a newer version of the program.
    TooOld,
    /// The person's yes to the notice is not there any more.
    NotAgreed,
    /// The link was ended or made anew on this PC while the program ran.
    LinkGone,
    /// Home Assistant was switched off, and there is no site to send to.
    NobodyLeft,
}

impl End {
    /// What ended the sending for good before, as far as it still holds: a
    /// new link has a key of its own, and a newer program may do.
    pub fn kept(last: &Last) -> Option<End> {
        match last.result.as_str() {
            "unlinked" | "signature" | "unknown-key" => Some(End::Unlinked),
            "not-confirmed" => Some(End::NotConfirmed),
            "number" => Some(End::OutOfStep),
            _ => {
                let min = Some(&last.program_min).filter(|min| !min.is_empty());
                min.filter(|min| proto::version_below(crate::version(), min))
                    .map(|_| End::TooOld)
            }
        }
    }

    /// Whether the site itself said that this PC is not linked, so that there
    /// is nothing left there to unlink.
    pub(crate) fn said_by_site(self) -> bool {
        matches!(self, End::Unlinked | End::NotConfirmed)
    }
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            End::Unlinked => {
                "The site says that this PC is no longer linked. Nothing more is sent. \
                 To link it again: ccomem link"
            }
            End::NotConfirmed => {
                "The site says that this link was never finished. Nothing more is sent. \
                 To make it again: ccomem link"
            }
            End::OutOfStep => {
                "This link is out of step with the site and must be made again: \
                 ccomem unlink, then ccomem link."
            }
            End::TooOld => {
                "The site does not take data from this version of the program any more. \
                 Nothing more is sent. Get a newer version."
            }
            End::NotAgreed => {
                "You do not agree to the notice any more. Nothing more is sent. \
                 To read it again: ccomem consent"
            }
            End::LinkGone => "The link of this PC was changed. This program run ends.",
            End::NobodyLeft => {
                "Home Assistant was switched off, and nothing goes to a site. \
                 This program run ends."
            }
        })
    }
}

/// Sends the batches of one key.
pub struct Sender<'a> {
    outside: &'a Outside<'a>,
    home: &'a Home,
    signed: SignedDoor<'a>,
    /// Whether the batch that goes once after the start is still to be sent.
    first: bool,
    /// The time of the last batch that is known here, in Unix seconds.
    seen: u64,
    /// What `last.json` should hold, while that file cannot be written.
    unsaved: Option<Last>,
    /// The moment, on the running clock, before which nothing is sent.
    due: Duration,
    /// How many tries in a row found no answer to use.
    failures: usize,
    /// The most bytes of a batch.
    most: usize,
    /// What went wrong last, so that it is said once and not every minute.
    trouble: String,
    /// The notices that were shown.
    told: Vec<&'static str>,
    /// What is known of the sending, for the window. `None` before the first try.
    known: Option<Known>,
}

/// What a [`Sender`] knows, for the window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Known {
    pub upload: Upload,
    pub newest: Option<String>,
    /// The serial of the newest data of the game's versions, as the site named it.
    pub serial: u64,
    /// A file that could not be used at the last try.
    pub trouble: Option<StateError>,
}

impl Known {
    /// The same, as far as it is kept.
    pub(crate) fn of(last: &Last) -> Known {
        Known {
            upload: upload(last),
            newest: newest(last).filter(|newest| !newest.is_empty()),
            serial: last.builds_serial,
            trouble: None,
        }
    }
}

/// The last upload, as far as it is kept. When the next one may go is not in it.
pub(crate) fn upload(last: &Last) -> Upload {
    let some = |time: u64| Some(time).filter(|&time| time > 0);
    // Version 0.1 kept no time of the last good one.
    let of_0_1 = || {
        last.sent_at
            .values()
            .copied()
            .max()
            .filter(|&time| time > 0)
    };
    let good = last.result == "accepted";
    let taken = some(last.taken_at)
        .or(some(last.time).filter(|_| good))
        .or_else(of_0_1);
    let taken_before = taken.is_some() || !last.accepted.is_empty();
    let came = match last.result.as_str() {
        _ if End::kept(last).is_some() => Came::Ended,
        "accepted" => Came::Taken,
        "no-answer" => Came::NoAnswer {
            not_secure: last.not_secure,
        },
        "not-understood" => Came::NotUnderstood,
        "slow-down" | "try-later" | "not-seen" => Came::Wait,
        "bad-request" | "too-large" => Came::NotUsable,
        "time" | "clock" => Came::Clock,
        // Nothing was sent, or it was held back, so the one before still counts.
        _ if taken_before => Came::Taken,
        _ => Came::NoneYet,
    };
    Upload {
        time: some(last.time),
        came,
        characters: usize::try_from(last.characters).unwrap_or(usize::MAX),
        next: None,
        taken_before,
        taken,
        later: None,
    }
}

/// The newest version of this program when it is newer than this one, as the site named it. It
/// is empty when that is no text to show.
fn newest(last: &Last) -> Option<String> {
    let latest = last.program_latest.as_str();
    if latest.is_empty() || !proto::version_below(crate::version(), latest) {
        return None;
    }
    let plain = |byte: u8| byte.is_ascii_digit() || byte == b'.';
    let fits = latest.len() <= 20 && latest.bytes().all(plain);
    Some(if fits {
        latest.to_owned()
    } else {
        String::new()
    })
}

impl<'a> Sender<'a> {
    pub fn new(outside: &'a Outside<'a>, home: &'a Home, signed: SignedDoor<'a>) -> Sender<'a> {
        Sender {
            outside,
            home,
            signed,
            first: true,
            seen: 0,
            unsaved: None,
            due: Duration::ZERO,
            failures: 0,
            most: BODY_MOST,
            trouble: String::new(),
            told: Vec::new(),
            known: None,
        }
    }

    /// What is known of the sending, for the window. `None` before the first try.
    pub(crate) fn known(&self) -> Option<&Known> {
        self.known.as_ref()
    }

    fn knows(&mut self) -> &mut Known {
        self.known.get_or_insert_default()
    }

    fn say(&self, text: &str) {
        self.outside.console.say(text);
    }

    fn note(&self, event: &'static str, detail: &'static str, number: u64) {
        self.home.note(seconds(self.outside), event, detail, number);
    }

    /// Says what is wrong, unless it was the last thing that was said to be
    /// wrong. Whether it was new.
    fn wrong(&mut self, text: String) -> bool {
        if self.trouble == text {
            return false;
        }
        self.say(&text);
        self.trouble = text;
        true
    }

    /// Shows a notice once in the program's run.
    fn tell(&mut self, which: &'static str, text: &str) {
        if !self.told.contains(&which) {
            self.told.push(which);
            self.say(text);
        }
    }

    /// Sends the next batch when there is one and its time has come. Gives
    /// the characters that the service says to skip from now on.
    pub fn send(&mut self, book: &Book) -> Result<Vec<u64>, End> {
        if self.outside.clock.running() < self.due {
            return Ok(Vec::new());
        }
        let key_id = self.signed.key_id().to_owned();
        let kept = self.unsaved.clone();
        let mut last = match kept.map_or_else(|| self.home.last(&key_id), Ok) {
            Ok(last) => last,
            Err(error) => {
                self.knows().trouble = Some(error);
                if self.wrong(format!("Nothing is sent: {error}.")) {
                    let code = error.code.unsigned_abs().into();
                    self.note("file-trouble", error.name, code);
                }
                return Ok(Vec::new());
            }
        };
        self.know(&last);
        if let Some(end) = End::kept(&last) {
            return Err(end);
        }
        if last.time != self.seen {
            // The program was started again, or another one sent this batch.
            self.seen = last.time;
            self.hold_back(left(&last, seconds(self.outside)));
            if self.outside.clock.running() < self.due {
                return Ok(Vec::new());
            }
        }
        if !last.skip.is_empty() && !self.skip_now(&mut last)? {
            return Ok(Vec::new());
        }
        self.notices(&last, book.serial);
        let link = match self.home.link() {
            Ok(link) => link.filter(|link| link.key_id == key_id),
            Err(error) => {
                self.kept_trouble(error);
                return Ok(Vec::new());
            }
        };
        let link = link.ok_or(End::LinkGone)?;
        let (first, most) = (self.first, self.most);
        let next = |link: &Link, last: &Last| batch::next(book, link, last, first, most, &sha256);
        let batch = match next(&link, &last) {
            Ok(Some(batch)) => batch,
            Ok(None) => return Ok(Vec::new()),
            Err(broken) => {
                self.not_sent(broken);
                return Ok(Vec::new());
            }
        };
        let (gone, withdrawn) = (Cell::new(false), Cell::new(false));
        let (numbers, size, made) = (Cell::new(0), Cell::new(0), RefCell::new(batch));
        let mut prepare = |ahead: i64, clock_ms: u64| {
            // Each try is made from what the person allows at that moment:
            // the door may have taken its time over the try before.
            let take = |link: &mut Link| {
                let batch = next(link, &last).ok().flatten()?;
                link.number = proto::next_number(link.number, clock_ms);
                Some((link.number, batch))
            };
            let none = StateError {
                name: "link.json",
                trouble: Trouble::Read,
                code: 0,
            };
            let Some(taken) = self.home.change_link(&key_id, take)? else {
                gone.set(true);
                return Err(none);
            };
            let Some((number, batch)) = taken else {
                withdrawn.set(true);
                return Err(none);
            };
            let body = batch.body((clock_ms / 1000).saturating_add_signed(ahead));
            made.replace(batch);
            self.home.keep_sent(number, &body)?;
            numbers.set(number);
            size.set(body.len());
            Ok((number, body))
        };
        let answer = self.signed.post_made("/v1/batch", &mut prepare);
        if gone.get() {
            return Err(End::LinkGone);
        }
        if matches!(answer, Err(DoorError::Web(error)) if never_left(error)) {
            self.home.forget_sent(numbers.get());
        }
        self.home.prune_sent();
        let batch = made.into_inner();
        if withdrawn.get() && numbers.get() == 0 {
            return Ok(Vec::new());
        }
        last.time = seconds(self.outside);
        last.characters = batch.characters() as u64;
        last.not_secure = matches!(
            answer,
            Err(DoorError::Web(WebError::Failed {
                step: Step::Secure,
                ..
            }))
        );
        self.seen = last.time;
        let done = match answer {
            Ok((200, body)) => match proto::standing(&body) {
                Ok(mut standing) => {
                    // The reader deletes what it is told to skip, so a site has
                    // a say only over the characters that it was just sent.
                    let sent = |uid: &u64| batch.sections.contains_key(uid);
                    standing.skip.retain(sent);
                    self.accepted(&batch, &mut last, size.get(), &standing)
                }
                Err(_) => self.not_understood(&mut last),
            },
            Ok((status, body)) => match proto::refusal(status, &body) {
                Ok(refusal) => self.refused(refusal, &batch, &mut last, size.get()),
                Err(_) => self.not_understood(&mut last),
            },
            Err(_) if withdrawn.get() => {
                last.result = String::from("withdrawn");
                self.wait(&mut last, 0);
                Ok(Vec::new())
            }
            Err(DoorError::Web(WebError::Stopped)) => {
                last.result = String::from("no-answer");
                self.wait(&mut last, 0);
                Ok(Vec::new())
            }
            Err(error) => {
                let code = match error {
                    DoorError::Web(WebError::Failed { code, .. }) => u64::from(code),
                    _ => 0,
                };
                last.result = String::from("no-answer");
                self.later(&mut last);
                if self.wrong(format!(
                    "Nothing could be sent: {error}. It is tried again."
                )) {
                    self.note("not-sent", "no-answer", code);
                }
                Ok(Vec::new())
            }
        };
        self.keep(&last);
        done
    }

    /// Keeps what came of a batch. While the file cannot be written, this
    /// run remembers it.
    fn keep(&mut self, last: &Last) {
        self.unsaved = None;
        self.know(last);
        if let Err(error) = self.home.save_last(last) {
            self.unsaved = Some(last.clone());
            self.kept_trouble(error);
        }
    }

    /// Puts the characters to skip into `link.json`, which could not be
    /// written when the door named them. Nothing is sent before that is done.
    fn skip_now(&mut self, last: &mut Last) -> Result<bool, End> {
        let remember = |link: &mut Link| link.remember_skip(&last.skip);
        match self.home.change_link(self.signed.key_id(), remember) {
            Ok(Some(())) => {
                last.skip.clear();
                self.keep(last);
                Ok(true)
            }
            Ok(None) => Err(End::LinkGone),
            Err(error) => {
                self.unsaved = Some(last.clone());
                self.kept_trouble(error);
                Ok(false)
            }
        }
    }

    /// Tells the person of a newer version, once each.
    fn notices(&mut self, last: &Last, serial: u64) {
        if let Some(latest) = newest(last) {
            let which = if latest.is_empty() {
                latest
            } else {
                format!(": {latest}")
            };
            let text = format!("There is a newer version of this program{which}.");
            self.tell("latest", &text);
        }
        if last.builds_serial > serial {
            self.tell(
                "builds",
                "A newer version of this program is needed for the newest build of the game.",
            );
        }
    }

    /// Keeps for the window what is known now.
    fn know(&mut self, last: &Last) {
        let next = self.knows().upload.next;
        *self.knows() = Known::of(last);
        self.knows().upload.next = next;
    }

    fn kept_trouble(&mut self, error: StateError) {
        self.knows().trouble = Some(error);
        if self.wrong(format!("{error}.")) {
            self.note("file-trouble", error.name, error.code.unsigned_abs().into());
        }
    }

    fn not_sent(&mut self, broken: Broken) {
        self.knows().upload.came = Came::NotFit;
        if self.wrong(format!("Nothing is sent: {broken}.")) {
            self.note("book-not-sent", broken.word(), 0);
        }
    }

    /// Lets nothing be sent for this many seconds from now.
    fn hold_back(&mut self, wait: u64) {
        let now = self.outside.clock.running();
        self.due = now.saturating_add(Duration::from_secs(wait));
        let next = seconds(self.outside).saturating_add(wait);
        self.knows().upload.next = Some(next);
    }

    /// Lets nothing be sent for this many seconds, and never for less than
    /// the time between two batches.
    fn wait(&mut self, last: &mut Last, least: u64) {
        last.wait = least.max(last.interval).max(INTERVAL_LEAST);
        self.hold_back(last.wait);
    }

    /// Waits longer after each failure in a row.
    fn later(&mut self, last: &mut Last) {
        let minutes = LATER[self.failures.min(LATER.len() - 1)];
        self.failures += 1;
        self.wait(last, minutes * 60);
    }

    fn not_understood(&mut self, last: &mut Last) -> Result<Vec<u64>, End> {
        last.result = String::from("not-understood");
        self.later(last);
        let text = "The site gave an answer that this program does not understand. \
                    It is tried again.";
        if self.wrong(text.to_owned()) {
            self.note("not-sent", "not-understood", 0);
        }
        Ok(Vec::new())
    }

    /// The door has the batch. Now its standing instructions count.
    fn accepted(
        &mut self,
        batch: &Batch,
        last: &mut Last,
        size: usize,
        standing: &Standing,
    ) -> Result<Vec<u64>, End> {
        self.first = false;
        self.failures = 0;
        self.trouble.clear();
        last.told(standing);
        self.wait(last, 0);
        last.result = String::from("accepted");
        last.taken_at = last.time;
        merge(&mut last.accepted, &batch.sections);
        let sent = batch.sections.keys().map(|&uid| (uid, last.time));
        last.sent_at.extend(sent);
        for uid in &standing.skip {
            last.accepted.remove(uid);
            last.sent_at.remove(uid);
        }
        let key_id = self.signed.key_id().to_owned();
        let fresh = match self.home.link() {
            Ok(Some(link)) => link.resend != standing.resend,
            _ => false,
        };
        if fresh {
            // The door asks for everything again, so it counts as having nothing.
            last.accepted.clear();
            self.keep(last);
        }
        let changed = self.home.change_link(&key_id, |link| {
            link.remember_skip(&standing.skip);
            link.resend.clone_from(&standing.resend);
        });
        match changed {
            Ok(Some(())) => {}
            Ok(None) => return Err(End::LinkGone),
            Err(error) => {
                last.skip.clone_from(&standing.skip);
                self.kept_trouble(error);
            }
        }
        self.say(&format!(
            "Sent: {size} bytes, characters in it: {}.",
            batch.characters()
        ));
        self.note("sent", "", size as u64);
        if !standing.skip.is_empty() {
            let count = standing.skip.len();
            self.say(&format!(
                "Characters that the site says to skip: {count}. They are not sent any more. \
                 To see them: ccomem characters"
            ));
            self.note("skip", "", count as u64);
        }
        if !standing.linked {
            last.result = String::from("unlinked");
            self.note("ended", "unlinked", 0);
            return Err(End::Unlinked);
        }
        if let Some(end) = End::kept(last) {
            self.note("ended", "too-old", 0);
            return Err(end);
        }
        self.notices(last, batch.serial());
        Ok(standing.skip.clone())
    }

    /// The door refused the batch.
    fn refused(
        &mut self,
        refusal: Refusal,
        batch: &Batch,
        last: &mut Last,
        size: usize,
    ) -> Result<Vec<u64>, End> {
        last.result = refusal.word().to_owned();
        self.wait(last, 0);
        let (detail, number, end, text) = match refusal {
            Refusal::BadRequest { field } => {
                self.not_again(batch, last);
                let text =
                    format!("The site could not take a batch (\"{field}\"). It is not sent again.");
                (field, 0, None, text)
            }
            Refusal::TooLarge if size > PART_LEAST => {
                self.most = (size / 2).max(PART_LEAST);
                let text = "The site calls the batch too large. It is sent in parts.";
                ("", size as u64, None, text.to_owned())
            }
            Refusal::TooLarge => {
                self.not_again(batch, last);
                let text = "The site calls even a small batch too large. It is not sent again.";
                ("", size as u64, None, text.to_owned())
            }
            Refusal::Time => {
                let text = "This PC's clock is ahead. The site takes nothing with a time that \
                            is still to come. Set the clock right.";
                ("", 0, None, text.to_owned())
            }
            Refusal::Clock { .. } => {
                let text = "The clock of this PC and the clock of the site do not agree. \
                            It is tried again.";
                ("", 0, None, text.to_owned())
            }
            Refusal::SlowDown { retry_after } => {
                self.wait(last, retry_after);
                let text = "The site wants fewer batches. The next one waits.";
                ("", retry_after, None, text.to_owned())
            }
            Refusal::TryLater | Refusal::NotSeen => {
                self.later(last);
                let text = "The site cannot take anything now. It is tried again.";
                ("", 0, None, text.to_owned())
            }
            Refusal::Signature | Refusal::UnknownKey => ("", 0, Some(End::Unlinked), String::new()),
            Refusal::NotConfirmed => ("", 0, Some(End::NotConfirmed), String::new()),
            Refusal::Number => ("", 0, Some(End::OutOfStep), String::new()),
        };
        // An end is said by the one who hears of it.
        if let Some(end) = end {
            self.note(refusal.word(), detail, number);
            return Err(end);
        }
        if self.wrong(text) {
            self.note(refusal.word(), detail, number);
        }
        Ok(Vec::new())
    }

    /// What is in this batch is not sent again as it is.
    fn not_again(&mut self, batch: &Batch, last: &mut Last) {
        self.first = false;
        merge(&mut last.refused, &batch.sections);
    }
}

/// How many seconds of the wait after the last batch are left. When the clock
/// was set back since, nobody knows how many went by, and all of them count.
pub(crate) fn left(last: &Last, now: u64) -> u64 {
    last.wait.saturating_sub(now.saturating_sub(last.time))
}

/// This PC's clock in Unix seconds.
pub(crate) fn seconds(outside: &Outside) -> u64 {
    (outside.clock.unix_ms() / 1000).min(proto::MAX_WHOLE)
}

/// Whether a request that failed like this never got to the door.
fn never_left(error: WebError) -> bool {
    match error {
        WebError::NotSent => true,
        WebError::Failed { step, .. } => matches!(
            step,
            Step::Prepare | Step::Resolve | Step::Connect | Step::Secure
        ),
        WebError::TooLarge | WebError::Stopped => false,
    }
}

fn merge(into: &mut Hashes, new: &Hashes) {
    for (uid, of) in new {
        into.entry(*uid).or_default().extend(of.clone());
    }
}
