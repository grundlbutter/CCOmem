//! The headline of the page "Status": the first thing that is in the way, or that all is well.
//! [`State::of`] holds the order of all states, and [`headline`] the words of each.
//!
//! What the person can solve comes first. That no game runs comes last, just before "All good":
//! it is no fault, and it must not hide that somebody waits for an answer. "All good" is never
//! what is left over: it is said only when the last message was taken.

use super::ids::*;
use super::parts::{button, good, main_button, needs_you, problem, waits};
use super::words::{at, count, in_time, short, Clock};
use crate::looking::Nobody;
use crate::reader::Counts;
use crate::shown::{Came, GameReader, HomeAssistant, Life, LinkEnd, Shown};
use crate::state::{Choice, Trouble};
use ccomem_win_ui::{Button, Mark};

/// The first thing that is in the way, or that all is well: what stands at the top of the page
/// "Status".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Headline {
    pub mark: Mark,
    /// At most 60 characters, and never the name of a character: the icon says it too.
    pub text: String,
    /// The line under it, of at most 110 characters.
    pub line: String,
    /// What solves it, when one click can.
    pub button: Option<Button>,
}

/// How everything stands, in one word. The order here is the order in which they are looked
/// for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    InConsole,
    Starting,
    /// A file of the program cannot be read. Nothing is sent then.
    OwnFiles,
    /// The same for one that cannot be written.
    OwnFilesFull,
    NotAgreed,
    ReaderMissing,
    ReaderStranger,
    ReaderNotRunning,
    ReaderDoesNotStart,
    ReaderNoAnswer,
    NotLinked,
    EndedOnTheSite,
    LinkAgain,
    TooOld,
    UnknownBuild,
    /// The same, and the site has named a newer version of this program.
    UnknownBuildNewer,
    Refused,
    Stopped,
    Unreadable,
    /// So many characters wait for an answer, and none is sent.
    FirstWaits(usize),
    /// So many wait, and others are sent.
    Waits(usize),
    NoneAllowed,
    /// The same, and the person did not say no: the site keeps them away.
    KeptAway,
    NoAnswer,
    NotSecure,
    SiteWaits,
    NotUsable,
    NotUnderstood,
    NotFit,
    ClockAhead,
    /// The clock was ahead, and what was read then carries a time that is still to come.
    ClockCured(u64),
    FirstUpload,
    HomeAssistantKey,
    HomeAssistantFails,
    /// The game was not looked at yet.
    Looking,
    StartTheGame,
    WaitsForTheGame,
    NobodyInTheWorld,
    /// Somebody plays, and none of those that are allowed was seen here.
    AllowedNotSeen,
    Good(usize),
    FirstMessage,
    GoodAtHome,
    /// Nothing is sent, and nobody knows why.
    NotKnown,
}

impl State {
    /// The first of them that fits.
    pub fn of(shown: &Shown) -> State {
        let before = before_the_reader(shown).or_else(|| reader(shown.facts.reader));
        let link = shown.link.as_ref();
        let ended = link.and_then(|link| link.ended);
        before
            .or_else(|| {
                let nobody = link.is_none() && shown.home_assistant == HomeAssistant::Off;
                nobody.then_some(State::NotLinked)
            })
            .or(match ended {
                None => None,
                Some(LinkEnd::OnTheSite) => Some(State::EndedOnTheSite),
                Some(LinkEnd::NotConfirmed | LinkEnd::OutOfStep | LinkEnd::KeyGone) => {
                    Some(State::LinkAgain)
                }
                Some(LinkEnd::TooOld) => Some(State::TooOld),
            })
            .or_else(|| game(shown))
            .or_else(|| link.and_then(|_| site(shown)))
            .or_else(|| home_assistant(shown))
            .unwrap_or_else(|| calm(shown))
    }
}

fn before_the_reader(shown: &Shown) -> Option<State> {
    match shown.life {
        Life::InConsole => return Some(State::InConsole),
        Life::Starting => return Some(State::Starting),
        Life::Going => {}
    }
    if let Some(error) = shown.trouble.or(shown.facts.trouble) {
        return Some(match error.trouble {
            Trouble::Read | Trouble::Broken => State::OwnFiles,
            Trouble::Write | Trouble::Remove => State::OwnFilesFull,
        });
    }
    (!shown.agreed).then_some(State::NotAgreed)
}

