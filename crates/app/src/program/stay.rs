//! The program `ccomemw`, which stays until somebody ends it: with an icon beside the clock and
//! a window that opens when it is asked for.
//!
//! It is the one app of its Windows account from its start to its end, also while it has nothing
//! to do. One thread looks whether another command wants it to end. It asks everybody in the
//! program to end, and after a few seconds it ends the program itself, whatever somebody in it
//! still waits for: a person, a site that gives no answer, or Windows.

use super::{Ended, Start, WRONG_WORDS};
use crate::jobs::{Jobs, Linking};
use crate::outside::{Clock, PcClock, Stop};
use crate::state::{App, Held, Home};
use crate::supervisor::Supervisor;
use crate::window::MainWindow;
use ccomem_win_ui::{
    bring_to_front, run_pages, show_message, DefaultButton, Front, Message, Pages, Wake,
};
use std::cell::RefCell;
use std::panic::PanicHookInfo;
use std::process::ExitCode;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How often the program looks whether another command wants it to end.
const LOOK: Duration = Duration::from_millis(250);

/// How long everybody in the program has to end. `ccomem stop` waits for 10 seconds in all.
const ENDING: Duration = Duration::from_secs(6);

/// How long one that was started looks for the window of one that runs already, which may be
/// about to begin or about to end.
const FINDING: Duration = Duration::from_secs(12);

/// The time between two looks while something is about to be over.
const SOON: Duration = Duration::from_millis(50);

const IN_CONSOLE: &str = "CCOmem already runs in a console window. Close that window, then open \
                          CCOmem again.";

const TOO_MANY_RIGHTS: &str = "CCOmem was started with administrator rights. It does not need \
                               them and does not use them. Open it again without \"Run as \
                               administrator\".";

const NO_ANSWER: &str =
    "CCOmem is running, but its window did not open. Try again in a moment. If \
                         this stays, restart the PC.";

const BUSY: &str = "CCOmem is busy with something else at the moment. Try again in a minute. If \
                    this stays, restart the PC.";

/// What kept it from beginning stands in the log file, with a number.
const OWN_FILES: &str = "CCOmem could not start, because it cannot use its own files. Is the disk \
                         full? If not, restart the PC and open CCOmem again.";

/// How the program was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// `run`, as the entry for the sign-in says it: only the icon.
    Icon,
    /// `show` or no word, as a click in the Start menu: the window too.
    Window,
}

fn way(words: &[&str]) -> Option<Way> {
    match words {
        ["run"] => Some(Way::Icon),
        ["show"] | [] => Some(Way::Window),
        _ => None,
    }
}

/// The whole life of the program.
pub(super) fn stay(start: Start, words: &[&str]) -> Ended {
    let Some(way) = way(words) else {
        return Ended::early(ExitCode::from(WRONG_WORDS));
    };
    // Before any file is opened: what would be written with such rights is not this person's.
    // And no window of ordinary rights can reach one with more.
    if ccomem_win_user::rights_were_asked_for() == Ok(true) {
        say(&start, TOO_MANY_RIGHTS);
        return Ended::early(ExitCode::FAILURE);
    }
    let home = Home::new(start.home.clone());
    let held = match only_one(&start, &home, way) {
        Ok(held) => Arc::new(held),
        Err(ended) => return ended,
    };
    // From here on a command may want the end. What a power cut left behind is no such wish.
    if let Err(error) = home.forget_end() {
        note(&home, "not-started", error.name);
        if way == Way::Window {
            say(&start, OWN_FILES);
        }
        return Ended::early(ExitCode::FAILURE);
    }
    let ending = Arc::new(Ending::default());
    let (in_log, its_icon) = (home_of(&start), Arc::clone(&ending));
    std::panic::set_hook(Box::new(move |why| {
        failed(&in_log, why);
        its_icon.remove_icon();
    }));
    note(&home, "run", "started");
    if !watch(home_of(&start), &ending) {
        note(&home, "run", "ended");
        return Ended::early(ExitCode::FAILURE);
    }
    live(&start, way, &held, &ending);
    note(&home, "run", "ended");
    Ended::early(ExitCode::SUCCESS)
}

