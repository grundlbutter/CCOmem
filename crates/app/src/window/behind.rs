//! What stands behind the pages. They know the rest of the program only through [`Behind`], so
//! a test can put every state there is in front of them.

use crate::jobs::{Done, Job, Jobs, Linking};
use crate::shown::Shown;
use crate::supervisor::Supervisor;
use ccomem_win_user::{local_time, LocalTime};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the pages ask, and whom they ask to do something. Nothing here waits.
pub trait Behind {
    /// How everything stands, as a copy.
    fn shown(&self) -> Shown;
    /// Has the program look at everything now.
    fn look_again(&self);
    /// Has a job done. `false` when it was not taken, because another one is at work.
    fn ask(&self, job: Job) -> bool;
    /// Whether a short job is at work.
    fn busy(&self) -> bool;
    /// How far a link that is being made has come.
    fn linking(&self) -> Linking;
    /// Whether a site is still being told that an old link is off.
    fn telling(&self) -> bool;
    /// What came of the jobs since this was asked last.
    fn done(&self) -> Vec<Done>;
    /// What the clock of this PC showed at this moment in Unix seconds.
    fn clock(&self, unix: u64) -> Option<LocalTime>;
    /// A time that only goes on, whatever becomes of the clock.
    fn running(&self) -> Duration;
}

/// The real ones.
pub(super) struct Program {
    pub loops: Arc<Supervisor>,
    pub jobs: Arc<Jobs>,
    pub started: Instant,
}

impl Behind for Program {
    fn shown(&self) -> Shown {
        self.loops.shown()
    }

    fn look_again(&self) {
        self.loops.look_again();
    }

    fn ask(&self, job: Job) -> bool {
        self.jobs.ask(job)
    }

    fn busy(&self) -> bool {
        self.jobs.busy()
    }

    fn linking(&self) -> Linking {
        self.jobs.linking()
    }

    fn telling(&self) -> bool {
        self.jobs.telling()
    }

    fn done(&self) -> Vec<Done> {
        self.jobs.done()
    }

    fn clock(&self, unix: u64) -> Option<LocalTime> {
        local_time(unix).ok()
    }

    fn running(&self) -> Duration {
        self.started.elapsed()
    }
}
