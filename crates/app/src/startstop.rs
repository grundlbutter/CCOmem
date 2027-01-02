//! One running app for each Windows account: starting it without a window,
//! asking it to end, and waiting for that (DESIGN 4, point 8).

use crate::ensure;
use crate::home_assistant;
use crate::outside::Outside;
use crate::state::{App, Held, Home, StateError, Trouble, SETTINGS};
use ccomem_ports::{Store, StoreError};
use ccomem_win_user::{Error, SignIn};
use serde_json::Value;
use std::time::Duration;

/// What is said where there is nobody to send to.
pub(crate) const NOTHING_TO_DO: &str = "Nothing to do yet. Link this PC (ccomem link) or set up \
                                        Home Assistant (ccomem ha setup).";

const IN_BACKGROUND: &str = "CCOmem is running in the background. ccomem status shows what it \
                             does; ccomem stop ends it.";

/// What a second one says.
pub(crate) const RUNS_ALREADY: &str = "CCOmem is already running for this Windows account. \
                                       ccomem status shows what it does; ccomem stop ends it.";

/// What an app says that a command such as `ccomem link` keeps out.
pub(crate) const BUSY: &str = "Another ccomem command is at work. Try again when it has ended.";

const TO_BEGIN: &str = "To begin sending: ccomem start";

const DID_NOT_START: &str = "CCOmem did not start in the background, or it ended at once. \
                             To see why, run it here: ccomem run";

/// How long `ccomem stop` waits for the app to end.
const STOPPING: Duration = Duration::from_secs(10);

/// How long `ccomem link` and `ccomem unlink` do.
const ENDING: Duration = Duration::from_secs(20);

/// How long the app has to begin.
const BEGINNING: Duration = Duration::from_secs(5);

/// The time between two looks.
const LOOK: Duration = Duration::from_millis(200);

/// Asks the running app to end and waits for that. `None` when it did not in
/// time. No other one can start while the file it gives back is open.
fn end(outside: &Outside, home: &Home, most: Duration) -> Result<Option<Held>, StateError> {
    let mut asked = home.ask_end()?;
    let started = outside.clock.running();
    while outside.clock.running().saturating_sub(started) < most {
        outside.clock.wait(LOOK);
        if let Ok(Some(held)) = home.keep_apps_out() {
            return Ok(Some(held));
        }
        // Another command that asked for the same may have stopped waiting.
        if asked.is_none() {
            asked = home.ask_end()?;
        }
    }
    Ok(None)
}

/// `ccomem stop`. `true` when no app runs any more.
pub(crate) fn stop(outside: &Outside, home: &Home) -> bool {
    let say = |text: &str| outside.console.say(text);
    if home.running_app().is_none() {
        let _the_next_run_says_what_is_wrong = home.forget_end();
        say("CCOmem is not running for this Windows account.");
        return true;
    }
    match end(outside, home, STOPPING) {
        Ok(Some(_held)) => {
            say("CCOmem has stopped.");
            true
        }
        Ok(None) => {
            say("It did not end within 10 seconds.");
            false
        }
        Err(error) => {
            say(&format!("{error}."));
            false
        }
    }
}

/// Whether the person chose in setup that CCOmem starts with Windows.
fn starts_with_windows(home: &Home) -> bool {
    let store = home.store().ok();
    let start = store.and_then(|store| store.get("start"));
    start.as_ref().and_then(Value::as_str) == Some("windows")
}

/// Why the way to start was not changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotSet {
    /// The settings could not be used.
    File(StateError),
    /// Windows did not take the entry.
    Windows(Error),
}

/// Has the app start when this person signs in, or not. Two things change together: the entry
/// that Windows goes by, and what setup and the commands read of the person's choice. When the
/// second cannot be written, the first is as it was.
pub fn set_starts_with_windows(outside: &Outside, home: &Home, on: bool) -> Result<(), NotSet> {
    let mut store = home.store().map_err(NotSet::File)?;
    let before = outside.programs.sign_in();
    let set = |on| outside.programs.set_sign_in(on);
    set(on).map_err(NotSet::Windows)?;
    let kept = store.set(
        "start",
        Some(Value::from(if on { "windows" } else { "ask" })),
    );
    kept.map_err(|error| {
        if before.is_some_and(|before| (before != SignIn::Off) != on) {
            let _the_first_error_is_told = set(!on);
        }
        NotSet::File(StateError {
            name: SETTINGS,
            trouble: match error {
                StoreError::CouldNotRead => Trouble::Read,
                StoreError::CouldNotWrite => Trouble::Write,
            },
            code: 0,
        })
    })
}

