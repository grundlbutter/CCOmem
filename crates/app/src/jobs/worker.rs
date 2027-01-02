//! The jobs that ask the reader, Home Assistant or Windows for something. There is one worker,
//! and it does one of them at a time. What setup has to do is here too, on a thread of its own.

use super::files::{home_assistant_off, Choice};
use super::{thread, Done, Ending, Inside, Job, Place, Secret};
use crate::ensure;
use crate::gate;
use crate::home_assistant::HaWay;
use crate::outside::Outside;
use crate::ports::{Asking, HaKeyFile};
use crate::program::Silent;
use crate::programs::Setup;
use crate::report;
use crate::show;
use crate::startstop::{set_starts_with_windows, NotSet};
use crate::state::Home;
use ccomem_ha::{connect, ha_test, SetupOutcome};
use ccomem_ports::WebFailure;
use ccomem_win_user::SetupStep;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;

/// How long a look at whether the answers are written takes at most.
const LOOK: Duration = Duration::from_millis(200);

/// Something for the worker.
pub(super) enum Work {
    Job(Job),
    /// A yes to a character that the reader keeps away.
    BringBack(Choice),
}

impl Inside {
    pub(super) fn work(&self, jobs: &Receiver<Work>) {
        self.each(jobs, |outside, home, work| {
            // What the person answered before this is in the files first.
            let mut now = self.lock();
            while now.filing > 0 {
                now = self.wait(now, LOOK);
            }
            drop(now);
            let done = match work {
                Work::Job(job) => self.one(outside, home, job),
                Work::BringBack(choice) => self.choose(outside, home, &choice),
            };
            self.change(|now| {
                now.working -= 1;
                now.done.push(done);
            });
            self.loops.look_again();
        });
    }

    fn one(&self, outside: &Outside, home: &Home, job: Job) -> Done {
        match job {
            Job::Preview(uid) => match show::preview_of(outside, home, uid) {
                Ok(body) => Done::Preview { uid, body },
                Err(why) => Done::NoPreview(why),
            },
            Job::LastSent => show::last_sent(home).map_or_else(Done::File, Done::LastSent),
            Job::Connect { address, key } => self.connect(outside, home, &address, &key),
            Job::TestMessage => self.test_message(outside, home),
            Job::SignIn(on) => match set_starts_with_windows(outside, home, on) {
                Ok(()) => Done::Kept,
                Err(NotSet::Windows(error)) => Done::Windows(error),
                Err(NotSet::File(error)) => Done::File(error),
            },
            Job::StartReader if !gate::is_open(home) => Done::NotAgreed,
            Job::StartReader => Done::Reader(ensure::reader(outside, true).map(|_| ())),
            Job::Report => Done::Report(report::text(&self.loops.shown(), &home.log())),
            Job::Open(place) => self.open(outside, home, place),
            // No other job comes this way.
            _ => Done::Kept,
        }
    }

    /// Has the installed setup do a step, and waits for its end: one setup at a time, so `false`
    /// while one is at work. The person may leave its question open for as long as they like.
    /// The end of this program does not wait for that, and setup itself ends it before it touches
    /// a file of it.
    pub(super) fn set_up(own: &Arc<Inside>, step: SetupStep, done: fn(Setup) -> Done) -> bool {
        let free = own.change(|now| {
            let free = !now.ending && !now.setup;
            now.setup |= free;
            free
        });
        if !free {
            return false;
        }
        let inside = Arc::clone(own);
        let started = thread("setup", move || {
            let mut came = None;
            inside.around.with(&Ending(&inside), &mut |outside, _| {
                let ends = || inside.lock().ending;
                let ended = outside.programs.setup_unless(step, &ends);
                came = Some(ended.map_or_else(Done::Windows, done));
            });
            inside.change(|now| {
                now.setup = false;
                now.done.extend(came);
            });
            inside.loops.look_again();
        });
        if !started {
            own.change(|now| now.setup = false);
        }
        started
    }

    /// Sets Home Assistant up. Who turns it off meanwhile means that, so nothing is kept then.
    fn connect(&self, outside: &Outside, home: &Home, address: &Secret, key: &Secret) -> Done {
        if !gate::is_open(home) {
            return Done::NotAgreed;
        }
        let mut store = match home.store() {
            Ok(store) => store,
            Err(error) => return Done::File(error),
        };
        let before = self.lock().offs;
        let given_up = || {
            let now = self.lock();
            now.ending || now.offs != before
        };
        let web = Unless {
            web: outside.ha_web,
            stop: &given_up,
        };
        let (address, key) = (address.expose(), key.expose());
        let came = connect(address, key, &web, &mut store, &mut HaKeyFile(home));
        if came != SetupOutcome::Connected {
            return Done::Connected(came);
        }
        if self.lock().offs != before {
            // The wish came at the very moment when it was saved.
            home_assistant_off(home);
            return Done::Connected(SetupOutcome::Ended);
        }
        // What came of messages to the one before says nothing of this one.
        self.loops.without_loop(&mut || home.forget_tried());
        Done::Connected(came)
    }

    fn test_message(&self, outside: &Outside, home: &Home) -> Done {
        if !gate::is_open(home) {
            return Done::NotAgreed;
        }
        let store = match home.store() {
            Ok(store) => store,
            Err(error) => return Done::File(error),
        };
        let before = self.lock().offs;
        let given_up = || {
            let now = self.lock();
            now.ending || now.offs != before
        };
        let web = Unless {
            web: outside.ha_web,
            stop: &given_up,
        };
        let mut console = Asking(&Silent);
        Done::Tested(ha_test(&mut console, &web, &store, &HaKeyFile(home)))
    }

    fn open(&self, outside: &Outside, home: &Home, place: Place) -> Done {
        let part = match place {
            Place::MyData => "",
            Place::Options => "#options",
            Place::HowToLink => "#how-to-link",
            Place::HomeAssistantHelp => return Done::NoPage,
            Place::TimeSettings => {
                let opened = self.around.open_time_settings();
                return opened.map_or_else(Done::Windows, |()| Done::Kept);
            }
        };
        match home.site_in_use() {
            Ok(site) => outside
                .browser
                .open(&site.own_page(part))
                .map_or_else(Done::Windows, |()| Done::Kept),
            Err(error) => Done::File(error),
        }
    }
}

/// A web that gives a request up when `stop` says so, for somebody who cannot say that himself.
struct Unless<'a> {
    web: HaWay<'a>,
    stop: &'a dyn Fn() -> bool,
}

impl ccomem_ports::Web for Unless<'_> {
    fn post_json(
        &self,
        address: &str,
        body: &[u8],
        time_limit_ms: u32,
    ) -> Result<(u16, Vec<u8>), WebFailure> {
        if (self.stop)() {
            return Err(WebFailure::Other);
        }
        let came = self
            .web
            .post_json_unless(address, body, time_limit_ms, self.stop);
        // An answer that came too late counts for nothing.
        match (self.stop)() {
            true => Err(WebFailure::Other),
            false => came,
        }
    }
}
