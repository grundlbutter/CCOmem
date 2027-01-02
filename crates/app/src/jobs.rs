//! What a person asks the program for in its window, done on threads of its own. The window asks
//! with [`Jobs::ask`] and never waits.
//!
//! - A link that is being made has a thread for itself.
//! - Answers that only change a file, and every wish to stop, are done by one thread in their
//!   order, so they never wait for the reader, a site or another job.
//! - One thread tells a site that this PC is unlinked. By then nothing is sent any more.
//! - Setup has a thread of its own each time: the person may leave its question open as long as
//!   they like, and the rest goes on.
//! - Everything else is done by one worker, one job at a time.
//!
//! Each thread makes its own [`Outside`] and connects to the reader only while a job needs it.
//! Before the person agreed to the notice, neither the reader nor any web can be reached from
//! any of them.

mod around;
mod files;
mod linking;
mod worker;

pub use around::{Around, Loops};

use crate::ensure::NoReader;
use crate::gate::{self, Shut};
use crate::link::{Cut, NotLinked, Unlinked};
use crate::outside::{Outside, Stop};
use crate::program::Start;
use crate::programs::Setup;
use crate::show::NoPreview;
use crate::state::{Home, StateError};
use crate::supervisor::Supervisor;
use around::Here;
use ccomem_ha::{OffOutcome, SetupOutcome, TestOutcome};
use ccomem_notice::Answer;
use ccomem_win_ui::Wake;
use ccomem_win_user::{Error, SetupStep};
use linking::Try;
use std::collections::HashMap;
use std::fmt;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Something that a person typed and that nobody else is to read. It prints as `<secret>`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(typed: String) -> Secret {
        Secret(typed)
    }

    /// What was typed. It goes to the one place that uses it: into no text, no log and no error.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<secret>")
    }
}

/// What can be asked for. An answer about a link or a character brings along which one was on
/// the screen, and one that belongs to another link changes nothing.
///
/// A wish to stop never waits for another job: [`Job::CancelLink`], [`Job::Unlink`],
/// [`Job::HomeAssistantOff`], [`Job::Choose`] with a no, and [`Job::SendNew`] and [`Job::Share`]
/// switched off.
#[derive(Clone, PartialEq, Eq)]
pub enum Job {
    /// Keep the answer to the notice, which named this host: see
    /// [`Shown::site`](crate::shown::Shown::site).
    Agree {
        site: String,
        answer: Answer,
    },
    /// Link this PC, which the site is to call by this name. An ended link is cleared first.
    Link {
        label: String,
    },
    /// Open the page of this link in the browser again.
    OpenAgain,
    /// The code of 16 letters and digits that the page shows.
    TypedCode(Secret),
    /// The answer to the last question of this try: see [`Linking::Question`].
    SaysYes {
        attempt: u64,
        yes: bool,
    },
    /// Give this try up and take back what came of it.
    CancelLink,
    /// Unlink this PC.
    Unlink {
        key_id: String,
    },
    /// Send this character from now on, or never.
    Choose {
        key_id: String,
        uid: u64,
        send: bool,
    },
    /// Whether characters that are first seen from now on are sent without a question.
    SendNew {
        key_id: String,
        on: bool,
    },
    /// What would be sent: of this character alone, or of all that are allowed.
    Preview(Option<u64>),
    /// What was sent last.
    LastSent,
    /// Set Home Assistant up. Also the address may hold the key, so neither is ever shown.
    Connect {
        address: Secret,
        key: Secret,
    },
    /// Send the test message to the Home Assistant that is set up.
    TestMessage,
    HomeAssistantOff,
    /// The choice about Known Players. It can only change an answer that stands.
    Share(bool),
    /// Whether the person is told of a new character.
    TellOfNew(bool),
    /// The person was told that the program goes on when its window is closed.
    ToldOfClosing,
    /// Whether the program starts when the person signs in.
    SignIn(bool),
    /// Start the game reader. Where Windows asks for permission, it is this person who is asked.
    StartReader,
    /// Have setup put back what is missing.
    Repair,
    /// Have setup remove the program.
    Remove,
    /// Have setup let other programs of this PC read the game, or end that. Setup asks the
    /// person first, and says in a window of its own what came of it.
    OthersRead(bool),
    /// Make the text of a report.
    Report,
    /// Open something outside of the program.
    Open(Place),
}