fn home_of(start: &Start) -> Home {
    Home::new(start.home.clone())
}

fn note(home: &Home, event: &'static str, detail: &'static str) {
    home.note(PcClock::start().unix_ms() / 1000, event, detail, 0);
}

/// Writes down that something in the program failed, and where: the line, and no word of it.
fn failed(home: &Home, why: &PanicHookInfo) {
    let line = why.location().map_or(0, |place| place.line());
    let now = PcClock::start().unix_ms() / 1000;
    home.note(now, "run", "failed", line.into());
}

/// Makes this the one app of the Windows account. Where another one runs already, that one is
/// asked to show its window, and this one ends.
fn only_one(start: &Start, home: &Home, way: Way) -> Result<Held, Ended> {
    let started = Instant::now();
    let why_not = loop {
        match home.hold(App::Background) {
            Ok(Some(held)) => return Ok(held),
            Ok(None) => {}
            Err(error) => {
                note(home, "not-started", error.name);
                if way == Way::Window {
                    say(start, OWN_FILES);
                }
                return Err(Ended::early(ExitCode::FAILURE));
            }
        }
        let other = home.running_app();
        match (other, way) {
            (Some(App::Console), Way::Window) => break IN_CONSOLE,
            (Some(App::Background), Way::Window) if !start.no_window() => {
                // This one was started by the person, so it may pass on the right to come to
                // the front.
                if bring_to_front() == Front::Shown {
                    return Err(Ended::early(ExitCode::SUCCESS));
                }
            }
            // It was started to run without a window, and one does that already.
            (Some(_), Way::Icon) => return Err(Ended::early(ExitCode::SUCCESS)),
            // A command is at work, or the other one is about to begin or to end.
            _ => {}
        }
        if started.elapsed() >= FINDING {
            break match other {
                Some(_) => NO_ANSWER,
                None => BUSY,
            };
        }
        std::thread::sleep(LOOK);
    };
    if why_not == BUSY {
        note(home, "not-started", "busy");
    }
    if way == Way::Window {
        say(start, why_not);
    }
    Err(Ended::early(ExitCode::FAILURE))
}

/// Says one sentence in a small window. Nobody waits for the person meanwhile: this program is
/// not the running app.
fn say(start: &Start, text: &str) {
    if start.no_window() {
        return;
    }
    let message = Message {
        title: "CCOmem",
        main: text,
        text: "",
        yes: "Close",
        no: None,
        box_text: None,
        default: DefaultButton::Yes,
    };
    let _there_may_be_no_desktop = show_message(&message);
}

/// What the window is made of.
struct Parts {
    loops: Arc<Supervisor>,
    jobs: Arc<Jobs>,
}

/// The one place where the window is put in: its pages get what they need here, on the thread
/// of the window, before it is shown for the first time.
fn pages(parts: &Parts) -> Box<dyn Pages> {
    let (loops, jobs) = (Arc::clone(&parts.loops), Arc::clone(&parts.jobs));
    Box::new(MainWindow::new(loops, jobs))
}

/// Lives until somebody wants the end, and then ends everything in an order in which nothing is
/// cut off that can still be finished.
fn live(start: &Start, way: Way, held: &Arc<Held>, ending: &Ending) {
    let made = RefCell::new(None);
    let make = |wake: Wake| {
        let start = start.in_front_of(wake.window());
        let loops = Arc::new(Supervisor::start(start.clone(), Arc::clone(held), wake));
        let jobs = Arc::new(Jobs::start(start, Arc::clone(&loops), wake));
        ending.knows(wake);
        Parts { loops, jobs }
    };
    let without_window = start.no_window()
        || run_pages(way == Way::Window, |wake| {
            let parts = make(wake);
            let pages = pages(&parts);
            made.replace(Some(parts));
            pages
        })
        .is_err();
    if without_window {
        // Where there is no desktop, the program does its work all the same.
        if made.borrow().is_none() {
            made.replace(Some(make(Wake::nobody())));
        }
        ending.wait();
    }
    // The window is closed, or there was none. From now on the time of the others counts.
    ending.ask();
    let Some(parts) = made.take() else {
        return;
    };
    parts.jobs.end();
    parts.loops.end();
    while at_work(&parts.jobs) {
        std::thread::sleep(SOON);
    }
}