/// Home Assistant was set up, so there is something to send now. An app that
/// runs already sees that by itself. If none runs, it is started when it starts
/// with Windows, and else this says how to start it.
pub(crate) fn something_to_send(outside: &Outside, home: &Home) {
    if home.running_app().is_some() {
        return;
    }
    match starts_with_windows(home) {
        true => _ = begin(outside, home),
        false => outside.console.say(TO_BEGIN),
    }
}

/// An app that another command ended first.
pub(crate) struct Ended {
    /// Keeps another one from starting for as long as it is there.
    held: Held,
    /// The app that ran, if one did.
    was: Option<App>,
}

impl Ended {
    /// An app that ran without a console before is started again, whatever came of the command:
    /// who ended it owes that. Once the command `did` what it was to do, there is something to
    /// send. So the app is started too if none ran and it starts with Windows. Else this says
    /// how to start it.
    pub(crate) fn again(self, outside: &Outside, home: &Home, did: bool) {
        drop(self.held);
        let in_background = self.was == Some(App::Background);
        if in_background || did && self.was.is_none() && starts_with_windows(home) {
            begin(outside, home);
        } else if did {
            outside.console.say(TO_BEGIN);
        }
    }
}

/// Ends the running app of this Windows account, if there is one, and says
/// so. `None` when it did not end in time, and when another command is at work.
/// That one is named only where this command `needs` to be alone.
pub(crate) fn end_running(outside: &Outside, home: &Home, needs: bool) -> Option<Ended> {
    let say = |text: &str| outside.console.say(text);
    let was = home.running_app();
    let ended = match home.keep_apps_out() {
        Ok(Some(held)) => return Some(Ended { held, was: None }),
        Ok(None) if home.running_app().is_none() => {
            if needs {
                say(BUSY);
            }
            return None;
        }
        Ok(None) => {
            say("CCOmem is running for this Windows account. It is ended first.");
            end(outside, home, ENDING)
        }
        Err(error) => Err(error),
    };
    match ended {
        Ok(Some(held)) => {
            say("It has ended.");
            Some(Ended { held, was })
        }
        Ok(None) => {
            say("It did not end in time.");
            None
        }
        Err(error) => {
            say(&format!("{error}."));
            None
        }
    }
}

/// `ccomem start`: makes sure that the reader runs, and starts the app
/// without a window unless one runs already.
pub(crate) fn start(outside: &Outside, home: &Home) -> bool {
    let say = |text: &str| outside.console.say(text);
    let linked = match home.link() {
        Ok(link) => link.is_some(),
        Err(error) => {
            say(&format!("{error}."));
            return false;
        }
    };
    if !linked && home_assistant::target(home).is_none() {
        say(NOTHING_TO_DO);
        return false;
    }
    // The connection is held until the app has its own, so that a reader
    // that ends without one stays.
    let _reader = match ensure::reader(outside, true) {
        Ok(reader) => reader,
        Err(why) => {
            say(&why.to_string());
            return false;
        }
    };
    if home.running_app().is_some() {
        say(RUNS_ALREADY);
        return true;
    }
    begin(outside, home)
}

/// Starts the app without a window, and waits until it has begun.
fn begin(outside: &Outside, home: &Home) -> bool {
    let say = |text: &str| outside.console.say(text);
    if let Err(error) = outside.programs.start_app() {
        say(&format!(
            "CCOmem could not be started in the background: {error}."
        ));
        return false;
    }
    let started = outside.clock.running();
    while home.running_app().is_none() {
        if outside.clock.running().saturating_sub(started) >= BEGINNING {
            say(DID_NOT_START);
            return false;
        }
        outside.clock.wait(LOOK);
    }
    say(IN_BACKGROUND);
    true
}