/// What can be opened outside of the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The person's characters on the site.
    MyData,
    /// The page of the site where what it has can be deleted.
    Options,
    /// The page of the site that says how to link a PC, and where the program is to be had.
    HowToLink,
    /// How to add the integration to Home Assistant. This version knows no such page, so the
    /// answer is [`Done::NoPage`].
    HomeAssistantHelp,
    /// Windows' own page for the time.
    TimeSettings,
}

/// What came of a short job.
#[derive(Clone, PartialEq, Eq)]
pub enum Done {
    /// It is done, and there is nothing to say of it.
    Kept,
    /// The answer belongs to a link that is not there any more. Nothing was changed.
    OtherLink,
    /// The notice named another site than the one that is in use now. Nothing was kept.
    OtherSite,
    /// The person did not agree to the notice, so nothing was asked, sent or changed.
    NotAgreed,
    /// A yes to this character, which the reader keeps away, could not be kept: the reader
    /// could not be told to read it again.
    StaysAway {
        uid: u64,
        why: NoReader,
    },
    /// There is no such page.
    NoPage,
    /// A file could not be used.
    File(StateError),
    /// This PC was unlinked.
    Unlinked(Unlinked),
    /// A link that stood no more was ended, so that a new one can take its place.
    OldLinkOff(Unlinked),
    /// What would be sent: the exact bytes, or nothing.
    Preview {
        uid: Option<u64>,
        body: Option<Vec<u8>>,
    },
    NoPreview(NoPreview),
    /// What was sent last: the exact bytes, or nothing yet.
    LastSent(Option<Vec<u8>>),
    Connected(SetupOutcome),
    Tested(TestOutcome),
    HomeAssistantOff(OffOutcome),
    /// The game reader answers, or why not.
    Reader(Result<(), NoReader>),
    Setup(Setup),
    /// What setup ended with that was to let other programs read the game, or to end that.
    OthersRead(Setup),
    /// A report: no names, no addresses, no ids and no keys.
    Report(String),
    /// Windows refused something.
    Windows(Error),
}

/// How far a link that is being made has come.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum Linking {
    /// None is being made.
    #[default]
    No,
    /// The site is asked, and the browser opens.
    Opening,
    /// The person is at the page in their browser.
    Waiting {
        /// The code that the page shows too.
        code: String,
        /// How much time is left.
        left: Duration,
        /// Where uploads will go.
        goes_to: String,
        /// The address of the page, where no browser could be opened. It is for the screen alone.
        address: Option<Secret>,
        /// Whether nothing came back for a minute, so that the page's code may be typed.
        may_type: bool,
        /// What was typed last was no code.
        wrong: bool,
    },
    /// The last question: whether this PC may send to this account.
    Question {
        /// The number of this try. The answer brings it along.
        attempt: u64,
        account: String,
        site: String,
    },
    /// The person said yes. This cannot be cancelled any more.
    Finishing {
        /// Whether the site still waits for the browser to come back.
        waits_for_browser: bool,
    },
    /// What came of it so far is taken back.
    Cancelling,
    /// It is over. This stays until the next try.
    Ended {
        came: Result<(), NotLinked>,
        /// Whether nothing of it can be left at the site. `false` when something had to be taken
        /// back there and the site did not answer: then it may still list this PC.
        site_knows: bool,
    },
}

// What can be printed of these three is which one it is, and why something failed. Names, ids,
// accounts, codes and addresses are for the screen alone.

impl fmt::Debug for Job {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Job::Agree { .. } => "Agree",
            Job::Link { .. } => "Link",
            Job::OpenAgain => "OpenAgain",
            Job::TypedCode(_) => "TypedCode",
            Job::SaysYes { .. } => "SaysYes",
            Job::CancelLink => "CancelLink",
            Job::Unlink { .. } => "Unlink",
            Job::Choose { .. } => "Choose",
            Job::SendNew { .. } => "SendNew",
            Job::Preview(_) => "Preview",
            Job::LastSent => "LastSent",
            Job::Connect { .. } => "Connect",
            Job::TestMessage => "TestMessage",
            Job::HomeAssistantOff => "HomeAssistantOff",
            Job::Share(_) => "Share",
            Job::TellOfNew(_) => "TellOfNew",
            Job::ToldOfClosing => "ToldOfClosing",
            Job::SignIn(_) => "SignIn",
            Job::StartReader => "StartReader",
            Job::Repair => "Repair",
            Job::Remove => "Remove",
            Job::OthersRead(_) => "OthersRead",
            Job::Report => "Report",
            Job::Open(_) => "Open",
        })
    }
}