/// Whether a job is not over yet: one that takes back a link that was given up, say.
fn at_work(jobs: &Jobs) -> bool {
    jobs.busy() || !matches!(jobs.linking(), Linking::No | Linking::Ended { .. })
}

/// Looks on a thread of its own whether another command wants the end, and sees to it. `false`
/// when Windows gave no such thread.
fn watch(home: Home, ending: &Arc<Ending>) -> bool {
    let ending = Arc::clone(ending);
    let thread = std::thread::Builder::new().name(String::from("end"));
    let watches = thread.spawn(move || {
        while !ending.asked_within(LOOK) && !home.end_asked() {}
        ending.ask();
        std::thread::sleep(ENDING);
        // Somebody still waits for something. The file that says that this app runs goes with it.
        note(&home, "run", "cut-short");
        ending.remove_icon();
        std::process::exit(0);
    });
    watches.is_ok()
}

/// Whether the program is to end, and the window that has to hear of it.
#[derive(Default)]
struct Ending {
    now: Mutex<(bool, Option<Wake>)>,
    changed: Condvar,
}

impl Ending {
    fn lock(&self) -> MutexGuard<'_, (bool, Option<Wake>)> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the window. One that comes when the end was asked for already hears it at once.
    fn knows(&self, wake: Wake) {
        let mut now = self.lock();
        now.1 = Some(wake);
        if now.0 {
            wake.end();
        }
    }

    /// Wants the end.
    fn ask(&self) {
        let mut now = self.lock();
        now.0 = true;
        if let Some(wake) = now.1 {
            wake.end();
        }
        self.changed.notify_all();
    }

    /// Takes the icon away without the thread of the window, which may hang, and without waiting
    /// for anything itself.
    fn remove_icon(&self) {
        let wake = self.now.try_lock().ok().and_then(|now| now.1);
        if let Some(wake) = wake {
            wake.remove_icon();
        }
    }

    /// Waits for it.
    fn wait(&self) {
        let waited = self.changed.wait_while(self.lock(), |now| !now.0);
        drop(waited.unwrap_or_else(PoisonError::into_inner));
    }

    /// Waits for it at most this long, and says whether it was wanted.
    fn asked_within(&self, most: Duration) -> bool {
        let waited = self
            .changed
            .wait_timeout_while(self.lock(), most, |now| !now.0);
        waited.unwrap_or_else(PoisonError::into_inner).0 .0
    }
}

impl Stop for Ending {
    fn asked(&self) -> bool {
        self.lock().0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_ways_to_start_it() {
        assert_eq!(way(&["run"]), Some(Way::Icon));
        assert_eq!(way(&["show"]), Some(Way::Window));
        assert_eq!(way(&[]), Some(Way::Window));
        for words in [&["Show"][..], &["run", "now"], &["show", "show"], &[""]] {
            assert_eq!(way(words), None, "{words:?}");
        }
    }

    /// Who comes after the wish hears of it too.
    #[test]
    fn the_end_is_heard_by_everybody() {
        let ending = Arc::new(Ending::default());
        assert!(!ending.asked_within(Duration::from_millis(20)) && !ending.asked());
        let waits = Arc::clone(&ending);
        let thread = std::thread::spawn(move || waits.wait());
        ending.knows(Wake::nobody());
        ending.ask();
        thread.join().unwrap();
        assert!(ending.asked_within(Duration::ZERO) && ending.asked());
        ending.wait();
    }

    /// A program without a console says nowhere else why it ended.
    #[test]
    fn a_failure_is_one_line_in_the_log() {
        let name = format!("ccomem-failed-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let home = Home::new(folder.clone());
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |why| failed(&home, why)));
        let line = line!() + 1;
        let over = std::panic::catch_unwind(|| panic!("Alpha is in no log"));
        std::panic::set_hook(before);
        let log = std::fs::read_to_string(folder.join("app.log")).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(over.is_err());
        assert!(log.contains(&format!(" run failed {line}\n")), "{log}");
        assert!(!log.contains("Alpha"));
    }
}
