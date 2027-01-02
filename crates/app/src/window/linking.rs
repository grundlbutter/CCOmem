//! The states of linking this PC. They stand in the place of the page "Status" until the
//! person is done with them: linking is the one thing to do then, and its result is what
//! "Status" shows next.

use super::ids::*;
use super::parts::{bold, button, dim, good, hint, main_button, plain, question, row, title};
use super::parts::{needs_you, not_yet, waits};
use super::words::left;
use crate::jobs::{Linking, Secret};
use crate::link::NotLinked;
use crate::proto::Refusal;
use crate::shown::Shown;
use ccomem_win_ui::{Button, Field, FieldKind, Id, Look, Part};

/// How the page of the site calls what it shows: the long code, in the same words.
const CODE_FIELD: &str = "The long code from the page (16 letters and digits)";

fn field(control: u16, name: &str, kind: FieldKind, most: u16) -> Part {
    Part::Field(Field {
        id: Id::new(control),
        name: name.to_owned(),
        kind,
        most,
        on: true,
    })
}

/// Before the browser opens: what is going to happen, and the name of this PC.
pub fn before(shown: &Shown) -> Vec<Part> {
    let text = shown.label.clone();
    vec![
        title("Link this PC to your account"),
        plain(format!(
            "Your browser opens a page of {}. Sign in there and click Link. Then come back to \
             this window and answer one last question.",
            shown.site
        )),
        dim("No account there? Ask the person who gave you CCOmem."),
        field(
            LABEL,
            "Name of this PC on the site",
            FieldKind::Plain { text },
            32,
        ),
        dim("With more than one PC, give each a name of its own."),
        Part::Buttons(vec![
            main_button(BEGIN, "Link this PC"),
            button(NOT_NOW, "Not now"),
        ]),
    ]
}

/// A link that is being made, or what came of it. `None` when there is none.
/// `telling`: a site is still told that the link before this one is off.
pub fn page(
    linking: &Linking,
    shown: &Shown,
    telling: bool,
    note: Option<Part>,
) -> Option<Vec<Part>> {
    Some(match linking {
        Linking::No => return None,
        Linking::Opening => vec![
            title("Link this PC to your account"),
            row(
                waits(),
                match telling {
                    true => TELLING.to_owned(),
                    false => format!("CCOmem asks {} and opens your browser.", shown.site),
                },
                None,
            ),
            Part::Buttons(vec![button(CANCEL, "Cancel")]),
        ],
        Linking::Waiting {
            code,
            left: time,
            goes_to,
            address,
            may_type,
            wrong,
        } => waiting(&Waiting {
            site: &shown.site,
            code,
            seconds: time.as_secs(),
            goes_to,
            address: address.as_ref().map(Secret::expose),
            may_type: *may_type,
            wrong: *wrong,
            note,
        }),
        Linking::Question {
            attempt,
            account,
            site,
        } => vec![
            title("One last question"),
            question(vec![
                bold(format!(
                    "This PC will send your characters to the account {account} at {site}. Start?"
                )),
                plain("You choose next which characters."),
                Part::Buttons(vec![
                    Button::guarded(Id::about(YES, *attempt), "Yes"),
                    Button::new(Id::about(NO, *attempt), "No"),
                ]),
            ]),
            dim("Is this not your account? Click No. Nothing is linked then."),
        ],
        Linking::Finishing { waits_for_browser } => {
            let text = match waits_for_browser {
                true => {
                    "The site waits for your browser. Look at its page once more, and sign in \
                     there if it asks you to."
                }
                false => "The link is being finished. This takes a moment.",
            };
            let cancel = Button {
                on: false,
                ..button(CANCEL, "Cancel")
            };
            vec![
                title("Link this PC to your account"),
                row(waits(), text, None),
                Part::Buttons(vec![cancel]),
            ]
        }
        Linking::Cancelling => vec![
            title("Cancelling\u{2026}"),
            row(
                waits(),
                "What was begun is taken back. This can take a minute.",
                None,
            ),
        ],
        Linking::Ended {
            came: Ok(()),
            site_knows: _,
        } => {
            let mut parts = vec![
                Part::Row {
                    mark: good(),
                    look: Look::Large,
                    text: "This PC is linked".to_owned(),
                    button: None,
                },
                plain("Now start the game and enter the world with a character."),
                plain(
                    "Then come back to this window: CCOmem asks you once for each character \
                     whether it may be sent.",
                ),
            ];
            parts.extend(note);
            parts.push(Part::Buttons(vec![main_button(LINKED, "Go on")]));
            parts
        }
        Linking::Ended {
            came: Err(why),
            site_knows,
        } => failed(*why, *site_knows, &shown.site, note),
    })
}