fn reader(reader: GameReader) -> Option<State> {
    match reader {
        GameReader::Missing => Some(State::ReaderMissing),
        GameReader::AnotherProgram => Some(State::ReaderStranger),
        GameReader::NotRunning => Some(State::ReaderNotRunning),
        GameReader::DoesNotStart => Some(State::ReaderDoesNotStart),
        GameReader::NoAnswer => Some(State::ReaderNoAnswer),
        GameReader::NotAsked | GameReader::Looking | GameReader::Running => None,
    }
}

/// Why a window of the game is not read.
fn game(shown: &Shown) -> Option<State> {
    let why = Nobody::not_read(shown.facts.game.as_ref()?)?;
    match why {
        Nobody::UnknownBuild if shown.facts.newest.is_some() => Some(State::UnknownBuildNewer),
        Nobody::UnknownBuild => Some(State::UnknownBuild),
        Nobody::Refused => Some(State::Refused),
        Nobody::Stopped => Some(State::Stopped),
        Nobody::Unreadable => Some(State::Unreadable),
        Nobody::NoClient | Nobody::NotInWorld | Nobody::NotSaid => None,
    }
}

/// How many characters there are for which the person chose this, or still has to choose.
pub fn chosen(shown: &Shown, choice: Choice) -> usize {
    let all = shown.characters.iter();
    all.filter(|one| one.choice == choice).count()
}

/// What keeps the characters from the site. There is a link, and it stands.
fn site(shown: &Shown) -> Option<State> {
    let (sent, waiting) = (chosen(shown, Choice::Send), chosen(shown, Choice::NotAsked));
    match (sent, waiting) {
        (0, 0) if shown.characters.is_empty() => None,
        (0, 0) if chosen(shown, Choice::Never) == 0 => Some(State::KeptAway),
        (0, 0) => Some(State::NoneAllowed),
        (0, waiting) => Some(State::FirstWaits(waiting)),
        (_, 0) => uploads(shown),
        (_, waiting) => Some(State::Waits(waiting)),
    }
}

/// Why the characters that are allowed do not get through to the site, or that they are about to.
fn uploads(shown: &Shown) -> Option<State> {
    let upload = &shown.facts.upload;
    let later = upload.later.filter(|&later| later > shown.now);
    match (upload.came, later) {
        (Came::NoAnswer { not_secure: false }, _) => Some(State::NoAnswer),
        (Came::NoAnswer { not_secure: true }, _) => Some(State::NotSecure),
        (Came::Wait, _) => Some(State::SiteWaits),
        (Came::NotUsable, _) => Some(State::NotUsable),
        (Came::NotUnderstood, _) => Some(State::NotUnderstood),
        (Came::NotFit, _) => Some(State::NotFit),
        (Came::Clock | Came::NoneYet, Some(later)) => Some(State::ClockCured(later)),
        (Came::Clock, None) => Some(State::ClockAhead),
        (Came::NoneYet, None) if allowed_and_seen(shown).next().is_some() => {
            Some(State::FirstUpload)
        }
        (Came::NoneYet | Came::Taken | Came::Ended, _) => None,
    }
}

/// The names of those that are sent, as far as they are known.
fn allowed_and_seen(shown: &Shown) -> impl Iterator<Item = &str> {
    let sent = shown.characters.iter();
    let sent = sent.filter(|one| one.choice == Choice::Send);
    sent.filter_map(|one| Some(one.seen.as_ref()?.name.as_str()))
}

fn home_assistant(shown: &Shown) -> Option<State> {
    match (&shown.home_assistant, shown.facts.tried) {
        (HomeAssistant::KeyNotRead, _) => Some(State::HomeAssistantKey),
        (HomeAssistant::On { .. }, Some(tried)) if !tried.taken() => {
            Some(State::HomeAssistantFails)
        }
        (HomeAssistant::On { .. } | HomeAssistant::Off, _) => None,
    }
}

/// Nothing is in the way.
fn calm(shown: &Shown) -> State {
    if shown.facts.reader != GameReader::Running {
        return State::Looking;
    }
    if shown.facts.in_world.is_empty() {
        return match &shown.facts.game {
            None => State::Looking,
            Some(Counts { seen: 0, .. }) if shown.characters.is_empty() => State::StartTheGame,
            Some(Counts { seen: 0, .. }) => State::WaitsForTheGame,
            Some(_) => State::NobodyInTheWorld,
        };
    }
    if shown.link.is_none() {
        return match shown.facts.tried {
            Some(_) => State::GoodAtHome,
            None => State::FirstMessage,
        };
    }
    match (chosen(shown, Choice::Send), shown.facts.upload.came) {
        (0, _) => State::Looking,
        (sent, Came::Taken) => State::Good(sent),
        (_, Came::NoneYet) => State::AllowedNotSeen,
        _ => State::NotKnown,
    }
}

