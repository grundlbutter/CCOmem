//! The page "Settings".

use super::ids::*;
use super::linking::TELLING;
use super::parts::{bold, button, dim, plain, row, title, waits};
use super::status::{account, stands};
use crate::shown::Shown;
use ccomem_win_ui::{Id, Part};
use ccomem_win_user::SignIn;

fn tick(control: u16, words: &str, ticked: bool, on: bool) -> Part {
    Part::Tick {
        id: Id::new(control),
        words: words.to_owned(),
        ticked,
        on,
    }
}

/// Whether other programs may read the game through the reader, and the way to change that.
/// Without them they still get the lists of the person's characters that the reader makes, so
/// it says "the game itself".
fn others(read: Option<bool>) -> Vec<Part> {
    let mut parts = vec![bold("Other programs on this PC")];
    match read {
        Some(false) => parts.extend([
            plain("Other programs cannot read the game itself through CCOmem."),
            Part::Buttons(vec![button(LET_OTHERS_READ, "Let other programs read it")]),
            dim("Only for a tool you trust that asks for it, such as an overlay."),
        ]),
        Some(true) => parts.extend([
            plain(
                "Programs that you run on this PC can read the game itself through CCOmem, \
                 received chat included.",
            ),
            Part::Buttons(vec![button(STOP_OTHERS, "Do not allow it any more")]),
            dim("What such a program keeps or sends is not CCOmem's doing."),
        ]),
        None => parts.push(dim(
            "Windows did not say whether they can read the game itself through CCOmem.",
        )),
    }
    parts
}

/// `telling`: a site is still told that an old link is off.
pub fn page(shown: &Shown, telling: bool, note: Option<Part>) -> Vec<Part> {
    let mut parts = vec![title("Settings")];
    parts.extend(note);
    // Where it was switched off in Windows' own list, only the person can switch it on there.
    parts.extend([
        tick(
            SIGN_IN,
            "Start CCOmem when I sign in to Windows",
            shown.sign_in == Some(SignIn::On),
            matches!(shown.sign_in, Some(SignIn::On | SignIn::Off)),
        ),
        dim(match shown.sign_in {
            Some(SignIn::OffInTaskManager) => {
                "This was switched off in Windows' Task Manager. Switch it on there, under \
                 Startup apps."
            }
            Some(SignIn::On | SignIn::Off) => "Only for you, not for others who use this PC.",
            None => "Windows did not say whether this is on.",
        }),
        tick(
            TELL_OF_NEW,
            "Tell me when a new character is found",
            shown.tell_of_new,
            true,
        ),
        bold("Contribute to Known Players"),
        tick(
            SHARE,
            "Share what my characters see of other players (name, level, guild, legendary gear) \
             with the site's Known Players list. Never about your own characters.",
            shown.agreed && shown.share,
            shown.agreed,
        ),
        dim(match shown.agreed {
            true => "This version keeps your choice and sends nothing of this yet.",
            false if shown.nothing_read() => "CCOmem cannot read what you chose.",
            false => "You choose this in the notice, which you have not agreed to yet.",
        }),
    ]);
    parts.extend(others(shown.others_read));
    parts.push(bold("This PC and your account"));
    let notice = button(READ_NOTICE, "Read the notice");
    match &shown.link {
        _ if shown.nothing_read() => parts.push(plain(
            "CCOmem cannot read its own files, so it cannot say whether this PC is linked. \
             Nothing is sent. What to do now stands on the page Status.",
        )),
        Some(link) if !stands(link) => {
            let mut buttons = vec![notice];
            if shown.agreed {
                buttons.insert(0, button(LINK, "Link this PC again"));
            }
            parts.extend([
                plain(format!("The link of this PC to {} is over.", account(link))),
                Part::Buttons(buttons),
            ]);
        }
        Some(link) => parts.extend([
            plain(format!("Linked to {}.", account(link))),
            Part::Buttons(vec![button(UNLINK, "Unlink this PC"), notice]),
        ]),
        None => {
            let mut buttons = vec![notice];
            if shown.agreed {
                buttons.insert(0, button(LINK, "Link this PC"));
            }
            parts.push(plain(format!(
                "This PC is not linked to an account at {}.",
                shown.site
            )));
            parts.extend(telling.then(|| row(waits(), TELLING, None)));
            parts.push(Part::Buttons(buttons));
        }
    }
    parts.push(bold(format!("CCOmem {}", crate::version())));
    parts.extend(crate::DEVELOPMENT.map(plain));
    parts.extend([
        dim(match shown.others_read {
            Some(true) => {
                "Quit ends the sending until you open CCOmem again, or until you sign in, if it \
                 starts with Windows. The game is still read while another program, such as an \
                 overlay, asks for it."
            }
            Some(false) | None => {
                "Quit ends it until you open it again, or until you sign in, if it starts with \
                 Windows. Within a minute the game is not read any more, unless another program \
                 on this PC asks CCOmem for it."
            }
        }),
        Part::Buttons(vec![
            button(QUIT, "Quit CCOmem"),
            button(REMOVE, "Remove CCOmem from this PC"),
        ]),
    ]);
    parts
}
