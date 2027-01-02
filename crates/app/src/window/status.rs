//! The page "Status": the headline, and below it one row for each thing that has to be right.

use super::headline::{chosen, headline, State};
use super::ids::*;
use super::parts::{button, dim, good, mark, needs_you, not_yet, problem, row, waits};
use super::words::{ago, count, names, Clock};
use crate::looking::Nobody;
use crate::reader::Counts;
use crate::shown::{Came, Character, GameReader, HomeAssistant, LinkEnd, Linked, Shown};
use crate::state::Choice;
use ccomem_win_ui::{Button, Look, Mark, Part, Sign};
use ccomem_win_user::SignIn;

/// The whole page. `note` says what came of what the person did here last.
pub fn page(shown: &Shown, clock: Clock, note: Option<Part>) -> Vec<Part> {
    let head = headline(shown, clock);
    // A button that the headline has is not there a second time.
    let taken = head.button.as_ref().map(|button| button.id);
    let offer = |control, words: &str| {
        let button = button(control, words);
        (Some(button.id) != taken).then_some(button)
    };
    let mut parts = vec![
        Part::Row {
            mark: head.mark,
            look: Look::Large,
            text: head.text,
            button: head.button,
        },
        dim(head.line),
    ];
    parts.extend(note);
    if matches!(
        State::of(shown),
        State::InConsole | State::Starting | State::NotAgreed
    ) {
        // Nobody was asked, so nothing is known.
        return parts;
    }
    parts.extend(newer(shown, &offer));
    if let Some(link) = &shown.link {
        parts.push(linked(link, &offer));
    } else if shown.home_assistant != HomeAssistant::Off {
        let button = offer(LINK, "Link this PC");
        let text = format!("This PC is not linked to an account at {}", shown.site);
        parts.push(row(not_yet(), text, button));
    }
    if shown.link.is_some() || shown.home_assistant != HomeAssistant::Off {
        parts.extend(reader(shown.facts.reader));
        parts.extend(game(shown));
    }
    if shown.link.as_ref().is_some_and(stands) {
        parts.extend(characters(shown, &offer));
    }
    parts.extend(warehouses(shown));
    if shown.link.is_some() {
        parts.push(upload(shown, &offer));
    }
    parts.extend(home_assistant(shown, &offer));
    if shown.others_read == Some(true) {
        // No fault, and nothing that is still to come: the person wanted it so.
        let text = "Other programs on this PC can read the game through CCOmem";
        let button = offer(LOOK_AT_SETTINGS, "Settings");
        parts.push(row(mark(Sign::Nothing, "On"), text, button));
    }
    if matches!(shown.sign_in, Some(SignIn::Off | SignIn::OffInTaskManager)) {
        let text = "CCOmem does not start with Windows. Open it before you play, or change that \
                    under Settings.";
        parts.push(row(mark(Sign::Waiting, "Off"), text, None));
    }
    parts
}

type Offer<'a> = &'a dyn Fn(u16, &str) -> Option<Button>;

/// Whether what the person chose for this link still counts.
pub fn stands(link: &Linked) -> bool {
    matches!(link.ended, None | Some(LinkEnd::TooOld))
}

fn newer(shown: &Shown, offer: Offer) -> Option<Part> {
    let newest = shown.facts.newest.as_deref()?;
    let text =
        format!("There is a newer CCOmem ({newest}). Install it over this one: your link stays.");
    let mark = mark(Sign::Waiting, "New");
    Some(row(mark, text, offer(WHERE_TO_GET, "Where to get it")))
}

fn linked(link: &Linked, offer: Offer) -> Part {
    let account = account(link);
    if stands(link) {
        let text = format!("This PC is linked to {account}");
        return row(good(), text, offer(MY_DATA, "Open My data"));
    }
    let text = format!("The link of this PC to {account} is over");
    row(needs_you(), text, None)
}

/// "the account delta at cco.ccoverwatch.com". It stands only where a text is drawn as it is.
pub fn account(link: &Linked) -> String {
    format!("the account {} at {}", link.account, link.site_name)
}

fn reader(reader: GameReader) -> Option<Part> {
    let (mark, text) = match reader {
        GameReader::Running => (
            good(),
            "The game reader is running (the part of CCOmem that looks at the game)",
        ),
        GameReader::Looking => (waits(), "The game reader is starting"),
        // The link is over, and nobody else gets anything.
        GameReader::NotAsked => return None,
        GameReader::Missing => (needs_you(), "The game reader is missing"),
        GameReader::NotRunning => (needs_you(), "The game reader is not running"),
        GameReader::DoesNotStart => (needs_you(), "The game reader does not start"),
        GameReader::AnotherProgram => (
            needs_you(),
            "Another program answers in the place of the game reader",
        ),
        GameReader::NoAnswer => (
            needs_you(),
            "The game reader gives no answer that CCOmem can use",
        ),
    };
    Some(row(mark, text, None))
}

/// What the reader sees. While it does not run, what it saw last says nothing.
fn seen_now(shown: &Shown) -> Option<&Counts> {
    let runs = shown.facts.reader == GameReader::Running;
    shown.facts.game.as_ref().filter(|_| runs)
}

