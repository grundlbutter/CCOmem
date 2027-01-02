//! What the jobs need of the program around them, as two traits. The real things stand next to
//! them, and a test puts its own in their place.

use crate::outside::{Outside, Stop};
use crate::program::{Silent, Start};
use crate::shown::Shown;
use crate::state::{Held, Home};
use crate::supervisor::Supervisor;
use ccomem_win_ui::Wake;
use ccomem_win_user::Error;

/// The PC and the window, as each thread of the jobs asks for them.
pub trait Around: Send + Sync {
    /// Does some work with surroundings of its own, whose web gives up when `stop` says so.
    fn with(&self, stop: &dyn Stop, work: &mut dyn FnMut(&Outside, &Home));
    /// Something new is to be shown.
    fn redraw(&self);
    /// The whole program is to end at once: setup waits for its file.
    fn end_program(&self);
    /// Writes the entry with which the program starts when the person signs in, or removes it.
    fn set_sign_in(&self, on: bool) -> Result<(), Error>;
    /// Opens Windows' own page for the time.
    fn open_time_settings(&self) -> Result<(), Error>;
}

/// The loop that reads and sends, as far as the jobs have to do with it.
pub trait Loops: Send + Sync {
    /// Shows that this program is the one app.
    fn held(&self) -> &Held;
    /// How everything stands.
    fn shown(&self) -> Shown;
    /// Ends the loop, does this short work, and starts it again after that.
    fn without_loop(&self, work: &mut dyn FnMut());
    /// A file was changed.
    fn look_again(&self);
}

impl Loops for Supervisor {
    fn held(&self) -> &Held {
        Supervisor::held(self)
    }

    fn shown(&self) -> Shown {
        Supervisor::shown(self)
    }

    fn without_loop(&self, work: &mut dyn FnMut()) {
        Supervisor::without_loop(self, |_| work());
    }

    fn look_again(&self) {
        Supervisor::look_again(self);
    }
}

/// This PC, and the window of this program.
pub(super) struct Here {
    pub start: Start,
    pub wake: Wake,
}

impl Around for Here {
    fn with(&self, stop: &dyn Stop, work: &mut dyn FnMut(&Outside, &Home)) {
        self.start
            .outside(stop, &Silent, |outside, home| work(outside, home));
    }

    fn redraw(&self) {
        self.wake.redraw();
    }

    fn end_program(&self) {
        self.wake.end();
    }

    #[cfg(not(feature = "stand-in"))]
    fn set_sign_in(&self, on: bool) -> Result<(), Error> {
        use ccomem_win_user::{program_files, set_sign_in, Line};
        if !on {
            return set_sign_in(None);
        }
        // The installed one, wherever this one was started from: the same entry as setup's.
        let app = Line::background(&program_files()?.join("CCOmem"))?;
        match app.is_there() {
            true => set_sign_in(Some(&app.text())),
            false => Err(NOT_INSTALLED),
        }
    }

    #[cfg(not(feature = "stand-in"))]
    fn open_time_settings(&self) -> Result<(), Error> {
        ccomem_win_user::open_time_settings()
    }

    /// A development build never touches the real entry.
    #[cfg(feature = "stand-in")]
    fn set_sign_in(&self, _on: bool) -> Result<(), Error> {
        Err(NOT_INSTALLED)
    }

    #[cfg(feature = "stand-in")]
    fn open_time_settings(&self) -> Result<(), Error> {
        Err(NOT_INSTALLED)
    }
}

const NOT_INSTALLED: Error = Error::Input {
    call: "the program that is installed",
};
