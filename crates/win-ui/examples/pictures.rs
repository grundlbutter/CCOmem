//! Makes pictures of the windows, with pages that are made up, and writes them as files that
//! end with `.bmp` into the folder that it is told:
//!
//! ```text
//! cargo run -p ccomem-win-ui --example pictures -- <folder>
//! ```
//!
//! Nothing of it comes onto the screen, no icon is shown, and no window loses the keyboard.

use std::path::Path;
use std::process::ExitCode;

use ccomem_notice::notice;
use ccomem_win_ui::pictures::{of_notice, of_page, Bitmap, Large};
use ccomem_win_ui::{
    Button, Event, Field, FieldKind, IconState, Id, ListRow, LogRow, Look, Mark, MenuRow, Page,
    Pages, Panel, Part, Sign, Ui, UiError,
};

fn main() -> ExitCode {
    let Some(folder) = std::env::args_os().nth(1) else {
        eprintln!("say into which folder the pictures go");
        return ExitCode::FAILURE;
    };
    match all(Path::new(&folder)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("no pictures: {why}");
            ExitCode::FAILURE
        }
    }
}

fn all(folder: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(folder)?;
    let usual = large(125, 100, 0, 0);
    let write = |name: &str, picture: Result<Bitmap, UiError>| {
        std::fs::write(folder.join(name).with_extension("bmp"), picture?.file())?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    for (which, name) in NAMES.iter().enumerate() {
        let name = format!(
            "page-{}-{}",
            which + 1,
            name.to_lowercase().replace(' ', "-")
        );
        write(&name, of_page(which, usual, |_| Box::new(MadeUp)))?;
    }
    let small = large(225, 100, 1366, 728);
    write("page-small-screen", of_page(1, small, |_| Box::new(MadeUp)))?;
    let letters = large(100, 200, 0, 0);
    write("page-large-text", of_page(0, letters, |_| Box::new(MadeUp)))?;

    let words = notice("cco.ccoverwatch.com")?;
    write("notice", of_notice(&words, false, usual))?;
    write("notice-ticked-before", of_notice(&words, true, usual))?;
    for scaling in [100, 150, 225] {
        let screen = large(scaling, 100, 1366, 728);
        let name = format!("notice-small-screen-{scaling}");
        write(&name, of_notice(&words, true, screen))?;
    }
    Ok(())
}

fn large(scaling: u32, text: u32, width: i32, height: i32) -> Large {
    Large {
        scaling,
        text,
        width,
        height,
    }
}

const NAMES: [&str; 6] = [
    "Status",
    "Characters",
    "Home Assistant",
    "Log",
    "Settings",
    "Link",
];

/// Pages as the program could have them.
struct MadeUp;

fn text(look: Look, text: &str) -> Part {
    Part::Text {
        look,
        text: text.to_string(),
    }
}

fn row(sign: Sign, look: Look, text: &str, button: Option<Button>) -> Part {
    let word = match sign {
        Sign::Good => "Good",
        Sign::Waiting => "Waiting",
        Sign::Trouble => "Needs you",
        Sign::Nothing => "Not yet",
    };
    Part::Row {
        mark: Mark {
            sign,
            word: word.to_string(),
        },
        look,
        text: text.to_string(),
        button,
    }
}

fn tick(id: u16, words: &str, ticked: bool) -> Part {
    Part::Tick {
        id: Id::new(id),
        words: words.to_string(),
        ticked,
        on: true,
    }
}

fn link(id: u16, words: &str) -> Part {
    Part::Link {
        id: Id::new(id),
        words: words.to_string(),
    }
}

fn status() -> Vec<Part> {
    let choose = Button::default(Id::new(1), "Choose characters");
    vec![
        row(
            Sign::Trouble,
            Look::Large,
            "Nothing is sent yet: choose your characters",
            Some(choose),
        ),
        text(
            Look::Dim,
            "CCOmem found Alpha. Nothing of it is sent before you say yes.",
        ),
        row(
            Sign::Good,
            Look::Plain,
            "This PC is linked to your account at cco.ccoverwatch.com",
            Some(Button::new(Id::new(2), "Open My data")),
        ),
        row(Sign::Good, Look::Plain, "The game reader is running", None),
        row(
            Sign::Good,
            Look::Plain,
            "The game is open: 1 client, Alpha is in the world",
            None,
        ),
        row(
            Sign::Waiting,
            Look::Plain,
            "Warehouses and banks: open each one once in the game. CCOmem sees what is in them \
             only then.",
            None,
        ),
        row(Sign::Nothing, Look::Dim, "Last upload: none yet", None),
    ]
}

fn characters() -> Vec<Part> {
    let about = |name: &str, level: &str, seen: &str, sent: &str| {
        [name, level, seen, sent].map(str::to_string).to_vec()
    };
    vec![
        text(Look::Large, "Which characters may be sent?"),
        text(
            Look::Dim,
            "Only to your own account at cco.ccoverwatch.com. The people who run that site can \
             read them.",
        ),
        Part::Panel {
            panel: Panel::Question,
            parts: vec![
                text(Look::Bold, "New: Alpha, level 130"),
                link(3, "See first what would be sent"),
                Part::Buttons(vec![
                    Button::guarded(Id::about(4, 1), "Send it"),
                    Button::default(Id::about(5, 1), "Do not send it"),
                ]),
            ],
        },
        Part::List {
            control: 6,
            heads: [
                "Send this character",
                "Level",
                "Last seen here",
                "Last sent",
            ]
            .map(str::to_string)
            .to_vec(),
            rows: vec![
                ListRow {
                    about: 2,
                    ticked: true,
                    cells: about("Bravo", "127", "now", "1 minute ago"),
                },
                ListRow {
                    about: 3,
                    ticked: false,
                    cells: about("Charlie", "98", "yesterday", "not sent"),
                },
            ],
        },
        tick(7, "Send new characters without asking me", false),
        text(
            Look::Dim,
            "This also sends a friend's character that is played here under your Windows \
             account.",
        ),
        Part::Panel {
            panel: Panel::Hint,
            parts: vec![
                text(
                    Look::Plain,
                    "To delete what the site already has of a character: My data, then Options.",
                ),
                link(8, "Open it"),
            ],
        },
    ]
}

fn home_assistant() -> Vec<Part> {
    let field = |id, name: &str, kind| {
        Part::Field(Field {
            id: Id::new(id),
            name: name.to_string(),
            kind,
            most: 300,
            on: true,
        })
    };
    let address = FieldKind::Plain {
        text: "http://homeassistant.local:8123".to_string(),
    };
    vec![
        text(Look::Large, "Home Assistant"),
        text(
            Look::Plain,
            "For those who have a Home Assistant at home. It shows your characters there, and \
             needs the Classic Conquer integration.",
        ),
        link(9, "How to add it"),
        field(10, "Address you use at home", address),
        field(11, "Key from the integration", FieldKind::Secret),
        text(
            Look::Dim,
            "Home Assistant shows it under Settings, Devices & services, Classic Conquer.",
        ),
        Part::Buttons(vec![Button::default(Id::new(12), "Connect")]),
        text(
            Look::Dim,
            "It gets the names, levels and silver of all your characters, who is online and \
             your totals. This works without a link to the site.",
        ),
    ]
}

fn log() -> Vec<Part> {
    let rows = [
        (
            "22:47:31",
            "Sent 1 character to cco.ccoverwatch.com. The site has it.",
        ),
        ("22:46:30", "You allowed Alpha."),
        ("22:36:02", "New character: Alpha. Waiting for your answer."),
        ("22:35:40", "The game is open: 1 client."),
        ("22:34:07", "This PC was linked to your account."),
        ("22:33:12", "CCOmem started. The game reader is running."),
    ];
    vec![
        text(Look::Large, "What happened"),
        Part::Log {
            id: Id::new(13),
            rows: rows
                .map(|(time, text)| LogRow {
                    time: time.to_string(),
                    text: text.to_string(),
                })
                .to_vec(),
        },
        Part::Buttons(vec![
            Button::new(Id::new(14), "Copy for a report"),
            Button::new(Id::new(15), "Look again"),
        ]),
        text(
            Look::Dim,
            "A report holds no names, no keys and nothing of your characters.",
        ),
    ]
}

fn settings() -> Vec<Part> {
    vec![
        text(Look::Large, "Settings"),
        tick(16, "Start CCOmem when I sign in to Windows", true),
        tick(17, "Tell me when a new character is found", true),
        text(Look::Bold, "Contribute to Known Players"),
        tick(
            18,
            "Also share what my characters see of other players (name, level, guild, legendary \
             gear) with the site's Known Players list. Never about your own characters.",
            false,
        ),
        text(
            Look::Dim,
            "This version keeps your choice and sends nothing of this yet.",
        ),
        text(Look::Bold, "This PC and your account"),
        text(
            Look::Plain,
            "Linked to the account Charlie at cco.ccoverwatch.com.",
        ),
        Part::Buttons(vec![
            Button::new(Id::new(19), "Unlink this PC"),
            Button::new(Id::new(20), "Read the notice"),
        ]),
        text(Look::Bold, "CCOmem 0.2.0"),
        Part::Buttons(vec![
            Button::new(Id::new(21), "Remove CCOmem from this PC"),
            Button::new(Id::new(22), "Quit CCOmem"),
        ]),
    ]
}

fn linking() -> Vec<Part> {
    vec![
        text(Look::Large, "Link this PC to your account"),
        text(
            Look::Plain,
            "Your browser opened a page of cco.ccoverwatch.com. Sign in there if it asks you to.",
        ),
        text(Look::Bold, "1. The page must show the same code:"),
        text(Look::Code, "7K4M92"),
        text(Look::Bold, "2. Click Link on that page"),
        text(
            Look::Bold,
            "3. Come back to this window and answer one last question",
        ),
        text(Look::Dim, "Time left: 4:31"),
        Part::Panel {
            panel: Panel::Hint,
            parts: vec![text(
                Look::Plain,
                "Different code, or an account that is not yours? Click Cancel here. Nothing is \
                 linked then.",
            )],
        },
        Part::Buttons(vec![
            Button::new(Id::new(23), "Open the page again"),
            Button::new(Id::new(24), "Cancel"),
        ]),
    ]
}

impl Pages for MadeUp {
    fn names(&self) -> Vec<String> {
        let shown = |name: &&str| match *name {
            "Characters" => "Characters (1)".to_string(),
            other => other.to_string(),
        };
        NAMES.iter().map(shown).collect()
    }

    fn page(&self, which: usize) -> Page {
        let parts = match which {
            0 => status(),
            1 => characters(),
            2 => home_assistant(),
            3 => log(),
            4 => settings(),
            _ => linking(),
        };
        Page {
            mark: String::new(),
            parts,
        }
    }

    fn icon(&self) -> IconState {
        IconState::default()
    }

    fn menu(&self) -> Vec<MenuRow> {
        Vec::new()
    }

    fn heard(&mut self, _: Event, _: &dyn Ui) {}
}