impl fmt::Debug for Done {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut with = |name: &str, what: &dyn fmt::Debug| f.debug_tuple(name).field(what).finish();
        match self {
            Done::Kept => f.write_str("Kept"),
            Done::OtherLink => f.write_str("OtherLink"),
            Done::OtherSite => f.write_str("OtherSite"),
            Done::NotAgreed => f.write_str("NotAgreed"),
            Done::NoPage => f.write_str("NoPage"),
            Done::StaysAway { why, .. } => with("StaysAway", why),
            Done::File(error) => with("File", error),
            Done::Unlinked(came) => with("Unlinked", came),
            Done::OldLinkOff(came) => with("OldLinkOff", came),
            Done::Preview { body, .. } => with("Preview", &body.is_some()),
            Done::NoPreview(why) => with("NoPreview", why),
            Done::LastSent(body) => with("LastSent", &body.is_some()),
            Done::Connected(came) => with("Connected", came),
            Done::Tested(came) => with("Tested", came),
            Done::HomeAssistantOff(came) => with("HomeAssistantOff", came),
            Done::Reader(came) => with("Reader", came),
            Done::Setup(came) => with("Setup", came),
            Done::OthersRead(came) => with("OthersRead", came),
            Done::Report(_) => f.write_str("Report"),
            Done::Windows(error) => with("Windows", error),
        }
    }
}

impl fmt::Debug for Linking {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Linking::No => f.write_str("No"),
            Linking::Opening => f.write_str("Opening"),
            Linking::Waiting {
                may_type, wrong, ..
            } => f
                .debug_struct("Waiting")
                .field("may_type", may_type)
                .field("wrong", wrong)
                .finish_non_exhaustive(),
            Linking::Question { attempt, .. } => f
                .debug_struct("Question")
                .field("attempt", attempt)
                .finish_non_exhaustive(),
            Linking::Finishing { waits_for_browser } => f
                .debug_struct("Finishing")
                .field("waits_for_browser", waits_for_browser)
                .finish(),
            Linking::Cancelling => f.write_str("Cancelling"),
            Linking::Ended { came, site_knows } => f
                .debug_struct("Ended")
                .field("came", came)
                .field("site_knows", site_knows)
                .finish(),
        }
    }
}

/// How long [`Jobs::end`] waits at most.
const LAST_MOMENT: Duration = Duration::from_secs(2);

/// The threads that do the jobs.
pub struct Jobs {
    inside: Arc<Inside>,
    files: Sender<files::Wish>,
    worker: Sender<worker::Work>,
}

/// What the threads share.
struct Inside {
    around: Box<dyn Around>,
    loops: Arc<dyn Loops>,
    now: Mutex<Now>,
    changed: Condvar,
    /// Held by whoever makes or deletes a key. It can take as long as a site does not answer.
    keys: Mutex<()>,
}

/// How it stands at the moment. It is locked for a moment only, and never while somebody waits
/// for a file, the reader or the web.
#[derive(Default)]
struct Now {
    /// The program ends.
    ending: bool,
    /// How many wishes wait to be written to a file, with the one that is being written.
    filing: usize,
    /// The same for the worker's jobs.
    working: usize,
    /// How many links were cut off whose sites were not told yet.
    cuts: usize,
    /// Setup is at work.
    setup: bool,
    done: Vec<Done>,
    /// The link that is being made, or the last one.
    link: Try,
    /// Counts the wishes to turn Home Assistant off. One that came while it was set up counts.
    offs: u64,
    /// The same for the answers about each character. Only the last one counts.
    answers: HashMap<u64, u64>,
}

/// How a thread hears that the program ends.
struct Ending<'a>(&'a Inside);

impl Stop for Ending<'_> {
    fn asked(&self) -> bool {
        self.0.lock().ending
    }
}