/// Nothing goes on before that, and nobody sees why it takes so long.
pub const TELLING: &str =
    "CCOmem first tells the site that the old link is off. This can take a minute.";

struct Waiting<'a> {
    site: &'a str,
    code: &'a str,
    seconds: u64,
    goes_to: &'a str,
    address: Option<&'a str>,
    may_type: bool,
    wrong: bool,
    note: Option<Part>,
}

fn waiting(waiting: &Waiting) -> Vec<Part> {
    let mut parts = vec![title("Link this PC to your account")];
    match waiting.address {
        None => parts.push(plain(format!(
            "Your browser opened a page of {}. Sign in there if it asks you to.",
            waiting.site
        ))),
        Some(address) => {
            let text = address.to_owned();
            let most = u16::try_from(text.len()).unwrap_or(u16::MAX);
            parts.extend([
                plain("Your browser could not be opened. Open this address on this PC:"),
                field(
                    PAGE_ADDRESS,
                    "Address of the page",
                    FieldKind::ReadOnly { text },
                    most,
                ),
            ]);
        }
    }
    parts.extend([
        bold("1. The page must show the same code:"),
        Part::Text {
            look: Look::Code,
            text: waiting.code.to_owned(),
        },
        bold("2. Click Link on that page."),
        bold("3. Come back to this window and answer one last question."),
        dim(format!(
            "Time left: {}. What you let this PC send goes to: {}",
            left(waiting.seconds),
            waiting.goes_to
        )),
        hint(vec![plain(match waiting.address {
            None => {
                "Different code? Click Cancel here. Not your account? Click Sign out at the top of \
                 that page, then click Open the page again here, and sign in to your own account."
            }
            Some(_) => {
                "Different code? Click Cancel here. Not your account? Click Sign out at the top of \
                 that page, then open the address once more, and sign in to your own account."
            }
        })]),
        Part::Buttons(vec![
            match waiting.address {
                None => button(OPEN_AGAIN, "Open the page again"),
                Some(_) => button(COPY_ADDRESS, "Copy the address"),
            },
            button(CANCEL, "Cancel"),
        ]),
    ]);
    parts.extend(waiting.note.clone());
    // It comes below everything else, so that no button moves away under the hand.
    if !waiting.may_type {
        parts.push(dim(
            "If nothing happens here, this window asks for the long code of the page after one \
             minute.",
        ));
        return parts;
    }
    parts.push(plain(
        "Nothing happened here after you clicked Link? Copy the long code from the page into \
         this field.",
    ));
    let text = String::new();
    parts.push(field(CODE, CODE_FIELD, FieldKind::Plain { text }, 64));
    if waiting.wrong {
        let text = "That is not a code. It has 16 letters and digits.";
        parts.push(row(needs_you(), text, None));
    }
    parts.push(Part::Buttons(vec![button(GO_ON, "Go on")]));
    parts
}

