//! What came of a job, in a sentence: what happened, whether that is bad, and what to do now.

use super::parts::{good, needs_you, problem, row, waits};
use crate::ensure::NoReader;
use crate::link::Unlinked;
use crate::programs::Setup;
use crate::proto;
use crate::show::NoPreview;
use crate::state::{StateError, Trouble};
use ccomem_ha::{BadAddress, OffOutcome, SetupOutcome, TestOutcome, Verdict, USUAL_ADDRESS};
use ccomem_ports::WebFailure;
use ccomem_win_ui::Part;
use ccomem_win_user::Error;

fn well(text: impl Into<String>) -> Part {
    row(good(), text, None)
}

fn to_do(text: impl Into<String>) -> Part {
    row(needs_you(), text, None)
}

fn wrong(text: impl Into<String>) -> Part {
    row(problem(), text, None)
}

pub fn busy() -> Part {
    to_do(
        "CCOmem is still busy with something else. Is a window of its setup open? Then answer \
         that one first. If not, try again in a moment.",
    )
}

pub fn other_link() -> Part {
    to_do(
        "That belonged to a link that is not there any more. Nothing was changed. Look at the \
         page Status.",
    )
}

pub fn other_site() -> Part {
    to_do("The site in use is another one now, so nothing was kept. Read the notice once more.")
}

pub fn not_agreed() -> Part {
    to_do("Nothing was done: you have not agreed to the notice yet. It is on the page Status.")
}

pub fn no_page() -> Part {
    to_do("There is no page for that yet. Ask the person who gave you CCOmem.")
}

/// The person said yes to a character that the reader keeps away, and it could not be told.
pub fn stays_away() -> Part {
    to_do(
        "Your yes was not kept: the game reader could not be told to read this character again. \
         Look at the page Status, then tick it here once more.",
    )
}

pub fn file(error: StateError) -> Part {
    to_do(match error.trouble {
        Trouble::Write | Trouble::Remove => {
            "CCOmem could not write one of its own files, so nothing was changed. Is the disk \
             full? If not, restart the PC and try again."
        }
        Trouble::Read | Trouble::Broken => {
            "CCOmem cannot read one of its own files, so nothing was changed. Restart the PC and \
             try again."
        }
    })
}

pub fn unlinked(came: Unlinked) -> Part {
    if came.left.is_some() {
        return to_do(
            "Nothing is sent to the site any more, but something of the link could not be removed \
             from this PC. Restart the PC, then click Unlink this PC once more.",
        );
    }
    match came.told {
        true => well("This PC is unlinked. Nothing is sent to the site any more."),
        false => to_do(
            "This PC is unlinked, and nothing goes to the site any more. The site could not be \
             told. If this PC still stands there under My data, Options, unlink it there.",
        ),
    }
}

pub fn not_asked() -> Part {
    wrong(
        "Windows could not show the question, so this PC is still linked. Restart the PC and try \
         again.",
    )
}

/// The link before this one was ended because this PC is linked again. `None` when there is
/// nothing that the person has to do.
pub fn old_link_off(came: Unlinked) -> Option<Part> {
    if came.left.is_some() {
        return Some(to_do(
            "Something of the old link could not be removed from this PC. Nothing is sent for it \
             any more.",
        ));
    }
    (!came.told).then(|| {
        to_do(
            "The old link of this PC is off, but the site could not be told. If this PC stands \
             twice under My data, Options, unlink the older one there.",
        )
    })
}

pub fn no_preview(why: NoPreview) -> Part {
    match why {
        NoPreview::NotLinked => other_link(),
        NoPreview::File(error) => file(error),
        NoPreview::NotFit(_) => wrong(
            "CCOmem cannot make of it what the site takes, so nothing of it can be sent. That is \
             a fault in CCOmem, not yours. Please send a report: page Log.",
        ),
        NoPreview::NotKnown => to_do(
            "CCOmem does not know this character at the moment. Enter the world with it, then \
             try again.",
        ),
        NoPreview::Reader(why) => no_reader(why),
    }
}

/// Nothing could be shown, for there is nothing.
pub fn nothing_to_show(of_last: bool) -> Part {
    well(match of_last {
        true => "Nothing is kept of the last upload.",
        false => "There is nothing of it to send at the moment.",
    })
}

fn no_reader(why: NoReader) -> Part {
    to_do(match why {
        NoReader::NotInstalled => {
            "The game reader is not on this PC. Start the setup file of CCOmem once more: it puts \
             it back."
        }
        NoReader::Declined => {
            "The game reader was not started: Windows got no permission. Click Start it once \
             more, and answer Windows with Yes."
        }
        NoReader::Failed(_) | NoReader::NotRunning | NoReader::NotStarted(_) => {
            "The game reader did not start. Restart this PC. If this stays, start the setup file \
             of CCOmem once more."
        }
    })
}