impl Inside {
    fn lock(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes something, and lets those hear of it who wait for that, and the window.
    fn change<T>(&self, change: impl FnOnce(&mut Now) -> T) -> T {
        let given = change(&mut self.lock());
        self.changed.notify_all();
        self.around.redraw();
        given
    }

    /// Waits until something changes, at most this long.
    fn wait<'a>(&self, now: MutexGuard<'a, Now>, most: Duration) -> MutexGuard<'a, Now> {
        let waited = self.changed.wait_timeout(now, most);
        waited.unwrap_or_else(PoisonError::into_inner).0
    }

    /// Does the jobs that come this way, until nobody can send one any more.
    fn each<T>(&self, jobs: &Receiver<T>, mut work: impl FnMut(&Outside, &Home, T)) {
        self.around.with(&Ending(self), &mut |outside, home| {
            for job in jobs {
                work(&gated(outside, home), home, job);
            }
        });
    }

    /// Tells the sites of links that were cut off here, and deletes their keys.
    fn tell_sites(&self, jobs: &Receiver<Telling>) {
        self.around.with(&Ending(self), &mut |outside, home| {
            for job in jobs {
                let _keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
                let cut = match job {
                    Telling::Unfinished => {
                        // What a site has to be told waits for the yes to the notice. The next
                        // start or the next link does it then.
                        if home.new_key_door().is_none() || gate::is_open(home) {
                            crate::link::delete_unfinished(&gated(outside, home), home);
                        }
                        continue;
                    }
                    Telling::Cut(cut) => cut,
                };
                // What the loop still sends for that link is broken off.
                self.loops.without_loop(&mut || {});
                // Without the link another site may be the one in use.
                let agreed = home
                    .store()
                    .is_ok_and(|store| gate::agreed(&store, cut.site()));
                let came = cut.finish(&shut_unless(agreed, outside), home);
                self.change(|now| {
                    now.cuts -= 1;
                    now.done.push(Done::Unlinked(came));
                });
            }
        });
    }
}

/// What a site is to be told.
enum Telling {
    /// An earlier run was ended in the middle of something: its key is taken back.
    Unfinished,
    /// This link is off.
    Cut(Box<Cut>),
}

/// The same surroundings, without the reader and without any web while the gate is closed.
fn gated<'a>(outside: &Outside<'a>, home: &Home) -> Outside<'a> {
    shut_unless(gate::is_open(home), outside)
}

fn shut_unless<'a>(open: bool, outside: &Outside<'a>) -> Outside<'a> {
    match open {
        true => *outside,
        false => Outside {
            web: &Shut,
            ha_web: &Shut,
            readers: &Shut,
            ..*outside
        },
    }
}

/// Starts a thread. Without memory for one its jobs are not taken, and the window can still be
/// shown and closed.
fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> bool {
    let thread = std::thread::Builder::new().name(name.to_owned());
    thread.spawn(work).is_ok()
}

impl Jobs {
    /// Starts the threads. `wake` is used whenever a job or a link came further.
    pub fn start(start: Start, loops: Arc<Supervisor>, wake: Wake) -> Jobs {
        Jobs::with(Box::new(Here { start, wake }), loops)
    }

    /// The same with other surroundings, for tests.
    pub fn with(around: Box<dyn Around>, loops: Arc<dyn Loops>) -> Jobs {
        let inside = Arc::new(Inside {
            around,
            loops,
            now: Mutex::default(),
            changed: Condvar::new(),
            keys: Mutex::new(()),
        });
        let (files, wishes) = channel();
        let (worker, work) = channel();
        let (sites, telling) = channel();
        let (own, to_worker) = (Arc::clone(&inside), worker.clone());
        thread("answers", move || own.write(&wishes, &to_worker, &sites));
        let own = Arc::clone(&inside);
        thread("jobs", move || own.work(&work));
        let own = Arc::clone(&inside);
        thread("unlinking", move || own.tell_sites(&telling));
        Jobs {
            inside,
            files,
            worker,
        }
    }

