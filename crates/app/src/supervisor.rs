//! The life of the program that stays: one thread for the loop that reads and sends, and one
//! that puts together what the window shows. What they know is here for the window.
//!
//! The loop runs only while the notice is agreed and there is somebody to send to. Else its
//! thread sleeps, and nothing is asked of the reader and of no site. The other thread looks at
//! the program's own files every 2 seconds, so a command in a console is noticed as well. It
//! wakes the window only when something to be shown is different.

mod happened;
mod together;

use crate::gate;
use crate::home_assistant;
use crate::outside::{Clock, Outside, PcClock, Stop};
use crate::program::{Silent, Start};
use crate::run::{run_held, CannotStart, Over};
use crate::send::{seconds, End, Known};
use crate::shown::{Facts, GameReader, Life, LinkEnd, Shown};
use crate::state::{Held, Home, StateError};
use ccomem_win_ui::Wake;
use std::cell::Cell;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use together::Together;

/// How often the program looks at its own files.
const FILES: Duration = Duration::from_secs(2);

/// How long it waits before it tries again to start the loop, when that failed.
const AGAIN: Duration = Duration::from_secs(15);

/// The same for a key that could not be used. A new link changes a file, and is noticed at once.
const KEY_AGAIN: Duration = Duration::from_secs(300);

/// The loop and what is known, for the whole life of the program.
pub struct Supervisor {
    inside: Arc<Inside>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    /// Held by the one piece of work that runs without the loop.
    alone: Mutex<()>,
}

/// What the threads share.
struct Inside {
    start: Start,
    held: Arc<Held>,
    /// Tells the window that something new is to be shown.
    wake: Box<dyn Fn() + Send + Sync>,
    now: Mutex<Now>,
    changed: Condvar,
}

/// How it stands at the moment. It is locked for a moment only, and never while somebody waits
/// for a file, the reader or the web.
#[derive(Default)]
struct Now {
    /// The program ends.
    ending: bool,
    /// How many want to work without the loop.
    rests: usize,
    /// Whether the loop does not run, and starts only when nobody wants it to rest.
    resting: bool,
    /// Whether the loop is to look at once.
    look: bool,
    /// Counts up when a file changed.
    files: u64,
    /// What the loop said last, and whether that is newer than what is shown.
    facts: Facts,
    told: bool,
    life: Life,
    shown: Shown,
}

impl Supervisor {
    /// Starts the threads. The loop runs while the notice is agreed and there is somebody to
    /// send to, and starts again when that comes true. `held` shows that this is the one app of
    /// this Windows account. `wake` is used whenever something new is to be shown.
    pub fn start(start: Start, held: Arc<Held>, wake: Wake) -> Supervisor {
        Supervisor::telling(start, held, Box::new(move || wake.redraw()))
    }

    fn telling(start: Start, held: Arc<Held>, wake: Box<dyn Fn() + Send + Sync>) -> Supervisor {
        let inside = Arc::new(Inside {
            start,
            held,
            wake,
            now: Mutex::new(Now {
                resting: true,
                ..Now::default()
            }),
            changed: Condvar::new(),
        });
        let spawn = |name: &str, work: fn(&Inside)| {
            let inside = Arc::clone(&inside);
            let thread = std::thread::Builder::new().name(name.to_owned());
            // Without memory for a thread there is no program to go on with, but its window can
            // still say that nothing is known.
            thread.spawn(move || work(&inside)).ok()
        };
        let threads = [
            spawn("loop", Inside::read_and_send),
            spawn("shown", Inside::keep_shown),
        ];
        Supervisor {
            threads: Mutex::new(threads.into_iter().flatten().collect()),
            inside,
            alone: Mutex::new(()),
        }
    }

    /// How everything stands, as a copy. It waits for nothing.
    pub fn shown(&self) -> Shown {
        let mut shown = self.inside.lock().shown.clone();
        shown.now = PcClock::start().unix_ms() / 1000;
        shown
    }

    /// Shows that this program is the one app, for a job that goes on beside the loop.
    pub fn held(&self) -> &Held {
        &self.inside.held
    }

    /// Ends the loop, does this short work while none runs, and starts it again after that. It
    /// waits for both, so it is never called on the window's thread. Two such pieces of work
    /// follow one another.
    pub fn without_loop<T>(&self, work: impl FnOnce(&Held) -> T) -> T {
        let _alone = self.alone.lock().unwrap_or_else(PoisonError::into_inner);
        self.inside.change(|now| now.rests += 1);
        // It starts again also when the work fails.
        let _goes_on = GoesOn(&self.inside);
        let mut now = self.inside.lock();
        while !now.resting {
            now = self.inside.wait(now);
        }
        drop(now);
        work(&self.inside.held)
    }

    /// Lets the loop look at the files now: a job has changed one.
    pub fn look_again(&self) {
        self.inside.change(|now| {
            now.look = true;
            now.told = true;
        });
    }

