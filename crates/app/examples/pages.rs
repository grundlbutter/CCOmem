//! Draws every page of the window with states that are made up, and writes each as a picture:
//! `cargo run -p ccomem-app --example pages -- <folder>`. Nothing is shown on the screen, no
//! file of the program is read, and nothing is sent.

#[path = "../tests/window/made_up.rs"]
mod made_up;

use ccomem_app::jobs::{Done, Linking, Secret};
use ccomem_app::link::NotLinked;
use ccomem_app::proto::Refusal;
use ccomem_app::shown::{Came, GameReader, HomeAssistant, LinkEnd, Shown};
use ccomem_app::state::Choice;
use ccomem_app::window::MainWindow;
use ccomem_ha::{SetupOutcome, Verdict};
use ccomem_notice::{Answer, Notice};
use ccomem_ports::WebFailure;
use ccomem_win_ui::pictures::{of_page, Large};
use ccomem_win_ui::{
    Event, IconState, Id, MenuRow, Message, MessageAnswer, Page, Pages, Part, Ui, UiError,
};
use ccomem_win_user::SignIn;
use made_up::*;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

const STATUS: usize = 0;
const CHARACTERS: usize = 1;
const AT_HOME: usize = 2;
const LOG: usize = 3;
const SETTINGS: usize = 4;

/// Where a page is brought into a state before its picture is made.
struct Nowhere;

impl Ui for Nowhere {
    fn redraw(&self) {}
    fn show(&self) {}
    fn go_to(&self, _: usize) {}
    fn typed(&self, _: Id) -> String {
        String::new()
    }
    fn put(&self, _: Id, _: &str) {}
    fn message(&self, _: &str, _: &str) {}
    fn message_over(&self) {}
    fn ask(&self, _: &Message<'_>) -> Result<MessageAnswer, UiError> {
        Err(UiError::NoDesktop)
    }
    fn notice(&self, _: &Notice, _: bool, _: bool) -> Result<Answer, UiError> {
        Err(UiError::NoDesktop)
    }
    fn copy(&self, _: &str) -> bool {
        true
    }
    fn blink(&self) {}
    fn end(&self) {}
}

/// A window that stays as it was brought into its state: going to its page would end that.
struct Still(MainWindow);

impl Pages for Still {
    fn names(&self) -> Vec<String> {
        self.0.names()
    }
    fn page(&self, which: usize) -> Page {
        self.0.page(which)
    }
    fn icon(&self) -> IconState {
        self.0.icon()
    }
    fn menu(&self) -> Vec<MenuRow> {
        self.0.menu()
    }
    fn heard(&mut self, _: Event, _: &dyn Ui) {}
}