    /// Has a job done. `false` when it was not taken, because another one is at work. A wish to
    /// stop is always taken, and so is an answer that only changes a file.
    ///
    /// It waits for nothing, so it is there for the window's thread.
    pub fn ask(&self, job: Job) -> bool {
        match job {
            Job::Link { label } => Inside::link(&self.inside, label),
            Job::OpenAgain => self.inside.open_again(),
            Job::TypedCode(code) => self.inside.typed_code(code),
            Job::SaysYes { attempt, yes } => self.inside.says_yes(attempt, yes),
            Job::CancelLink => self.inside.cancel_link(),
            Job::Agree { .. }
            | Job::Unlink { .. }
            | Job::Choose { .. }
            | Job::SendNew { .. }
            | Job::HomeAssistantOff
            | Job::Share(_)
            | Job::TellOfNew(_)
            | Job::ToldOfClosing => {
                if matches!(&job, Job::Agree { answer, .. } if !answer.agreed) {
                    // Who agrees to nothing links nothing.
                    self.inside.cancel_link();
                }
                let wish = self.inside.wish(job);
                let taken = self.files.send(wish).is_ok();
                if !taken {
                    self.inside.change(|now| now.filing -= 1);
                }
                taken
            }
            Job::Repair => Inside::set_up(&self.inside, SetupStep::Install, Done::Setup),
            Job::Remove => Inside::set_up(&self.inside, SetupStep::Uninstall, Done::Setup),
            Job::OthersRead(true) => {
                Inside::set_up(&self.inside, SetupStep::RawOn, Done::OthersRead)
            }
            Job::OthersRead(false) => {
                Inside::set_up(&self.inside, SetupStep::RawOff, Done::OthersRead)
            }
            Job::Preview(_)
            | Job::LastSent
            | Job::Connect { .. }
            | Job::TestMessage
            | Job::SignIn(_)
            | Job::StartReader
            | Job::Report
            | Job::Open(_) => {
                let free = self.inside.change(|now| {
                    let free = now.working == 0;
                    now.working += usize::from(free);
                    free
                });
                let taken = free && self.worker.send(worker::Work::Job(job)).is_ok();
                if free && !taken {
                    self.inside.change(|now| now.working -= 1);
                }
                taken
            }
        }
    }

    /// Whether a short job is at work, so that no other one is taken. It waits for nothing.
    pub fn busy(&self) -> bool {
        self.inside.lock().working > 0
    }

    /// How far the link has come, as a copy. It waits for nothing.
    pub fn linking(&self) -> Linking {
        self.inside.lock().link.shown(Instant::now())
    }

    /// Whether a site is still being told that an old link is off. It waits for nothing.
    pub fn telling(&self) -> bool {
        let now = self.inside.lock();
        now.cuts > 0 || now.link.tells_of_old_one()
    }

    /// What came of the jobs since this was asked last, in their order. It waits for nothing.
    pub fn done(&self) -> Vec<Done> {
        std::mem::take(&mut self.inside.lock().done)
    }

    /// Lets a link that is being made go. It waits a moment, at most two seconds, until the
    /// answers that were given are in their files and the site knows that nothing comes of the
    /// link. What is not done by then is done at the next start.
    pub fn end(&self) {
        let started = Instant::now();
        self.inside.change(|now| now.ending = true);
        let mut now = self.inside.lock();
        while now.filing > 0 || now.link.goes_on() {
            let left = LAST_MOMENT.saturating_sub(started.elapsed());
            if left.is_zero() {
                return;
            }
            now = self.inside.wait(now, left);
        }
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        // The threads hold what they need themselves, so nobody has to wait here.
        self.inside.change(|now| now.ending = true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A job is printed where a test fails, and then no key may be in it.
    #[test]
    fn what_was_typed_is_not_printed() {
        let typed = |text: &str| Secret::new(text.to_owned());
        let job = Job::Connect {
            address: typed("http://homeassistant.local/made-up-key"),
            key: typed("made-up-key"),
        };
        let printed = format!("{job:?} {:?}", Job::TypedCode(typed("made-up-code")));
        assert!(!printed.contains("made-up"), "{printed}");
        assert_eq!(typed("made-up-key").expose(), "made-up-key");
    }

    /// The window holds them, and the jobs and the loop are on other threads.
    #[test]
    fn the_parts_go_to_any_thread() {
        fn any_thread<T: Send + Sync + 'static>() {}
        any_thread::<Supervisor>();
        any_thread::<Start>();
        any_thread::<Job>();
        any_thread::<Done>();
        any_thread::<Linking>();
    }
}