    /// Ends the loop for good, and waits until it has ended.
    pub fn end(&self) {
        self.inside.change(|now| now.ending = true);
        let threads =
            std::mem::take(&mut *self.threads.lock().unwrap_or_else(PoisonError::into_inner));
        for thread in threads {
            let _one_that_failed_has_ended_too = thread.join();
        }
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        // The threads hold what they need themselves, so nobody has to wait here.
        self.inside.change(|now| now.ending = true);
    }
}

/// Lets the loop start again.
struct GoesOn<'a>(&'a Inside);

impl Drop for GoesOn<'_> {
    fn drop(&mut self) {
        self.0.change(|now| {
            now.rests -= 1;
            now.told = true;
        });
    }
}

/// Says that the loop does not run, also when its thread failed: somebody may wait for that.
struct Rests<'a>(&'a Inside);

impl Drop for Rests<'_> {
    fn drop(&mut self) {
        self.0.change(|now| now.resting = true);
    }
}

/// How the loop hears that it should end: with the program, or for a moment.
struct LoopEnds<'a>(&'a Inside);

impl Stop for LoopEnds<'_> {
    fn asked(&self) -> bool {
        let now = self.0.lock();
        now.ending || now.rests > 0
    }

    fn goes_on(&self) -> bool {
        !self.0.lock().ending
    }

    fn look_now(&self) -> bool {
        std::mem::take(&mut self.0.lock().look)
    }
}

/// What the loop has to do, as the files say.
enum ToDo {
    Work,
    /// Nothing, for this reason. The word goes into the log.
    Rest {
        word: &'static str,
        facts: Box<Facts>,
    },
    Trouble(StateError),
}

impl Inside {
    fn lock(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Now)) {
        change(&mut self.lock());
        self.changed.notify_all();
    }

    fn wait<'a>(&self, now: MutexGuard<'a, Now>) -> MutexGuard<'a, Now> {
        let waited = self.changed.wait(now);
        waited.unwrap_or_else(PoisonError::into_inner)
    }

    // ---- The loop's thread ----

    /// The life of the loop's thread.
    fn read_and_send(&self) {
        let _rests = Rests(self);
        self.start
            .outside(&LoopEnds(self), &Silent, |outside, home| {
                let said = Cell::new(None);
                let mut ended = None;
                while let Some(files) = self.may_run() {
                    let (pause, hurry) = self.stretch(outside, home, &said, &mut ended);
                    self.rest_for(pause, hurry.then_some(files));
                }
            });
    }

    /// Waits until the loop may run, and gives the count of the files at that moment. `None`
    /// when the program ends.
    fn may_run(&self) -> Option<u64> {
        let mut now = self.lock();
        while now.rests > 0 && !now.ending {
            now.resting = true;
            self.changed.notify_all();
            now = self.wait(now);
        }
        if now.ending {
            return None;
        }
        now.resting = false;
        Some(now.files)
    }

    /// Lets time go by. With `files`, a file that changed since then ends the wait, and so does
    /// somebody who wants a look.
    fn rest_for(&self, pause: Option<Duration>, files: Option<u64>) {
        let started = Instant::now();
        let mut now = self.lock();
        loop {
            let sooner = files.is_some_and(|files| now.files != files || now.look);
            if now.ending || now.rests > 0 || sooner {
                // The next stretch looks at all files anyway.
                now.look = false;
                return;
            }
            now = match pause {
                None => self.wait(now),
                Some(pause) => {
                    let left = pause.saturating_sub(started.elapsed());
                    if left.is_zero() {
                        return;
                    }
                    let waited = self.changed.wait_timeout(now, left);
                    waited.unwrap_or_else(PoisonError::into_inner).0
                }
            };
        }
    }

    /// Does what there is to do now, for as long as that lasts. Gives how long to wait after
    /// it, or without end, and whether a changed file ends that wait.
    fn stretch(
        &self,
        outside: &Outside,
        home: &Home,
        said: &Cell<Option<&'static str>>,
        ended: &mut Option<(String, End)>,
    ) -> (Option<Duration>, bool) {
        // One line for each change, and none for the same again.
        let say = |word: &'static str| {
            if said.replace(Some(word)) != Some(word) {
                home.note(seconds(outside), "loop", word, 0);
            }
        };
        match to_do(home, ended.as_ref()) {
            ToDo::Work => {}
            ToDo::Rest { word, facts } => {
                say(word);
                self.tell(*facts);
                return (None, true);
            }
            ToDo::Trouble(error) => {
                say(error.name);
                self.tell_trouble(error);
                return (Some(AGAIN), true);
            }
        }
        self.change(|now| {
            if now.facts.reader == GameReader::NotAsked {
                now.facts.reader = GameReader::Looking;
                now.told = true;
            }
        });
        let own = home.link().ok().flatten().map(|link| link.key_id);
        // Once it tells something, it has begun.
        let tell = |facts: Facts| {
            say("started");
            self.tell(facts);
        };
        match run_held(outside, home, &self.held, &tell) {
            Over::Asked => (Some(Duration::ZERO), true),
            Over::Ended(end) => {
                say(word_of(end));
                if let Some(link_end) = LinkEnd::of(end) {
                    *ended = own.map(|own| (own, end));
                    self.change(|now| {
                        now.facts.link_ended = Some(link_end);
                        now.facts.reader = GameReader::NotAsked;
                        now.told = true;
                    });
                }
                (Some(FILES), false)
            }
            Over::CannotStart(why) => match why {
                CannotStart::NothingToDo => (Some(FILES), false),
                CannotStart::File(error) => {
                    say(error.name);
                    self.tell_trouble(error);
                    (Some(AGAIN), true)
                }
                CannotStart::Key => {
                    say("key");
                    self.tell(Facts {
                        link_ended: Some(LinkEnd::KeyGone),
                        ..kept_facts(home)
                    });
                    (Some(KEY_AGAIN), true)
                }
                CannotStart::Reader(_) => {
                    say("not-installed");
                    self.tell(Facts {
                        reader: GameReader::Missing,
                        ..kept_facts(home)
                    });
                    (Some(AGAIN), true)
                }
            },
        }
    }

    /// Takes the facts of the loop. It waits for nobody.
    fn tell(&self, facts: Facts) {
        let mut now = self.lock();
        let first = now.life == Life::Starting;
        now.life = Life::Going;
        if now.facts != facts || first {
            now.facts = facts;
            now.told = true;
            self.changed.notify_all();
        }
    }

    fn tell_trouble(&self, error: StateError) {
        self.tell(Facts {
            trouble: Some(error),
            ..Facts::default()
        });
    }

    // ---- The thread for what is shown ----

    /// The life of that thread.
    fn keep_shown(&self) {
        self.start
            .outside(&LoopEnds(self), &Silent, |outside, home| {
                let mut together = Together::new(outside, home);
                loop {
                    let (facts, life, told) = {
                        let mut now = self.lock();
                        if now.ending {
                            return;
                        }
                        let told = std::mem::take(&mut now.told);
                        (now.facts.clone(), now.life, told)
                    };
                    let files = together.look();
                    if told || files != together::Look::Same {
                        let new = together.put(facts, life);
                        self.show(new, files == together::Look::Files);
                    }
                    let now = self.lock();
                    if !now.told && !now.ending {
                        drop(
                            self.changed
                                .wait_timeout_while(now, FILES, |now| !now.told && !now.ending),
                        );
                    }
                }
            });
    }

    /// Keeps what is to be shown, and wakes the window when it is something else than before.
    fn show(&self, new: Shown, files: bool) {
        let mut now = self.lock();
        if files {
            now.files += 1;
            self.changed.notify_all();
        }
        let time = now.shown.now;
        if (Shown {
            now: time,
            ..new.clone()
        }) != now.shown
        {
            now.shown = new;
            drop(now);
            (self.wake)();
        }
    }
}

