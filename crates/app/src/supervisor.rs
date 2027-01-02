//! The life of the program that stays: one thread for the loop that reads and sends, and one
//! that looks whether the whole program should end. What they know is here for the window.
//!
//! None of it is there yet, and nothing calls it. Package B puts the real one in its place.

use crate::program::Start;
use crate::shown::Shown;
use crate::state::Held;
use ccomem_win_ui::Wake;
use std::sync::Arc;

/// The loop and what is known, for the whole life of the program.
pub struct Supervisor {
    held: Arc<Held>,
}

impl Supervisor {
    /// Starts the threads. The loop runs while the notice is agreed and there is somebody to
    /// send to, and starts again when that comes true. `held` shows that this is the one app of
    /// this Windows account. `wake` is used whenever something new is to be shown.
    pub fn start(start: Start, held: Arc<Held>, wake: Wake) -> Supervisor {
        let _package_b = (start, wake);
        Supervisor { held }
    }

    /// How everything stands, as a copy. It waits for nothing.
    pub fn shown(&self) -> Shown {
        Shown::default()
    }

    /// Shows that this program is the one app, for a job that goes on beside the loop.
    pub fn held(&self) -> &Held {
        &self.held
    }

    /// Ends the loop, does this short work while none runs, and starts it again after that. It
    /// waits for both, so it is never called on the window's thread.
    pub fn without_loop<T>(&self, work: impl FnOnce(&Held) -> T) -> T {
        work(&self.held)
    }

    /// Lets the loop look at the files now: a job has changed one.
    pub fn look_again(&self) {}

    /// Ends the loop for good, and waits until it has ended.
    pub fn end(&self) {}
}
