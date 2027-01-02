//! What a person asks the program for in its window, done on threads of its own: one for a link
//! that is being made, and one for the short jobs. The window asks with [`Jobs::ask`] and never
//! waits.
//!
//! None of it is there yet, and nothing calls it. Package C puts the real one in its place.

use crate::ensure::NoReader;
use crate::link::{NotLinked, Unlinked};
use crate::program::Start;
use crate::programs::Setup;
use crate::show::NoPreview;
use crate::state::StateError;
use crate::supervisor::Supervisor;
use ccomem_ha::{OffOutcome, SetupOutcome, TestOutcome};
use ccomem_notice::Answer;
use ccomem_win_ui::Wake;
use ccomem_win_user::Error;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Keep the answer to the notice.
    Agree(Answer),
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
    /// How to add the integration to Home Assistant.
    HomeAssistantHelp,
    /// Windows' own page for the time.
    TimeSettings,
}

/// What came of a short job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// It is done, and there is nothing to say of it.
    Kept,
    /// The answer belongs to a link that is not there any more. Nothing was changed.
    OtherLink,
    /// A file could not be used.
    File(StateError),
    /// This PC was unlinked.
    Unlinked(Unlinked),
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
    /// A report: no names, no addresses, no ids and no keys.
    Report(String),
    /// Windows refused something.
    Windows(Error),
}

/// How far a link that is being made has come.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
        /// The address of the page, where no browser could be opened.
        address: Option<String>,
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
    Ended(Result<(), NotLinked>),
}

/// The threads that do the jobs.
pub struct Jobs {
    /// What a job uses, for package C. Until then nobody reads it.
    _parts: (Start, Arc<Supervisor>, Wake),
}

impl Jobs {
    /// Starts the threads. `wake` is used whenever a job or a link came further.
    pub fn start(start: Start, loops: Arc<Supervisor>, wake: Wake) -> Jobs {
        Jobs {
            _parts: (start, loops, wake),
        }
    }

    /// Has a job done. `false` when it was not taken, because another one is at work. A wish to
    /// stop is always taken.
    pub fn ask(&self, job: Job) -> bool {
        let _package_c = job;
        false
    }

    /// Whether a short job is at work.
    pub fn busy(&self) -> bool {
        false
    }

    /// How far the link has come.
    pub fn linking(&self) -> Linking {
        Linking::No
    }

    /// What came of the jobs since this was asked last, in their order.
    pub fn done(&self) -> Vec<Done> {
        Vec::new()
    }

    /// Lets a link that is being made go, and waits for no job.
    pub fn end(&self) {}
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