/// What the files say that there is to do. Nothing else is asked for it: before the yes no pipe
/// is opened, and without somebody to send to neither. `ended` is a link that came to its end
/// since this start, and how: it may be that the file that should say so could not be written.
fn to_do(home: &Home, ended: Option<&(String, End)>) -> ToDo {
    let look = || {
        let site = home.site_in_use()?;
        if !gate::agreed(&home.store()?, &site) {
            return Ok(ToDo::Rest {
                word: "not-agreed",
                facts: Box::default(),
            });
        }
        if home_assistant::target(home).is_some() {
            return Ok(ToDo::Work);
        }
        let Some(link) = home.link()? else {
            return Ok(ToDo::Rest {
                word: "nothing-to-do",
                facts: Box::default(),
            });
        };
        let last = home.last(&link.key_id)?;
        let heard = ended.filter(|(key_id, _)| *key_id == link.key_id);
        let end = End::kept(&last).or(heard.map(|(_, end)| *end));
        Ok(match end {
            None => ToDo::Work,
            Some(end) => ToDo::Rest {
                word: word_of(end),
                facts: Box::new(Facts {
                    link_ended: LinkEnd::of(end),
                    ..kept_facts(home)
                }),
            },
        })
    };
    look().unwrap_or_else(ToDo::Trouble)
}

/// The word for the log of why the loop ended.
fn word_of(end: End) -> &'static str {
    match end {
        End::NotAgreed => "not-agreed",
        End::LinkGone => "link-changed",
        End::NobodyLeft => "nothing-to-do",
        End::TooOld => "too-old",
        End::Unlinked | End::NotConfirmed | End::OutOfStep => "link-ended",
    }
}

/// What is kept of the sending with the link that is there.
fn kept_facts(home: &Home) -> Facts {
    let link = home.link().ok().flatten();
    let last = link.and_then(|link| home.last(&link.key_id).ok());
    let Known { upload, newest, .. } = last.as_ref().map(Known::of).unwrap_or_default();
    Facts {
        upload,
        newest,
        tried: home.tried(),
        ..Facts::default()
    }
}

#[cfg(test)]
mod tests;
