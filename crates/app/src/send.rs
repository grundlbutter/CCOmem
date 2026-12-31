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
use crate::state::{Home, StateError, Trouble};
use crate::web::{Step, WebError};
use ccomem_win_user::sha256;
use std::cell::Cell;
use std::fmt;
use std::time::Duration;

/// The least time between two batches, in seconds.
const INTERVAL_LEAST: u64 = 60;

/// How long the door is left alone after each failure in a row, in minutes.
const LATER: [u64; 5] = [1, 2, 4, 8, 15];

/// A batch is not made smaller than this when the door calls it too large.
/// Every single section fits into it.
const PART_LEAST: usize = 64 * 1024;

/// The longest that a wait goes on after the program was started anew.
const WAIT_KEPT: u64 = 60 * 60;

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
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            End::Unlinked => {
                "The site says that this PC is no longer linked. Nothing more is sent. \
                 To link it again: ccomem unlink, then ccomem link."
            }
            End::NotConfirmed => {
                "The site says that this link was never finished. Nothing more is sent. \
                 To make it again: ccomem unlink, then ccomem link."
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
    /// Seconds between batches, as the last answer said.
    interval: u64,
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
}

impl<'a> Sender<'a> {
    pub fn new(outside: &'a Outside<'a>, home: &'a Home, signed: SignedDoor<'a>) -> Sender<'a> {
        let last = home.last(signed.key_id());
        // A program that is started again soon waits for the rest of the time.
        let gone = seconds(outside).checked_sub(last.time);
        let left = last
            .wait
            .min(WAIT_KEPT)
            .saturating_sub(gone.unwrap_or(WAIT_KEPT));
        Sender {
            outside,
            home,
            signed,
            first: true,
            interval: INTERVAL_LEAST,
            due: outside
                .clock
                .running()
                .saturating_add(Duration::from_secs(left)),
            failures: 0,
            most: BODY_MOST,
            trouble: String::new(),
            told: Vec::new(),
        }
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
        let link = match self.home.link() {
            Ok(link) => link.filter(|link| link.key_id == key_id),
            Err(error) => {
                self.kept_trouble(error);
                return Ok(Vec::new());
            }
        };
        let link = link.ok_or(End::LinkGone)?;
        let mut last = self.home.last(&key_id);
        let next = batch::next(book, &link, &last, self.first, self.most, &sha256);
        let batch = match next {
            Ok(Some(batch)) => batch,
            Ok(None) => return Ok(Vec::new()),
            Err(broken) => {
                self.not_sent(broken);
                return Ok(Vec::new());
            }
        };
        let (gone, numbers, size) = (Cell::new(false), Cell::new(0), Cell::new(0));
        let mut prepare = |ahead: i64, clock_ms: u64| {
            let body = batch.body((clock_ms / 1000).saturating_add_signed(ahead));
            let take = |link: &mut crate::state::Link| {
                link.number = proto::next_number(link.number, clock_ms);
                link.number
            };
            let Some(number) = self.home.change_link(&key_id, take)? else {
                gone.set(true);
                return Err(StateError {
                    name: "link.json",
                    trouble: Trouble::Read,
                    code: 0,
                });
            };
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
        last.time = seconds(self.outside);
        let done = match answer {
            Ok((200, body)) => match proto::standing(&body) {
                Ok(standing) => self.accepted(&batch, &mut last, size.get(), &standing),
                Err(_) => self.not_understood(&mut last),
            },
            Ok((status, body)) => match proto::refusal(status, &body) {
                Ok(refusal) => self.refused(refusal, &batch, &mut last, size.get()),
                Err(_) => self.not_understood(&mut last),
            },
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
        if let Err(error) = self.home.save_last(&last) {
            self.kept_trouble(error);
        }
        done
    }

    fn kept_trouble(&mut self, error: StateError) {
        if self.wrong(format!("{error}.")) {
            self.note("file-trouble", error.name, error.code.unsigned_abs().into());
        }
    }

    fn not_sent(&mut self, broken: Broken) {
        if self.wrong(format!("Nothing is sent: {broken}.")) {
            self.note("book-not-sent", broken.word(), 0);
        }
    }

    /// Lets nothing be sent for this many seconds, and never for less than
    /// the time between two batches.
    fn wait(&mut self, last: &mut Last, least: u64) {
        last.wait = least.max(self.interval);
        self.due = self
            .outside
            .clock
            .running()
            .saturating_add(Duration::from_secs(last.wait));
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
        self.interval = standing.interval.max(INTERVAL_LEAST);
        self.wait(last, 0);
        last.result = String::from("accepted");
        merge(&mut last.accepted, &batch.sections);
        for uid in &standing.skip {
            last.accepted.remove(uid);
        }
        let key_id = self.signed.key_id().to_owned();
        let fresh = match self.home.link() {
            Ok(Some(link)) => link.resend != standing.resend,
            _ => false,
        };
        if fresh {
            // The door asks for everything again, so it counts as having nothing.
            last.accepted.clear();
            if let Err(error) = self.home.save_last(last) {
                self.kept_trouble(error);
            }
        }
        let changed = self.home.change_link(&key_id, |link| {
            link.remember_skip(&standing.skip);
            link.resend.clone_from(&standing.resend);
        });
        match changed {
            Ok(Some(())) => {}
            Ok(None) => return Err(End::LinkGone),
            Err(error) => self.kept_trouble(error),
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
            self.note("ended", "unlinked", 0);
            return Err(End::Unlinked);
        }
        if proto::version_below(crate::version(), &standing.program_min) {
            self.note("ended", "too-old", 0);
            return Err(End::TooOld);
        }
        if proto::version_below(crate::version(), &standing.program_latest) {
            let latest = Some(&standing.program_latest).filter(|latest| latest.len() <= 20);
            let which = latest.map_or(String::new(), |latest| format!(": {latest}"));
            let text = format!("There is a newer version of this program{which}.");
            self.tell("latest", &text);
        }
        if standing.builds_serial > batch.serial() {
            self.tell(
                "builds",
                "A newer version of this program is needed for the newest build of the game.",
            );
        }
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
        WebError::TooLarge => false,
    }
}

fn merge(into: &mut Hashes, new: &Hashes) {
    for (uid, of) in new {
        into.entry(*uid).or_default().extend(of.clone());
    }
}