/// Why this PC was not linked, in one sentence for each reason, and what to do now.
pub fn why_not(why: NotLinked, site: &str) -> String {
    let plain = match why {
        NotLinked::NoCode => "Nothing was linked: the 5 minutes ran out.",
        NotLinked::NoAnswer => "Nothing was linked: the last question was not answered in time.",
        NotLinked::NotSeen => {
            "Nothing was linked: your browser did not come back to the site signed in. Try again. \
             After you clicked Link, leave that page open, and sign in there if it asks you to."
        }
        // The button that helps stands on the site's own page, and no new try names it.
        NotLinked::EndedThere => {
            return format!(
                "Nothing was linked: the site ended this try. Most often the browser is signed in \
                 to another account than the one that clicked Link. Open {site} there and look at \
                 the top which account it is. If it is not yours, click Sign out. Then try again."
            )
        }
        NotLinked::No => {
            return format!(
                "You said no. Nothing is sent to that account. Was it not yours? Open {site} in \
                 your browser and click Sign out at the top. Then click Link this PC here, and \
                 sign in to your own account."
            )
        }
        NotLinked::Cancelled => {
            return format!(
                "You cancelled it. Nothing goes to the site from this PC. Was another account \
                 open in the browser? Open {site} there and click Sign out at the top first."
            )
        }
        NotLinked::NoSite(_) | NotLinked::Door(_) => {
            "Nothing was linked: the site did not answer. Is this PC online, and is its clock \
             right?"
        }
        NotLinked::Refused(Refusal::Clock { .. } | Refusal::Time) => {
            "Nothing was linked: the time on this PC is wrong. Look at the time zone too. Set \
             both, then try again."
        }
        NotLinked::Refused(Refusal::SlowDown { .. } | Refusal::TryLater) => {
            "Nothing was linked: the site is busy. Try again in a few minutes."
        }
        NotLinked::Refused(_) => {
            "Nothing was linked: the site did not take it. Try again. If this stays, please send \
             a report: the page Log has a button for it."
        }
        NotLinked::NotASite | NotLinked::Upload(_) | NotLinked::NotUnderstood => {
            "Nothing was linked: the site gave an answer that CCOmem does not know. Try again \
             later. If this stays, please send a report: the page Log has a button for it."
        }
        NotLinked::NoListener => {
            "Nothing was linked: CCOmem could not wait for your browser on this PC. Restart the \
             PC, then try again."
        }
        NotLinked::NoBrowser => {
            "Nothing was linked: your browser could not be opened. Open it yourself, then try \
             again."
        }
        NotLinked::Windows(_) => {
            "Nothing was linked: Windows did not give CCOmem what it needs for a link. Restart \
             the PC, then try again."
        }
        NotLinked::State(_) => {
            "Nothing was linked: CCOmem cannot use one of its own files. Restart the PC, then \
             try again."
        }
        NotLinked::NotAgreed => {
            "Nothing was linked: you have not agreed to the notice yet. Read it on the page Status."
        }
        NotLinked::Already => {
            "Nothing was changed. To link it to another account, unlink it first: page Settings."
        }
    };
    plain.to_owned()
}

fn failed(why: NotLinked, site_knows: bool, site: &str, note: Option<Part>) -> Vec<Part> {
    // What the person wanted themselves is no failure.
    let wanted = matches!(why, NotLinked::No | NotLinked::Cancelled);
    let (mark, head) = match why {
        NotLinked::Already => (good(), "This PC is linked already"),
        _ if wanted => (not_yet(), "Nothing is linked"),
        _ => (needs_you(), "This PC was not linked"),
    };
    let mut buttons = vec![button(NOT_NOW, "Close")];
    if why != NotLinked::Already {
        let words = if wanted { "Link this PC" } else { "Try again" };
        buttons.insert(0, main_button(TRY_AGAIN, words));
    }
    let mut parts = vec![
        Part::Row {
            mark,
            look: Look::Large,
            text: head.to_owned(),
            button: None,
        },
        plain(why_not(why, site)),
    ];
    if !site_knows {
        parts.push(plain(
            "The site could not be told of that. If this PC stands there under My data, Options, \
             unlink it there.",
        ));
    }
    parts.extend(note);
    parts.push(Part::Buttons(buttons));
    parts
}