pub fn reader(came: Result<(), NoReader>) -> Part {
    match came {
        Ok(()) => well("The game reader runs."),
        Err(why) => no_reader(why),
    }
}

/// Setup is at work in windows of its own. It ends this program itself, after the person's yes.
pub fn setup_is_open(removes: bool) -> Part {
    let text = match removes {
        true => {
            "Setup asks you in a window of its own. Nothing is removed before you click Remove \
             there."
        }
        false => {
            "Setup opens in a window of its own. Go through it once more: it puts the missing \
             part back. Your link stays."
        }
    };
    row(waits(), text, None)
}

/// Setup was to repair or to remove the program. Who clicks Cancel there has changed nothing,
/// and this program goes on. `None` when there is nothing left to go on with.
pub fn setup(came: Setup, removes: bool) -> Option<Part> {
    let by_windows = "Open Windows' Settings, Apps, Installed apps, and uninstall CCOmem there.";
    Some(match (came, removes) {
        (Setup::Opened, _) | (Setup::Ended(0), true) => return None,
        (Setup::Ended(0), false) => well("CCOmem is repaired."),
        (Setup::Ended(CANCELLED), _) => well("Nothing was changed."),
        (_, true) => to_do(format!("CCOmem was not removed. {by_windows}")),
        (Setup::NotThere, false) => to_do(
            "Setup is not on this PC any more. Start the setup file with which you installed \
             CCOmem once more. Your link stays.",
        ),
        (Setup::Ended(_), false) => to_do(
            "CCOmem was not repaired. Start the setup file with which you installed CCOmem once \
             more. Your link stays.",
        ),
    })
}

/// Setup is at work on what other programs may read. Its question stands in front of all
/// windows, but Windows' own question may wait on the taskbar.
pub fn setup_asks(on: bool) -> Part {
    let text = match on {
        true => {
            "CCOmem asks you now in a window of its own, and after that Windows does. If you see \
             neither, look for a flashing shield on the taskbar."
        }
        false => {
            "Windows asks you now whether CCOmem may change this. If you do not see it, look for a \
             flashing shield on the taskbar."
        }
    };
    row(waits(), text, None)
}

/// What came of that. Setup says it in a window of its own, and the page shows how it stands
/// now, so there is nothing more to say when it went well.
pub fn others_read(came: Setup) -> Option<Part> {
    Some(match came {
        Setup::Ended(0) | Setup::Opened => return None,
        Setup::Ended(CANCELLED) => well("Nothing was changed."),
        Setup::Ended(AT_NEXT_START) => to_do(
            "What stands below holds from the next start of the game reader on. One that runs \
             already goes on as before. To end it, quit CCOmem and every other program that reads \
             the game through it.",
        ),
        Setup::Ended(_) => to_do(
            "That did not go as it should. What stands below is how it is now. If that is not \
             what you want, restart this PC and try again.",
        ),
        Setup::NotThere => to_do(
            "Setup is not on this PC any more, so nothing was changed. Start the setup file with \
             which you installed CCOmem once more. Your link stays.",
        ),
    })
}

/// Setup's number for a person who did not want it after all.
const CANCELLED: u32 = 1;

/// Its number when there is no service of the reader that it could start again.
const AT_NEXT_START: u32 = 52;

pub fn windows(_: Error) -> Part {
    to_do("Windows did not do that. Nothing was changed. Try again, or restart the PC first.")
}

pub fn copied(done: bool) -> Part {
    match done {
        true => well("Copied. Paste it into a message to the person who gave you CCOmem."),
        false => not_copied(),
    }
}

pub fn address_copied(done: bool) -> Part {
    match done {
        true => well("Copied. Paste it into the address line of your browser on this PC."),
        false => not_copied(),
    }
}

fn not_copied() -> Part {
    to_do("Another program holds what is copied at the moment. Try again.")
}

/// `looks`: whether CCOmem looks at the game at all.
pub fn looks_again(looks: bool) -> Part {
    let text = match looks {
        true => "CCOmem looks at the game once more. What it finds stands on the page Status.",
        false => "CCOmem does not look at the game yet. What is missing stands on the page Status.",
    };
    row(waits(), text, None)
}

pub fn no_notice() -> Part {
    to_do("Windows could not show the notice. Try again, or restart the PC first.")
}

pub fn missing_key() -> Part {
    to_do("Put in the address and the key first.")
}

