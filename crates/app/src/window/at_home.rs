//! The page "Home Assistant". The key is in no text of it: a page cannot hold one for a secret
//! field, and nothing that was typed there is said again.

use super::ids::*;
use super::parts::waits;
use super::parts::{button, dim, good, link, main_button, needs_you, plain, problem, row, title};
use super::words::ago;
use crate::shown::{HomeAssistant, Shown};
use ccomem_win_ui::{Button, Field, FieldKind, Id, Part};

/// The address that Home Assistant has in most homes.
pub const USUAL_ADDRESS: &str = "http://homeassistant.local:8123";

/// What comes before the key in a whole address as Home Assistant shows it. Looked for in small
/// letters.
const BEFORE_KEY: &str = "webhook/";

/// The shortest text that is taken for a key when it stands in the field for the address. The
/// name of a PC at home is shorter.
const LONG_AS_A_KEY: usize = 32;

/// The page, once the notice is agreed.
pub struct View<'a> {
    pub shown: &'a Shown,
    /// The person wants another address or key than the one that is kept.
    pub changing: bool,
    /// What stands in the field for the address, without a key.
    pub address: &'a str,
    /// A job is at work.
    pub busy: bool,
    /// That job sends a test message.
    pub trying: bool,
    pub note: Option<Part>,
}

pub fn page(view: &View) -> Vec<Part> {
    let mut parts = vec![title("Home Assistant")];
    match &view.shown.home_assistant {
        HomeAssistant::On { address, encrypted } if !view.changing => {
            parts.extend(connected(view, address, *encrypted));
        }
        other => {
            if *other == HomeAssistant::KeyNotRead {
                let text = "The key cannot be read on this PC, so nothing goes to Home \
                            Assistant. Put it in once more.";
                parts.push(row(needs_you(), text, None));
            }
            parts.extend(form(view, *other != HomeAssistant::Off));
        }
    }
    parts.push(dim(
        "It gets all your characters, also those that you do not send to the site: names, levels, \
         silver, who is online, and your totals. This works without a link to the site.",
    ));
    parts
}

fn connected(view: &View, address: &str, encrypted: bool) -> Vec<Part> {
    let now = view.shown.now;
    let state = match view.shown.facts.tried {
        None => row(
            waits(),
            "Home Assistant is set up. No message was sent yet.",
            None,
        ),
        Some(tried) if tried.taken() => row(
            good(),
            format!(
                "Home Assistant is connected. Last message: {}.",
                ago(now, tried.time)
            ),
            None,
        ),
        Some(tried) => row(
            problem(),
            format!(
                "The last message did not arrive: {} ({}). CCOmem tries again by itself.",
                tried.text(),
                ago(now, tried.time)
            ),
            None,
        ),
    };
    let mut parts = vec![state, plain(format!("Address: {address}"))];
    parts.extend((!encrypted).then(not_encrypted));
    parts.push(Part::Buttons(vec![
        Button {
            on: !view.busy,
            ..button(TEST, "Send a test message")
        },
        button(CHANGE, "Change"),
        button(TURN_OFF, "Turn off"),
    ]));
    parts.extend(trying(view));
    parts.extend(view.note.clone());
    parts
}

fn form(view: &View, kept: bool) -> Vec<Part> {
    let field = |control, name: &str, kind| {
        Part::Field(Field {
            id: Id::new(control),
            name: name.to_owned(),
            kind,
            most: 400,
            on: true,
        })
    };
    let text = view.address.to_owned();
    let for_whom = (!kept).then(|| {
        plain(
            "Only for people who have Home Assistant, a program for a smart home. If you do not \
             know it, skip this page. It shows your characters there, and needs the Classic \
             Conquer integration.",
        )
    });
    let mut parts: Vec<Part> = for_whom.into_iter().collect();
    parts.extend([
        link(Id::new(HOW_TO_ADD), "How to add it"),
        field(
            ADDRESS,
            "Address you use at home",
            FieldKind::Plain { text },
        ),
    ]);
    parts.extend(is_open(view.address).then(not_encrypted));
    parts.extend([
        field(KEY, "Key from the integration", FieldKind::Secret),
        dim(
            "In Home Assistant: Settings, Devices & services, Classic Conquer, the three dots, \
             Reconfigure. The key is shown there. It is not your password.",
        ),
    ]);
    let connect = Button {
        on: !view.busy,
        ..main_button(CONNECT, "Connect")
    };
    let mut buttons = vec![connect];
    if view.changing {
        buttons.push(button(KEEP, "Leave it as it was"));
    }
    if kept {
        buttons.push(button(TURN_OFF, "Turn off"));
    }
    parts.push(Part::Buttons(buttons));
    parts.extend(trying(view));
    parts.extend(view.note.clone());
    parts
}

fn trying(view: &View) -> Option<Part> {
    let text = "CCOmem sends a test message. This takes up to 10 seconds.";
    view.trying.then(|| row(waits(), text, None))
}

fn not_encrypted() -> Part {
    dim(
        "This address is not encrypted. That is usual at home, but whoever can listen in the \
         network can read the messages and the key. On a laptop that you take along, choose Turn \
         off before you leave.",
    )
}

/// Whether what goes to this address is not encrypted. An address without its beginning gets
/// `http://`.
fn is_open(address: &str) -> bool {
    !address
        .trim()
        .get(..8)
        .is_some_and(|start| start.eq_ignore_ascii_case("https://"))
}

/// What a text in one of the two fields holds: the address, and the key where there is one. A
/// text that holds no key is an address as a whole.
pub struct Typed {
    pub address: Option<String>,
    pub key: Option<String>,
}

/// Takes the key out of what stands in the field for the address, before anything is checked:
/// also a bad address may hold a good key. `None` when there is no key in it.
pub fn take_apart(typed: &str) -> Option<Typed> {
    let typed = typed.trim();
    let at = typed.to_ascii_lowercase().find(BEFORE_KEY);
    if let Some((address, key)) = at.and_then(|at| {
        let (address, rest) = typed.split_at_checked(at)?;
        Some((address, rest.get(BEFORE_KEY.len()..)?))
    }) {
        let address = address.trim_end_matches('/');
        let address = match address.to_ascii_lowercase().ends_with("/api") {
            true => address.get(..address.len() - 4).unwrap_or_default(),
            false => address,
        };
        let key = key
            .split(['/', '?', '#', ' '])
            .find(|part| !part.is_empty());
        return Some(Typed {
            address: Some(address.trim_end_matches('/').to_owned()),
            key: key.map(str::to_owned),
        });
    }
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
    (typed.len() >= LONG_AS_A_KEY && typed.bytes().all(plain)).then(|| Typed {
        address: None,
        key: Some(typed.to_owned()),
    })
}