/// The one headline that fits how everything stands. `clock` gives the hours of this PC.
pub fn headline(shown: &Shown, clock: Clock) -> Headline {
    let state = State::of(shown);
    let (mark, text, line, button) = match state {
        State::InConsole => (
            needs_you(),
            "CCOmem already runs in a console window".into(),
            "That is a window with white text on black. Close it, then open CCOmem again.".into(),
            Some(button(QUIT, "Close")),
        ),
        State::Starting | State::Looking => (
            waits(),
            "One moment: CCOmem is looking".into(),
            "This takes up to 15 seconds after the start.".into(),
            None,
        ),
        State::OwnFiles => (
            needs_you(),
            "CCOmem cannot read its own files".into(),
            "So nothing is sent. Restart the PC. If this stays, please send a report.".into(),
            report(),
        ),
        State::OwnFilesFull => (
            needs_you(),
            "CCOmem cannot write its own files".into(),
            "So nothing is sent. Is the disk full? If not, restart the PC. If this stays, send a \
             report."
                .into(),
            report(),
        ),
        State::NotAgreed => (
            needs_you(),
            "First read what happens with your data".into(),
            match shown.others_read {
                Some(true) => {
                    "CCOmem sends nothing before that. Another program on this PC may already read \
                     the game through it."
                }
                Some(false) | None => {
                    "CCOmem reads and sends nothing before you have read the notice and clicked I \
                     agree."
                }
            }
            .into(),
            Some(main_button(READ_NOTICE, "Read the notice")),
        ),
        State::ReaderMissing => (
            needs_you(),
            "A part of CCOmem is missing: the game reader".into(),
            "It looks at the game for CCOmem. A virus scanner may have removed it. Setup puts it \
             back."
                .into(),
            repair(),
        ),
        State::ReaderStranger => (
            needs_you(),
            "Another program answers for the game reader".into(),
            "Nothing is read or sent. Restart the PC. If it stays so, an administrator has to \
             find that program."
                .into(),
            None,
        ),
        State::ReaderNotRunning => (
            needs_you(),
            "The game reader is not running".into(),
            "It is the part of CCOmem that looks at the game. Nothing new is read until it runs."
                .into(),
            Some(main_button(START_READER, "Start it")),
        ),
        State::ReaderDoesNotStart => (
            needs_you(),
            "The game reader does not start".into(),
            "Restart this PC. If it still does not start then, repair CCOmem. Your link stays."
                .into(),
            repair(),
        ),
        State::ReaderNoAnswer => (
            needs_you(),
            "The game reader gives no answer that CCOmem can use".into(),
            "Restart this PC. If this stays, repair CCOmem. Your link stays.".into(),
            repair(),
        ),
        State::NotLinked => (
            needs_you(),
            "This PC is not linked to your account yet".into(),
            format!(
                "Nothing is sent before that. Your browser opens, you sign in to {} and click \
                 Link.",
                host(shown)
            ),
            Some(main_button(LINK, "Link this PC")),
        ),
        State::EndedOnTheSite => (
            needs_you(),
            "The link of this PC was ended on the site".into(),
            "You or an admin did that there. Link this PC again, then choose your characters once \
             more."
                .into(),
            Some(main_button(LINK, "Link this PC again")),
        ),
        State::LinkAgain => (
            needs_you(),
            "This PC has to be linked again".into(),
            "The old link does not work any more. After linking, choose your characters once more."
                .into(),
            Some(main_button(LINK, "Link this PC again")),
        ),
        State::TooOld => (
            needs_you(),
            "This CCOmem is too old for the site".into(),
            "Nothing goes to the site. Get the new CCOmem and install it over this one. Your link \
             stays."
                .into(),
            where_to_get(),
        ),
        State::UnknownBuild => (
            needs_you(),
            UNKNOWN_BUILD.into(),
            "The game was updated, and this CCOmem cannot read the new one. A report helps to make \
             a CCOmem that can."
                .into(),
            report(),
        ),
        State::UnknownBuildNewer => (
            needs_you(),
            UNKNOWN_BUILD.into(),
            "There is a new CCOmem that may know it. Install it over this one. Your link stays."
                .into(),
            where_to_get(),
        ),
        State::Refused => (
            needs_you(),
            "Windows does not let CCOmem look at the game".into(),
            "Close the game and start it again. If this stays, restart the PC.".into(),
            None,
        ),
        State::Stopped => (
            needs_you(),
            "CCOmem stopped reading this game window".into(),
            "Two things in it did not fit together, so it reads no more of it. Close the game and \
             start it again."
                .into(),
            None,
        ),
        State::Unreadable => (
            needs_you(),
            "CCOmem cannot read the game yet".into(),
            "Enter the world with a character and wait a minute. If this stays, start the game \
             again."
                .into(),
            None,
        ),
        State::FirstWaits(waiting) => (
            needs_you(),
            "Nothing goes to the site yet: choose your characters".into(),
            match waiting {
                1 => format!(
                    "CCOmem found {}. Nothing of it goes to the site before you say yes.",
                    who_waits(shown)
                ),
                _ => format!(
                    "CCOmem found {waiting} characters. Nothing of them goes to the site before \
                     you say yes."
                ),
            },
            choose(),
        ),
        State::Waits(1) => (
            needs_you(),
            "A new character waits for your answer".into(),
            format!(
                "{} does not go to the site before you say yes. {}",
                who_waits(shown),
                the_others(shown)
            ),
            choose(),
        ),
        State::Waits(waiting) => (
            needs_you(),
            format!("{waiting} new characters wait for your answer"),
            format!(
                "They do not go to the site before you say yes. {}",
                the_others(shown)
            ),
            choose(),
        ),
        State::NoneAllowed => (
            needs_you(),
            NONE_SENT.into(),
            "You said no to all of them. You can change that at any time.".into(),
            choose(),
        ),
        State::KeptAway => (
            needs_you(),
            NONE_SENT.into(),
            "The site keeps them away, usually because you deleted them there. You can change \
             that."
                .into(),
            choose(),
        ),
        State::NoAnswer => (
            problem(),
            NO_ANSWER.into(),
            format!("Is this PC online? {} Nothing is lost.", tries_again(shown)),
            None,
        ),
        State::NotSecure => (
            problem(),
            NO_ANSWER.into(),
            format!(
                "Is this PC online, and is its clock right? {}",
                tries_again(shown)
            ),
            None,
        ),
        State::SiteWaits => (
            waits(),
            "The site asked CCOmem to wait".into(),
            format!(
                "You have nothing to do. It goes on by itself {}. Nothing is lost.",
                goes_on(shown, clock)
            ),
            None,
        ),
        State::NotUsable => (
            problem(),
            "The site could not use the last upload".into(),
            "That is a fault in CCOmem or on the site, not yours. Please send a report.".into(),
            report(),
        ),
        State::NotUnderstood => (
            problem(),
            "The site gave an answer that CCOmem does not know".into(),
            "CCOmem tries again by itself. If this stays, please send a report.".into(),
            report(),
        ),
        State::NotFit => (
            problem(),
            "CCOmem cannot send what it has read".into(),
            "Nothing of it left this PC. That is a fault in CCOmem, not yours. Please send a \
             report."
                .into(),
            report(),
        ),
        State::ClockAhead => (
            needs_you(),
            "The time on this PC is wrong".into(),
            "The clock may look right while the time zone is wrong. Set both, then wait about a \
             minute."
                .into(),
            Some(main_button(TIME_SETTINGS, "Open the time settings")),
        ),
        State::ClockCured(later) => (
            waits(),
            match at(shown.now, later, clock) {
                Some(time) => format!("The clock is right again: sending waits until {time}"),
                None => "The clock is right again: sending waits a little".into(),
            },
            "What was read before carries a later time, and the site takes it only then. You have \
             nothing to do."
                .into(),
            None,
        ),
        State::FirstUpload => (
            waits(),
            "Almost there: the first upload is on its way".into(),
            format!(
                "It goes out within about a minute. Then you find {} on the site, under My data.",
                match (allowed_and_seen(shown).next(), chosen(shown, Choice::Send)) {
                    (Some(name), 1) => short(name),
                    _ => "your characters".into(),
                }
            ),
            None,
        ),
        State::HomeAssistantKey => (
            needs_you(),
            NOT_AT_HOME.into(),
            "The key for it cannot be read on this PC. Give CCOmem the key once more.".into(),
            look_at_home_assistant(),
        ),
        State::HomeAssistantFails => (
            needs_you(),
            NOT_AT_HOME.into(),
            "It did not take the last message. CCOmem tries again by itself.".into(),
            look_at_home_assistant(),
        ),
        State::StartTheGame => (
            waits(),
            "Ready. Now start the game".into(),
            match shown.link {
                Some(_) => {
                    "Enter the world with a character. CCOmem then asks you here whether it may \
                     be sent."
                }
                None => "Enter the world with a character. Your Home Assistant then shows it.",
            }
            .into(),
            None,
        ),
        State::WaitsForTheGame => (
            waits(),
            "Ready: CCOmem waits for the game".into(),
            "Nothing is wrong. It goes on by itself as soon as you play.".into(),
            None,
        ),
        State::NobodyInTheWorld => (
            waits(),
            "The game is open, but nobody is in the world yet".into(),
            "Enter the world with a character. CCOmem sees it within about 15 seconds.".into(),
            None,
        ),
        State::AllowedNotSeen => (
            waits(),
            "Ready: CCOmem waits for a character that you allowed".into(),
            "None of them was seen here yet. Enter the world with one, and it is sent by itself."
                .into(),
            None,
        ),
        State::Good(sent) => (
            good(),
            format!(
                "All good: {} being sent",
                count(sent as u64, "character is", "characters are")
            ),
            "About once a minute while you play, and only when something changed.".into(),
            Some(button(MY_DATA, "Open My data")),
        ),
        State::FirstMessage => (
            waits(),
            "Almost there: the first message is on its way".into(),
            "Your Home Assistant gets it within about a minute.".into(),
            None,
        ),
        State::GoodAtHome => (
            good(),
            "All good: Home Assistant gets your characters".into(),
            "This PC is not linked to the site, and Home Assistant does not need that.".into(),
            None,
        ),
        State::NotKnown => (
            problem(),
            "Nothing is sent at the moment".into(),
            "CCOmem does not know why. Please send a report.".into(),
            report(),
        ),
    };
    Headline {
        mark,
        text,
        line,
        button,
    }
}