/// What came of "Connect". `address` is what stood in the field, without a key.
pub fn connected(came: &SetupOutcome, address: &str) -> Part {
    match came {
        SetupOutcome::Connected => well(
            "Home Assistant is connected. Your characters appear there with the first message.",
        ),
        SetupOutcome::Ended => missing_key(),
        SetupOutcome::BadAddress(why) => to_do(bad_address(*why)),
        SetupOutcome::BadKey => to_do(
            "That is not the key. It has at least 16 letters and digits. Copy it again. It is not \
             your password.",
        ),
        SetupOutcome::FromOutside => to_do(FROM_OUTSIDE),
        SetupOutcome::NotTaken(verdict) => answered(verdict, address),
        SetupOutcome::NoAnswer(failure) => no_answer(*failure, address),
        SetupOutcome::NotSaved(_) => to_do(
            "The connection works, but CCOmem could not keep it. Is the disk full? If not, \
             restart the PC and try again.",
        ),
    }
}

fn bad_address(why: BadAddress) -> String {
    let as_this = format!("It looks like this: {USUAL_ADDRESS}");
    match why {
        BadAddress::NoScheme | BadAddress::BadHost | BadAddress::Path => {
            format!("CCOmem cannot use that address. {as_this}")
        }
        BadAddress::UserPart => {
            format!("There is a name or a password in that address. Leave it out. {as_this}")
        }
        BadAddress::BadPort => {
            format!("The number at the end of that address is not right. {as_this}")
        }
        BadAddress::NeedsHttps => format!(
            "That is an address for outside, and it does not start with https://. Use the address \
             that you use at home. {as_this}"
        ),
    }
}

fn answered(verdict: &Verdict, address: &str) -> Part {
    match verdict {
        Verdict::Taken => well("Home Assistant took the test message. The connection works."),
        // Home Assistant gives the same answer to a wrong key and to a message from outside.
        Verdict::SomethingElseAnswered if is_outside(address) => to_do(FROM_OUTSIDE),
        Verdict::SomethingElseAnswered => to_do(
            "Home Assistant answered, but it does not know this key. Copy it again. It is not \
             your password.",
        ),
        Verdict::Refused(_) => to_do(
            "Home Assistant did not take the message. Update the Classic Conquer integration \
             there, then try again.",
        ),
        Verdict::Fault => to_do(
            "Home Assistant has a fault at the moment. Maybe it is still starting. Try again in a \
             minute.",
        ),
        Verdict::Other(_) => to_do(NOT_HOME_ASSISTANT),
    }
}

const FROM_OUTSIDE: &str =
    "Something answered, but it did not take the message. Use the address that you use at home, \
     not the one for outside. If it is that one, copy the key again.";

const NOT_HOME_ASSISTANT: &str =
    "Something answered there that is not Home Assistant. Look at the address once more, also at \
     the number at its end.";

fn no_answer(failure: WebFailure, address: &str) -> Part {
    match failure {
        WebFailure::TooLarge => to_do(NOT_HOME_ASSISTANT),
        WebFailure::NoConnection | WebFailure::TimedOut | WebFailure::Other => to_do(format!(
            "Nothing answered at {}. Is Home Assistant switched on? If it is, try its number, \
             such as http://192.168.1.20:8123.",
            proto::shown(address)
        )),
    }
}

/// Whether an address looks like one for outside of the person's home.
fn is_outside(address: &str) -> bool {
    // With http:// only an address at home is taken, and that one is not outside.
    let rest = address
        .trim()
        .split_once("://")
        .map_or(address, |(_, rest)| rest);
    ccomem_ha::HaAddress::parse(&format!("http://{rest}")) == Err(BadAddress::NeedsHttps)
}

pub fn tested(came: &TestOutcome, address: &str) -> Part {
    match came {
        TestOutcome::NotSetUp => to_do("Home Assistant is not set up. Nothing was sent."),
        TestOutcome::NotRead(_) => to_do(
            "The key cannot be read on this PC, so nothing was sent. Click Change and put it in \
             once more.",
        ),
        TestOutcome::Answered(verdict) => answered(verdict, address),
        TestOutcome::NoAnswer(failure) => no_answer(*failure, address),
    }
}

pub fn turned_off(came: OffOutcome) -> Part {
    match came {
        OffOutcome::Off => well(
            "Home Assistant is off. Nothing goes there any more, and its key was removed from \
             this PC.",
        ),
        OffOutcome::NotRemoved(_) => to_do(
            "Something of it could not be removed from this PC, so Home Assistant may still get \
             messages. Restart the PC, then click Turn off once more.",
        ),
    }
}