fn game(shown: &Shown) -> Option<Part> {
    let counts = seen_now(shown)?;
    if counts.seen == 0 {
        return Some(row(not_yet(), "The game is not open", None));
    }
    let windows = count(counts.seen, "window", "windows");
    if Nobody::not_read(counts).is_some() {
        let text = match counts.seen {
            1 => "The game is open, and CCOmem cannot read it".to_owned(),
            _ => format!("The game is open: {windows}, and CCOmem cannot read all of them"),
        };
        return Some(row(problem(), text, None));
    }
    let playing: Vec<&str> = shown
        .characters
        .iter()
        .filter(|one| one.in_world)
        .filter_map(|one| Some(one.seen.as_ref()?.name.as_str()))
        .collect();
    let there = shown.facts.in_world.len().max(playing.len());
    let who = match (playing.len(), there) {
        (0, 0) => {
            return Some(row(
                waits(),
                format!("The game is open: {windows}, nobody is in the world yet"),
                None,
            ))
        }
        // One that the site keeps away has no name here.
        (known, all) if known < all => {
            let all = all as u64;
            format!(
                "{} in the world",
                count(all, "character is", "characters are")
            )
        }
        (1, _) => format!("{} is in the world", names(&playing)),
        _ => format!("{} are in the world", names(&playing)),
    };
    let text = format!("The game is open: {windows}, {who}");
    Some(row(good(), text, None))
}

fn characters(shown: &Shown, offer: Offer) -> Option<Part> {
    if shown.characters.is_empty() {
        return Some(row(not_yet(), "Characters: none was seen here yet", None));
    }
    let of = |choice| chosen(shown, choice);
    let (sent, waiting) = (of(Choice::Send), of(Choice::NotAsked));
    if waiting > 0 {
        let text = match waiting {
            1 => "1 new character: may it be sent?".to_owned(),
            _ => format!("{waiting} new characters: may they be sent?"),
        };
        return Some(row(needs_you(), text, offer(CHOOSE, "Choose")));
    }
    let others = of(Choice::Never) + of(Choice::Skipped);
    let too_old = |link: &Linked| link.ended == Some(LinkEnd::TooOld);
    // Home Assistant gets all of them, so this names the site.
    let (mark, text) = if shown.link.as_ref().is_some_and(too_old) {
        // The site takes nothing from this version, whatever the person allowed.
        let is = |number: usize| if number == 1 { "is" } else { "are" };
        let text = match (sent, others) {
            (sent, 0) => format!("Characters: {sent} {} allowed", is(sent)),
            (0, others) => format!("Characters: none is allowed, {others} {} not", is(others)),
            (sent, others) => format!(
                "Characters: {sent} {} allowed, {others} {} not",
                is(sent),
                is(others)
            ),
        };
        (not_yet(), text)
    } else {
        let goes = |number: usize| if number == 1 { "goes" } else { "go" };
        let does = |number: usize| if number == 1 { "does" } else { "do" };
        let text = match (sent, others) {
            (sent, 0) => format!("Characters: {sent} {} to the site", goes(sent)),
            (0, others) => format!(
                "Characters: none goes to the site, {others} {} not",
                does(others)
            ),
            (sent, others) => format!(
                "Characters: {sent} {} to the site, {others} {} not",
                goes(sent),
                does(others)
            ),
        };
        (if sent > 0 { good() } else { not_yet() }, text)
    };
    Some(row(mark, text, offer(CHOOSE, "Change")))
}

/// Until what stands there is known, somebody who looks for it on the site has to know why it
/// is not there.
fn warehouses(shown: &Shown) -> Option<Part> {
    let goes_somewhere = |one: &&Character| match shown.link {
        Some(_) => one.choice == Choice::Send,
        None => true,
    };
    let playing = shown.characters.iter().filter(|one| one.in_world);
    let missing = playing
        .filter(goes_somewhere)
        .filter_map(|one| one.seen.as_ref())
        .any(|seen| !seen.warehouses || !seen.banks);
    let counts = seen_now(shown).filter(|_| missing)?;
    let text = if counts.listening < counts.read {
        "Warehouses and banks: one moment, CCOmem is getting ready for them."
    } else {
        "Warehouses and banks: open each one once in the game. CCOmem sees what is in them only \
         then."
    };
    Some(row(waits(), text, None))
}

fn upload(shown: &Shown, offer: Offer) -> Part {
    let upload = &shown.facts.upload;
    let Some(time) = upload.time else {
        return row(not_yet(), "Last upload: none yet", None);
    };
    let (mark, came): (Mark, &str) = match upload.came {
        Came::NoneYet => return row(not_yet(), "Last upload: none yet", None),
        Came::Taken => (good(), "the site has it"),
        Came::NoAnswer { .. } => (problem(), "the site did not answer"),
        Came::NotUnderstood => (problem(), "the site's answer was not understood"),
        Came::Wait => (waits(), "the site asked to wait"),
        Came::NotUsable => (problem(), "the site could not use it"),
        Came::NotFit => (problem(), "it could not be sent"),
        Came::Clock => (
            problem(),
            "the site did not take it, for the time was wrong",
        ),
        Came::Ended => (problem(), "the site did not take it"),
    };
    let text = format!("Last upload: {}, {came}", ago(shown.now, time));
    row(mark, text, offer(SEE_SENT, "See it"))
}

fn home_assistant(shown: &Shown, offer: Offer) -> Option<Part> {
    let look = || offer(LOOK_AT_HOME_ASSISTANT, "Look");
    match &shown.home_assistant {
        HomeAssistant::Off => None,
        HomeAssistant::KeyNotRead => Some(row(
            needs_you(),
            "Home Assistant: its key cannot be read",
            look(),
        )),
        HomeAssistant::On { .. } => Some(match shown.facts.tried {
            None => row(waits(), "Home Assistant: no message was sent yet", None),
            Some(tried) if tried.taken() => row(
                good(),
                format!(
                    "Home Assistant: connected, last message {}",
                    ago(shown.now, tried.time)
                ),
                None,
            ),
            Some(tried) => row(
                problem(),
                format!(
                    "Home Assistant: {} ({})",
                    tried.text(),
                    ago(shown.now, tried.time)
                ),
                look(),
            ),
        }),
    }
}