const UNKNOWN_BUILD: &str = "CCOmem does not know this version of the game yet";
const NONE_SENT: &str = "None of your characters goes to the site";
const NO_ANSWER: &str = "The site did not answer";
const NOT_AT_HOME: &str = "Home Assistant does not get your characters";

// Enter does not press these: one writes over what the person copied last, the other starts
// another program.
fn report() -> Option<Button> {
    Some(button(COPY_REPORT, "Copy for a report"))
}

fn repair() -> Option<Button> {
    Some(button(REPAIR, "Repair CCOmem"))
}

fn where_to_get() -> Option<Button> {
    Some(main_button(WHERE_TO_GET, "Where to get it"))
}

fn choose() -> Option<Button> {
    Some(main_button(CHOOSE, "Choose characters"))
}

fn look_at_home_assistant() -> Option<Button> {
    Some(main_button(
        LOOK_AT_HOME_ASSISTANT,
        "Look at Home Assistant",
    ))
}

/// The host of the site, where it is short enough for a line.
fn host(shown: &Shown) -> &str {
    match shown.site.len() {
        1..=30 => &shown.site,
        _ => "the site",
    }
}

/// What becomes of those that are allowed while a new one waits. Nothing else on the page says
/// it as long as nobody has answered.
fn the_others(shown: &Shown) -> &'static str {
    match uploads(shown) {
        // What cures itself is no trouble.
        None | Some(State::FirstUpload | State::SiteWaits | State::ClockCured(_)) => {
            "Your other characters go on as before."
        }
        Some(_) => "The others do not get through: see Last upload.",
    }
}

/// The name of the first character that waits.
fn who_waits(shown: &Shown) -> String {
    let mut waiting = shown.characters.iter();
    let one = waiting.find(|one| one.choice == Choice::NotAsked);
    let name = one.and_then(|one| one.seen.as_ref());
    name.map_or_else(|| "a character".into(), |seen| short(&seen.name))
}

fn tries_again(shown: &Shown) -> String {
    match shown.facts.upload.next.filter(|&next| next > shown.now) {
        Some(next) => format!("CCOmem tries again by itself {}.", in_time(shown.now, next)),
        None => "CCOmem tries again by itself.".into(),
    }
}

fn goes_on(shown: &Shown, clock: Clock) -> String {
    match shown.facts.upload.next.filter(|&next| next > shown.now) {
        Some(next) => match at(shown.now, next, clock) {
            Some(time) => format!("at {time}"),
            None => in_time(shown.now, next),
        },
        None => "in a moment".into(),
    }
}