/// What was done on the page before the picture.
#[derive(Clone)]
enum Did {
    Nothing,
    Links(Linking),
    Presses(&'static str),
    /// What came of it arrives after that.
    PressesAnd(&'static str, fn() -> Done),
    Gets(fn() -> Done),
}

#[derive(Clone)]
struct Picture {
    name: String,
    which: usize,
    shown: Shown,
    did: Did,
}

fn press(window: &mut MainWindow, which: usize, words: &str) {
    let page = window.page(which);
    let id = find(&page.parts, words).unwrap_or_else(|| panic!("no button {words}"));
    window.heard(
        Event::Pressed {
            id,
            mark: page.mark,
        },
        &Nowhere,
    );
}

fn find(parts: &[Part], words: &str) -> Option<Id> {
    parts.iter().find_map(|part| match part {
        Part::Panel { parts, .. } => find(parts, words),
        Part::Link { id, words: its } => (its == words).then_some(*id),
        Part::Row {
            button: Some(button),
            ..
        } => (button.words == words).then_some(button.id),
        Part::Buttons(all) => all.iter().find(|one| one.words == words).map(|one| one.id),
        _ => None,
    })
}

fn window(picture: &Picture) -> MainWindow {
    let program = MadeUp::new(picture.shown.clone());
    let mut window = MainWindow::before(Box::new(Given(program.clone())));
    window.heard(Event::Opened, &Nowhere);
    window.heard(Event::Page(picture.which), &Nowhere);
    let came = match picture.did.clone() {
        Did::Nothing => return window,
        Did::Links(linking) => {
            program.linking.replace(linking);
            None
        }
        Did::Presses(words) => {
            press(&mut window, picture.which, words);
            None
        }
        Did::PressesAnd(words, came) => {
            press(&mut window, picture.which, words);
            Some(came())
        }
        Did::Gets(came) => Some(came()),
    };
    program.done.borrow_mut().extend(came);
    window.heard(Event::Woken, &Nowhere);
    window
}

fn with(change: impl FnOnce(&mut Shown)) -> Shown {
    let mut shown = good();
    change(&mut shown);
    shown
}

fn headlines() -> Vec<(&'static str, Shown)> {
    let reader = |reader| with(|shown| shown.facts.reader = reader);
    vec![
        ("starting", Shown::default()),
        (
            "not-agreed",
            Shown {
                agreed: false,
                ..agreed()
            },
        ),
        ("not-linked", agreed()),
        (
            "first-character",
            with(|shown| *shown = linked(vec![alpha(Choice::NotAsked)])),
        ),
        ("good", good()),
        (
            "good-with-everything",
            with(|shown| {
                shown.facts.newest = Some("0.3.0".to_owned());
                shown.home_assistant = home_assistant();
                shown.facts.tried = tried("taken");
                shown.sign_in = Some(SignIn::Off);
                if let Some(seen) = &mut shown.characters[0].seen {
                    seen.banks = false;
                }
            }),
        ),
        (
            "new-character",
            with(|shown| shown.characters[2].choice = Choice::NotAsked),
        ),
        (
            "waits-for-the-game",
            with(|shown| {
                shown.facts.game = Some(counts(0));
                shown.facts.in_world.clear();
                shown
                    .characters
                    .iter_mut()
                    .for_each(|one| one.in_world = false);
            }),
        ),
        ("reader-not-running", reader(GameReader::NotRunning)),
        ("reader-missing", reader(GameReader::Missing)),
        (
            "ended-on-the-site",
            with(|shown| {
                if let Some(link) = &mut shown.link {
                    link.ended = Some(LinkEnd::OnTheSite);
                }
            }),
        ),
        (
            "no-answer",
            with(|shown| {
                shown.facts.upload = upload(Came::NoAnswer { not_secure: false });
                shown.facts.upload.next = Some(NOW + 4 * MINUTE);
            }),
        ),
        ("clock", with_upload(Came::Clock)),
        (
            "new-version-of-the-game",
            with(|shown| {
                let mut counts = counts(1);
                (counts.read, counts.unknown_build) = (0, 1);
                shown.facts.game = Some(counts);
            }),
        ),
        ("only-home-assistant", at_home()),
        (
            "home-assistant-fails",
            with(|shown| {
                shown.home_assistant = home_assistant();
                shown.facts.tried = tried("no-connection");
            }),
        ),
    ]
}

fn linking() -> Vec<(&'static str, Linking)> {
    let typing = |address: Option<&str>, is_wrong| {
        let mut linking = waiting();
        if let Linking::Waiting {
            left,
            address: its,
            may_type,
            wrong,
            ..
        } = &mut linking
        {
            (*left, *may_type, *wrong) = (Duration::from_secs(222), true, is_wrong);
            *its = address.map(|text| Secret::new(text.to_owned()));
        }
        linking
    };
    let address = "https://cco.ccoverwatch.com/link#made-up";
    let failed = |why| ended(Err(why));
    vec![
        ("opening", Linking::Opening),
        ("waiting", waiting()),
        ("waiting-quiet-minute", typing(None, false)),
        ("waiting-wrong-code", typing(None, true)),
        ("waiting-no-browser", typing(Some(address), false)),
        ("last-question", last_question()),
        (
            "finishing",
            Linking::Finishing {
                waits_for_browser: false,
            },
        ),
        (
            "finishing-waits-for-browser",
            Linking::Finishing {
                waits_for_browser: true,
            },
        ),
        ("cancelling", Linking::Cancelling),
        ("done", ended(Ok(()))),
        ("failed-time-ran-out", failed(NotLinked::NoCode)),
        ("failed-not-answered", failed(NotLinked::NoAnswer)),
        ("failed-other-account", failed(NotLinked::NotSeen)),
        (
            "failed-clock",
            failed(NotLinked::Refused(Refusal::Clock { now: NOW })),
        ),
        ("failed-not-a-site", failed(NotLinked::NotASite)),
        ("failed-no-listener", failed(NotLinked::NoListener)),
        ("said-no", failed(NotLinked::No)),
        ("cancelled", failed(NotLinked::Cancelled)),
        ("linked-already", failed(NotLinked::Already)),
    ]
}

fn others() -> Vec<(&'static str, usize, Shown, Did)> {
    let two = || {
        let mut shown = good();
        shown.characters[1].choice = Choice::NotAsked;
        shown.characters[2].choice = Choice::NotAsked;
        shown.home_assistant = home_assistant();
        shown.facts.tried = tried("taken");
        shown
    };
    let connected = || {
        with(|shown| {
            shown.home_assistant = home_assistant();
            shown.facts.tried = tried("taken");
        })
    };
    let logged = with(|shown| shown.log = log());
    let read = || with(|shown| shown.others_read = Some(true));
    let nothing = Did::Nothing;
    vec![
        ("characters-new", CHARACTERS, two(), nothing.clone()),
        ("characters", CHARACTERS, good(), nothing.clone()),
        (
            "characters-kept-away",
            CHARACTERS,
            with(|shown| shown.characters[1].choice = Choice::Skipped),
            nothing.clone(),
        ),
        (
            "characters-none",
            CHARACTERS,
            linked(Vec::new()),
            nothing.clone(),
        ),
        (
            "characters-not-linked",
            CHARACTERS,
            agreed(),
            nothing.clone(),
        ),
        (
            "characters-not-agreed",
            CHARACTERS,
            Shown {
                agreed: false,
                ..agreed()
            },
            nothing.clone(),
        ),
        (
            "characters-see-first",
            CHARACTERS,
            linked(vec![alpha(Choice::NotAsked)]),
            Did::PressesAnd("See first what would be sent of Alpha", || Done::Preview {
                uid: Some(1),
                body: Some(body()),
            }),
        ),
        (
            "link-before",
            STATUS,
            agreed(),
            Did::Presses("Link this PC"),
        ),
        (
            "see-last-upload",
            STATUS,
            good(),
            Did::PressesAnd("See it", || Done::LastSent(Some(body()))),
        ),
        ("home-assistant-off", AT_HOME, good(), nothing.clone()),
        (
            "home-assistant-no-answer",
            AT_HOME,
            good(),
            Did::Gets(|| Done::Connected(SetupOutcome::NoAnswer(WebFailure::TimedOut))),
        ),
        (
            "home-assistant-wrong-key",
            AT_HOME,
            good(),
            Did::Gets(|| Done::Connected(SetupOutcome::NotTaken(Verdict::SomethingElseAnswered))),
        ),
        ("home-assistant-on", AT_HOME, connected(), nothing.clone()),
        (
            "home-assistant-change",
            AT_HOME,
            connected(),
            Did::Presses("Change"),
        ),
        (
            "home-assistant-key-not-read",
            AT_HOME,
            with(|shown| shown.home_assistant = HomeAssistant::KeyNotRead),
            nothing.clone(),
        ),
        ("log", LOG, logged.clone(), nothing.clone()),
        (
            "log-copied",
            LOG,
            logged,
            Did::PressesAnd("Copy for a report", || Done::Report("made up".to_owned())),
        ),
        ("settings", SETTINGS, good(), nothing.clone()),
        (
            "settings-not-linked",
            SETTINGS,
            with(|shown| {
                shown.link = None;
                shown.sign_in = Some(SignIn::OffInTaskManager);
            }),
            nothing.clone(),
        ),
        (
            "settings-others-asked",
            SETTINGS,
            good(),
            Did::Presses("Let other programs read it"),
        ),
        ("settings-others-read", SETTINGS, read(), nothing.clone()),
        ("status-others-read", STATUS, read(), nothing),
    ]
}

fn all() -> Vec<Picture> {
    let mut all = Vec::new();
    let mut add = |name: String, which, shown, did| {
        all.push(Picture {
            name,
            which,
            shown,
            did,
        });
    };
    for (name, shown) in headlines() {
        add(format!("status-{name}"), STATUS, shown, Did::Nothing);
    }
    for (name, linking) in linking() {
        add(
            format!("link-{name}"),
            STATUS,
            agreed(),
            Did::Links(linking),
        );
    }
    for (name, which, shown, did) in others() {
        add(name.to_owned(), which, shown, did);
    }
    all
}

/// The usual window, and those that are harder to fill: a small screen, and large letters.
const SIZES: [(&str, Large); 3] = [
    (
        "",
        Large {
            scaling: 125,
            text: 100,
            width: 0,
            height: 0,
        },
    ),
    (
        "-small",
        Large {
            scaling: 100,
            text: 100,
            width: 640,
            height: 440,
        },
    ),
    (
        "-large-letters",
        Large {
            scaling: 100,
            text: 200,
            width: 900,
            height: 650,
        },
    ),
];

fn draw(folder: &Path, picture: &Picture) -> Result<(), String> {
    for (size, large) in SIZES {
        let posed = picture.clone();
        let make = move |_| Box::new(Still(window(&posed))) as Box<dyn Pages>;
        let bitmap = of_page(picture.which, large, make)
            .map_err(|error| format!("{}: {error:?}", picture.name))?;
        let file: PathBuf = folder.join(format!("{}{size}.bmp", picture.name));
        std::fs::write(file, bitmap.file()).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let Some(folder) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("Name the folder for the pictures.");
        return ExitCode::FAILURE;
    };
    for picture in all() {
        if let Err(why) = draw(&folder, &picture) {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
