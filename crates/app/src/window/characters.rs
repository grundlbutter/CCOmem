//! The page "Characters": which of them may be sent.

use super::ids::*;
use super::parts::title;
use super::parts::{bold, button, dim, hint, link, main_button, plain, question};
use super::status::{account, stands};
use super::words::{ago, short};
use crate::shown::{Character, HomeAssistant, Linked, Shown};
use crate::state::Choice;
use ccomem_win_ui::{Button, Id, ListRow, Part};

/// The ids of those that wait for an answer, in the order in which they were found.
pub fn waiting(shown: &Shown) -> Vec<u64> {
    if !shown.agreed || !shown.link.as_ref().is_some_and(stands) {
        return Vec::new();
    }
    let all = shown.characters.iter();
    let waiting = all.filter(|one| one.choice == Choice::NotAsked && one.seen.is_some());
    waiting.map(|one| one.uid).collect()
}

/// The whole page, once the notice is agreed. `note` says what came of what the person did here
/// last.
pub fn page(shown: &Shown, note: Option<Part>) -> Vec<Part> {
    let mut parts = vec![title("Which characters may be sent?")];
    let Some(own) = shown.link.as_ref().filter(|link| stands(link)) else {
        let (text, words) = match &shown.link {
            None => (
                "This PC is not linked, so no character goes to the site.",
                "Link this PC",
            ),
            Some(_) => (
                "The link of this PC is over, so no character goes to the site. Link this PC \
                 again, then choose your characters here once more.",
                "Link this PC again",
            ),
        };
        parts.push(plain(text));
        parts.extend(at_home(shown));
        parts.extend(note);
        parts.push(Part::Buttons(vec![main_button(LINK, words)]));
        return parts;
    };
    parts.push(dim(format!(
        "Ticked characters go to {}. The people who run that site can read them. What others see \
         there, the site decides.",
        account(own)
    )));
    parts.extend(at_home(shown));
    // A new question comes below the old ones: no button for one character takes the place of
    // one for another.
    for uid in waiting(shown) {
        let one = shown.characters.iter().find(|one| one.uid == uid);
        parts.extend(one.and_then(asks));
    }
    parts.extend(note);
    parts.extend(answered(shown));
    if shown.characters.is_empty() {
        parts.push(plain(
            "No character yet. Start the game and enter the world with one: it appears here.",
        ));
    }
    parts.extend(below(shown, own));
    parts
}

fn at_home(shown: &Shown) -> Option<Part> {
    let on = matches!(shown.home_assistant, HomeAssistant::On { .. });
    on.then(|| {
        dim(
            "Your own Home Assistant gets all your characters, also those that you do not tick \
             here.",
        )
    })
}

/// The question for one character.
fn asks(one: &Character) -> Option<Part> {
    let seen = one.seen.as_ref()?;
    Some(question(vec![
        bold(format!("New: {}, level {}", seen.name, seen.level)),
        link(
            Id::about(SEE_FIRST, one.uid),
            // The buttons below it have no name in them. Who cannot see the page hears here whom
            // they are about.
            &format!("See first what would be sent of {}", short(&seen.name)),
        ),
        Part::Buttons(vec![
            Button::guarded(Id::about(SEND, one.uid), "Send it"),
            Button::new(Id::about(DO_NOT_SEND, one.uid), "Do not send it"),
        ]),
    ]))
}

/// The characters that the person answered for.
fn answered(shown: &Shown) -> Vec<Part> {
    let all = shown.characters.iter();
    let rows: Vec<ListRow> = all
        .filter(|one| one.choice != Choice::NotAsked)
        .map(|one| list_row(shown.now, one))
        .collect();
    if rows.is_empty() {
        return Vec::new();
    }
    let heads = [
        "Send this character",
        "Level",
        "Last seen here",
        "Last sent",
    ];
    let mut parts = vec![Part::List {
        control: LIST,
        heads: heads.map(str::to_owned).to_vec(),
        rows,
    }];
    if shown
        .characters
        .iter()
        .any(|one| one.choice == Choice::Skipped)
    {
        // No sign: who deleted it there wants it like that.
        parts.push(hint(vec![plain(
            "The site keeps a character away, usually because you deleted it there. To send it \
             again, tick it here, and click Take again on the site: My data, Options.",
        )]));
    }
    parts
}

fn list_row(now: u64, one: &Character) -> ListRow {
    let seen = one.seen.as_ref();
    let last_seen = match seen {
        _ if one.in_world => "now".to_owned(),
        Some(seen) => ago(now, seen.time),
        None => "not known".to_owned(),
    };
    let last_sent = match (one.choice, one.sent) {
        (Choice::Skipped, _) => "the site keeps it away".to_owned(),
        (_, Some(sent)) => ago(now, sent),
        (Choice::Send, None) => "not yet".to_owned(),
        (_, None) => "never".to_owned(),
    };
    ListRow {
        about: one.uid,
        ticked: one.choice == Choice::Send,
        cells: vec![
            seen.map_or_else(
                || "(name not known now)".to_owned(),
                |seen| seen.name.clone(),
            ),
            seen.map_or_else(String::new, |seen| seen.level.to_string()),
            last_seen,
            last_sent,
        ],
    }
}

fn below(shown: &Shown, own: &Linked) -> [Part; 3] {
    [
        Part::Tick {
            id: Id::new(SEND_NEW),
            words: "Send new characters without asking me".to_owned(),
            ticked: own.send_new,
            on: true,
        },
        dim(
            "This also sends a friend's character that is played here under your Windows \
             account. Characters that wait already go on waiting.",
        ),
        hint(vec![
            plain(format!(
                "To delete what {} already has of a character: My data, then Options.",
                shown.site
            )),
            link(Id::new(OPTIONS), "Open it"),
        ]),
    ]
}

/// What stands on a page that can say nothing, because no file of the program can be read.
pub fn nothing_read(head: &str) -> Vec<Part> {
    vec![
        title(head),
        plain(
            "CCOmem cannot read its own files, so it does not know what you chose. Nothing is \
             sent. What to do now stands on the page Status.",
        ),
    ]
}

/// What stands on a page that can say nothing before the notice is agreed.
pub fn first_the_notice(head: &str, shown: &Shown) -> Vec<Part> {
    vec![
        title(head),
        plain(match shown.others_read {
            // Another program may have it read already.
            Some(true) => {
                "First read the notice: it says what happens with your data. CCOmem sends \
                 nothing before you agreed to it."
            }
            Some(false) | None => {
                "First read the notice: it says what happens with your data. CCOmem reads and \
                 sends nothing before you agreed to it."
            }
        }),
        Part::Buttons(vec![button(READ_NOTICE, "Read the notice")]),
    ]
}
