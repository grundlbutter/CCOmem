//! The window of the program: its pages and their words. It calls no Windows and waits for
//! nothing: it asks [`Behind`] how everything stands, and to do what the person wants.
//!
//! - The list on the left has five pages. Linking this PC stands in the place of "Status"
//!   until the person is done with it, and a long text in the place of the page that it was
//!   opened from.
//! - Each answer carries the character and the name of the link that were on the screen: the
//!   first in the id of the button, the other in the mark of the page. An event of a page that
//!   stands there no more does nothing, unless it stops something.
//! - A yes is never what Enter presses, and its button sleeps for its first second.
//! - Names of characters and of the account stand only where a text is drawn as it is: never in
//!   a button, a box, the menu, the words of the icon or a message beside the clock.

mod at_home;
mod behind;
mod characters;
mod headline;
mod ids;
mod linking;
mod log;
mod long;
mod outcome;
mod parts;
mod settings;
mod status;
mod words;

pub use behind::Behind;
pub use headline::{headline, Headline, State};
pub use words::Clock;

use crate::jobs::{Done, Job, Jobs, Linking, Place, Secret};
use crate::proto;
use crate::shown::{HomeAssistant, Shown};
use crate::supervisor::Supervisor;
use ccomem_notice::notice;
use ccomem_win_ui::{
    DefaultButton, Event, IconState, Id, MenuRow, Message, Page, Pages, Part, Sign, Ui,
};
use ids::*;
use long::{About, Long};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a tick that allows a character does nothing after a new question came onto the
/// page: the rows have just moved, and the click may have been meant for another one.
const MOVED: Duration = Duration::from_secs(1);

/// What the window shows, and what its buttons do.
pub struct MainWindow {
    behind: Box<dyn Behind>,
    /// The page that is on the screen.
    which: usize,
    open: bool,
    /// What came of what the person did last, for each page on which something stands. It stays
    /// there until they leave that page or do something else on it.
    notes: BTreeMap<usize, Part>,
    /// A long text, and the page that it stands in the place of.
    long: Option<(usize, Long)>,
    /// Where the person asked for a report.
    report_on: usize,
    /// Setup was asked to remove the program, and not to repair it.
    removes: bool,
    /// Something was chosen in the menu of the icon, and what came of it is not known yet. If
    /// that went wrong, the window opens and says so.
    from_menu: bool,
    link: LinkPage,
    at_home: AtHome,
    questions: Questions,
    /// The person was told that the program goes on without its window.
    told_of_closing: bool,
    /// The person was told, in this run, that a step is missing before anything is sent.
    told_of_missing: bool,
}

/// How far the person is with linking, beside what [`Linking`] says.
#[derive(Default)]
struct LinkPage {
    /// They are at the page before it.
    before: bool,
    /// They have seen what came of it.
    seen: bool,
    /// The number of the try whose last question was told of.
    asked: Option<u64>,
    /// What is left of the link before this one. It stands with the new one until the next try.
    old: Option<Part>,
}

/// What stands on the page "Home Assistant".
struct AtHome {
    changing: bool,
    /// A test message is on its way, as long as a job is at work.
    trying: bool,
    /// What was typed as the address. The key is taken out of it.
    address: String,
}

/// The questions about new characters.
#[derive(Default)]
struct Questions {
    /// The link that they belong to.
    link: String,
    /// Those that the person was told of since the start.
    told: BTreeSet<u64>,
    /// Those on the page, and since when they stand like that.
    waiting: Vec<u64>,
    moved: Duration,
}

impl MainWindow {
    pub fn new(loops: Arc<Supervisor>, jobs: Arc<Jobs>) -> MainWindow {
        MainWindow::before(Box::new(behind::Program {
            loops,
            jobs,
            started: Instant::now(),
        }))
    }

    /// A window before anything that can answer for the program.
    pub fn before(behind: Box<dyn Behind>) -> MainWindow {
        MainWindow {
            behind,
            which: STATUS,
            open: false,
            notes: BTreeMap::new(),
            long: None,
            report_on: LOG,
            removes: false,
            from_menu: false,
            link: LinkPage::default(),
            at_home: AtHome {
                changing: false,
                trying: false,
                address: ccomem_ha::USUAL_ADDRESS.to_owned(),
            },
            questions: Questions::default(),
            told_of_closing: false,
            told_of_missing: false,
        }
    }

    // ---- What stands there ----

    /// The link that is being made, as long as it stands in the place of "Status".
    fn linking(&self) -> Linking {
        match self.behind.linking() {
            Linking::Ended { .. } if self.link.seen => Linking::No,
            linking => linking,
        }
    }

    fn long_on(&self, which: usize) -> Option<&Long> {
        let (page, long) = self.long.as_ref()?;
        (*page == which).then_some(long)
    }

    fn parts(&self, which: usize, shown: &Shown) -> Vec<Part> {
        let clock = |unix| self.behind.clock(unix);
        let note = self.notes.get(&which).cloned();
        if let Some(long) = self.long_on(which) {
            return long::page(long);
        }
        match which {
            STATUS => {
                let telling = self.behind.telling();
                let said = note.clone().or_else(|| self.link.old.clone());
                if let Some(parts) = linking::page(&self.linking(), shown, telling, said) {
                    return parts;
                }
                if self.link.before {
                    let mut parts = linking::before(shown);
                    parts.extend(note);
                    return parts;
                }
                status::page(shown, &clock, note)
            }
            CHARACTERS if shown.nothing_read() => characters::nothing_read("Characters"),
            HOME_ASSISTANT if shown.nothing_read() => characters::nothing_read("Home Assistant"),
            CHARACTERS if !shown.agreed => characters::first_the_notice("Characters", shown),
            CHARACTERS => characters::page(shown, note),
            HOME_ASSISTANT if !shown.agreed => {
                characters::first_the_notice("Home Assistant", shown)
            }
            HOME_ASSISTANT => at_home::page(&at_home::View {
                shown,
                changing: self.at_home.changing,
                address: &self.at_home.address,
                busy: self.behind.busy(),
                trying: self.at_home.trying && self.behind.busy(),
                note,
            }),
            LOG => log::page(shown, &clock, note),
            _ => settings::page(shown, self.behind.telling(), note),
        }
    }

    /// What the answers on a page belong to. The name of the link is in it for who answers.
    fn mark(&self, which: usize, shown: &Shown) -> String {
        if which == STATUS {
            if let Linking::Question { attempt, .. } = self.linking() {
                return format!("try {attempt}");
            }
        }
        match which {
            STATUS | CHARACTERS | SETTINGS => match &shown.link {
                Some(link) => format!("{OF_LINK}{}", link.key_id),
                None => OF_LINK.to_owned(),
            },
            _ => String::new(),
        }
    }

    // ---- What came from the other threads ----

    /// Takes what is new, and tells the person of it.
    fn look(&mut self, ui: &dyn Ui) {
        for done in self.behind.done() {
            self.came(done, ui);
        }
        let shown = self.behind.shown();
        self.look_at_linking(ui);
        self.look_at_questions(&shown, ui);
        let asks = matches!(self.behind.linking(), Linking::Question { .. });
        if !asks && self.questions.waiting.is_empty() {
            ui.message_over();
        }
    }

    fn look_at_linking(&mut self, ui: &dyn Ui) {
        let linking = self.behind.linking();
        match &linking {
            Linking::No | Linking::Ended { .. } => {}
            // A new try: what came of it is not seen yet.
            _ => (self.link.before, self.link.seen) = (false, false),
        }
        if let Linking::Question { attempt, .. } = linking {
            if self.link.asked.replace(attempt) == Some(attempt) {
                return;
            }
            if self.open {
                ui.blink();
            } else {
                ui.message(
                    "One last question",
                    "This PC is almost linked. Click here to answer.",
                );
            }
        }
    }

    fn look_at_questions(&mut self, shown: &Shown, ui: &dyn Ui) {
        let link = shown.link.as_ref().map(|link| link.key_id.clone());
        let link = link.unwrap_or_default();
        if self.questions.link != link {
            self.questions = Questions {
                link,
                ..Questions::default()
            };
        }
        let waiting = characters::waiting(shown);
        if self.questions.waiting != waiting {
            self.questions.moved = self.behind.running();
        }
        // Who was told of is not told of again, also when the person wanted no message then.
        let told = &mut self.questions.told;
        let new = waiting.iter().filter(|&&uid| told.insert(uid)).count();
        self.questions.waiting = waiting;
        if new > 0 && shown.tell_of_new {
            ui.message(
                "A new character was found",
                "May it be sent to your account? Click here to answer.",
            );
        }
    }

    fn came(&mut self, done: Done, ui: &dyn Ui) {
        let from_menu = std::mem::take(&mut self.from_menu);
        let (page, part) = match done {
            Done::Kept => return,
            Done::OtherLink => self.failed(outcome::other_link()),
            Done::OtherSite => self.failed(outcome::other_site()),
            Done::NotAgreed => self.failed(outcome::not_agreed()),
            Done::NoPage => self.failed(outcome::no_page()),
            Done::StaysAway { .. } => (CHARACTERS, outcome::stays_away()),
            Done::File(error) => self.failed(outcome::file(error)),
            Done::Windows(error) => self.failed(outcome::windows(error)),
            Done::Unlinked(came) => (SETTINGS, outcome::unlinked(came)),
            Done::OldLinkOff(came) => {
                self.link.old = outcome::old_link_off(came);
                return;
            }
            Done::Preview { uid, body } => return self.long_came(uid.map(About::Next), body),
            Done::LastSent(body) => return self.long_came(Some(About::Last), body),
            Done::NoPreview(why) => {
                self.long = None;
                (CHARACTERS, outcome::no_preview(why))
            }
            Done::Connected(came) => {
                let part = outcome::connected(&came, &self.at_home.address);
                if came == ccomem_ha::SetupOutcome::Connected {
                    ui.put(Id::new(KEY), "");
                    self.at_home.changing = false;
                }
                (HOME_ASSISTANT, part)
            }
            Done::Tested(came) => {
                let address = match self.behind.shown().home_assistant {
                    HomeAssistant::On { address, .. } => address,
                    HomeAssistant::Off | HomeAssistant::KeyNotRead => String::new(),
                };
                (HOME_ASSISTANT, outcome::tested(&came, &address))
            }
            Done::HomeAssistantOff(came) => {
                self.at_home.changing = false;
                (HOME_ASSISTANT, outcome::turned_off(came))
            }
            Done::Reader(came) => (STATUS, outcome::reader(came)),
            Done::Setup(came) => {
                let page = if self.removes { SETTINGS } else { STATUS };
                match outcome::setup(came, self.removes) {
                    Some(part) => (page, part),
                    // It is removed, or nobody waits for setup any more.
                    None => return ui.end(),
                }
            }
            Done::OthersRead(came) => match outcome::others_read(came) {
                Some(part) => (SETTINGS, part),
                None => {
                    self.notes.remove(&SETTINGS);
                    return;
                }
            },
            Done::Report(text) => (self.report_on, outcome::copied(ui.copy(&text))),
        };
        self.notes.insert(page, part);
        if from_menu && !self.open {
            self.go(page, ui);
            ui.show();
        }
    }

    /// Something went wrong with a job that is not named. A long text that was waited for does
    /// not come any more.
    fn failed(&mut self, part: Part) -> (usize, Part) {
        if matches!(&self.long, Some((_, Long { body: None, .. }))) {
            self.long = None;
        }
        (self.which, part)
    }

    /// A long text is there, when somebody still waits for it.
    fn long_came(&mut self, about: Option<About>, body: Option<Vec<u8>>) {
        let waits = self.long.as_mut();
        let Some((page, long)) = waits.filter(|(_, long)| Some(&long.about) == about.as_ref())
        else {
            return;
        };
        if body.is_some() {
            long.body = body;
            return;
        }
        let of_last = long.about == About::Last;
        self.notes.insert(*page, outcome::nothing_to_show(of_last));
        self.long = None;
    }

    // ---- What the person does ----

    fn go(&mut self, page: usize, ui: &dyn Ui) {
        ui.go_to(page);
        if page != self.which {
            self.leave();
        }
        self.which = page;
    }

    /// The page that was there is gone, and with it what belonged to this moment only. What
    /// stands on another page waits there for the person.
    fn leave(&mut self) {
        self.notes.remove(&self.which);
        self.long = None;
        self.at_home.changing = false;
        self.link.before = false;
        if self.which == STATUS && matches!(self.behind.linking(), Linking::Ended { .. }) {
            self.link.seen = true;
        }
    }

    /// Says something on the page that is open.
    fn say(&mut self, part: Part) {
        self.notes.insert(self.which, part);
    }

    fn ask(&mut self, job: Job) -> bool {
        let taken = self.behind.ask(job);
        if !taken {
            self.say(outcome::busy());
        }
        taken
    }

    /// A button or a link. `key_id` is the link that was on the screen with it.
    fn pressed(&mut self, id: Id, key_id: &str, ui: &dyn Ui) {
        let Id { control, about } = id;
        self.notes.remove(&self.which);
        match control {
            READ_NOTICE => self.read_notice(ui),
            LINK => {
                self.go(STATUS, ui);
                // What stands there is about something else.
                self.notes.remove(&STATUS);
                (self.link.before, self.link.seen) = (true, true);
            }
            CHOOSE => self.go(CHARACTERS, ui),
            LOOK_AT_HOME_ASSISTANT => self.go(HOME_ASSISTANT, ui),
            LOOK_AT_SETTINGS => self.go(SETTINGS, ui),
            MY_DATA => _ = self.ask(Job::Open(Place::MyData)),
            OPTIONS => _ = self.ask(Job::Open(Place::Options)),
            WHERE_TO_GET => _ = self.ask(Job::Open(Place::HowToLink)),
            TIME_SETTINGS => _ = self.ask(Job::Open(Place::TimeSettings)),
            COPY_REPORT => {
                self.report_on = self.which;
                self.ask(Job::Report);
            }
            REPAIR => {
                if self.ask(Job::Repair) {
                    self.removes = false;
                    self.say(outcome::setup_is_open(false));
                }
            }
            REMOVE => {
                if self.ask(Job::Remove) {
                    self.removes = true;
                    self.say(outcome::setup_is_open(true));
                }
            }
            LET_OTHERS_READ | STOP_OTHERS => {
                let on = control == LET_OTHERS_READ;
                if self.ask(Job::OthersRead(on)) {
                    self.say(outcome::setup_asks(on));
                }
            }
            START_READER => _ = self.ask(Job::StartReader),
            QUIT => ui.end(),
            SEE_SENT => self.see(About::Last, Job::LastSent),
            SEE_FIRST => self.see(About::Next(about), Job::Preview(Some(about))),
            BACK => self.long = None,
            BEGIN | NOT_NOW | OPEN_AGAIN | CANCEL | COPY_ADDRESS | GO_ON | YES | NO | TRY_AGAIN
            | LINKED => self.pressed_while_linking(id, ui),
            SEND | DO_NOT_SEND => self.choose(key_id, about, control == SEND),
            CONNECT => self.connect(ui),
            CHANGE => {
                if let HomeAssistant::On { address, .. } = self.behind.shown().home_assistant {
                    self.at_home.address = address;
                }
                self.at_home.changing = true;
            }
            KEEP => self.at_home.changing = false,
            TEST => self.at_home.trying = self.ask(Job::TestMessage),
            TURN_OFF => _ = self.ask(Job::HomeAssistantOff),
            LOOK_AGAIN => {
                self.behind.look_again();
                let looks = has_work(&self.behind.shown());
                self.say(outcome::looks_again(looks));
            }
            UNLINK => self.unlink(key_id, ui),
            _ => {}
        }
    }

    fn pressed_while_linking(&mut self, id: Id, ui: &dyn Ui) {
        match id.control {
            BEGIN => {
                let label = proto::label_clean(&ui.typed(Id::new(LABEL)));
                if self.ask(Job::Link { label }) {
                    (self.link.before, self.link.seen) = (false, false);
                    self.link.old = None;
                }
            }
            TRY_AGAIN => (self.link.before, self.link.seen) = (true, true),
            NOT_NOW => (self.link.before, self.link.seen) = (false, true),
            LINKED => {
                self.link.seen = true;
                if !characters::waiting(&self.behind.shown()).is_empty() {
                    self.go(CHARACTERS, ui);
                }
            }
            OPEN_AGAIN => self.link_goes_on(Job::OpenAgain),
            CANCEL => {
                if !matches!(self.behind.linking(), Linking::No | Linking::Ended { .. }) {
                    self.link_goes_on(Job::CancelLink);
                }
            }
            COPY_ADDRESS => {
                if let Linking::Waiting {
                    address: Some(address),
                    ..
                } = self.behind.linking()
                {
                    self.say(outcome::address_copied(ui.copy(address.expose())));
                }
            }
            GO_ON => {
                let typed = Secret::new(ui.typed(Id::new(CODE)));
                self.link_goes_on(Job::TypedCode(typed));
            }
            YES | NO => {
                let (attempt, yes) = (id.about, id.control == YES);
                self.link_goes_on(Job::SaysYes { attempt, yes });
            }
            _ => {}
        }
    }

    /// Something for the link that is being made. When it came too late, the page shows already
    /// what became of that link.
    fn link_goes_on(&self, job: Job) {
        let _too_late = !self.behind.ask(job);
    }

    fn see(&mut self, about: About, job: Job) {
        if self.ask(job) {
            self.long = Some((self.which, Long { about, body: None }));
        }
    }

    fn choose(&mut self, key_id: &str, uid: u64, send: bool) {
        self.ask(Job::Choose {
            key_id: key_id.to_owned(),
            uid,
            send,
        });
    }

    fn read_notice(&mut self, ui: &dyn Ui) {
        let shown = self.behind.shown();
        let Ok(words) = notice(&shown.site) else {
            return;
        };
        let Ok(answer) = ui.notice(&words, shown.share, shown.agreed) else {
            return self.say(outcome::no_notice());
        };
        // A cancel changes nothing. And what is agreed to is the site that stood there.
        if answer.agreed {
            let site = shown.site;
            self.ask(Job::Agree { site, answer });
        }
    }

    fn connect(&mut self, ui: &dyn Ui) {
        // What stands there may not have been looked at yet.
        self.typed(ADDRESS, ui);
        let address = ui.typed(Id::new(ADDRESS));
        let key = ui.typed(Id::new(KEY));
        if address.trim().is_empty() || key.trim().is_empty() {
            return self.say(outcome::missing_key());
        }
        self.at_home.trying = self.ask(Job::Connect {
            address: Secret::new(address),
            key: Secret::new(key),
        });
    }

    fn unlink(&mut self, key_id: &str, ui: &dyn Ui) {
        let shown = self.behind.shown();
        let Some(link) = shown.link.filter(|link| link.key_id == key_id) else {
            return;
        };
        let at_home = match shown.home_assistant {
            HomeAssistant::Off => "",
            _ => "\n\nHome Assistant goes on. You turn it off on its own page.",
        };
        // Windows cuts a word that is wider than its question, so a long name stands there short.
        let text = format!(
            "Then nothing more goes to the account {} at {}. What the site has stays there until \
             you delete it: My data, then Options. If you link this PC again, you choose your \
             characters once more.{at_home}",
            words::short(&link.account),
            words::short(&link.site_name)
        );
        let answer = ui.ask(&Message {
            title: "CCOmem",
            main: "Unlink this PC?",
            text: &text,
            yes: "Unlink this PC",
            no: Some("Cancel"),
            box_text: None,
            default: DefaultButton::No,
        });
        match answer {
            Ok(answer) if answer.yes => {
                self.ask(Job::Unlink {
                    key_id: key_id.to_owned(),
                });
            }
            Ok(_) => {}
            Err(_) => self.say(outcome::not_asked()),
        }
    }

    fn ticked(&mut self, id: Id, on: bool, key_id: &str) {
        self.notes.remove(&self.which);
        let key_id = key_id.to_owned();
        match id.control {
            LIST => {
                let gone = self.behind.running().saturating_sub(self.questions.moved);
                if on && gone < MOVED {
                    return;
                }
                self.choose(&key_id, id.about, on);
            }
            SEND_NEW => _ = self.ask(Job::SendNew { key_id, on }),
            SIGN_IN => _ = self.ask(Job::SignIn(on)),
            TELL_OF_NEW => _ = self.ask(Job::TellOfNew(on)),
            SHARE => _ = self.ask(Job::Share(on)),
            _ => {}
        }
    }

    /// Something was typed. A key that stands in the field for the address is moved into its
    /// own at once, before anything is checked.
    fn typed(&mut self, control: u16, ui: &dyn Ui) {
        if control != ADDRESS && control != KEY {
            return;
        }
        let text = ui.typed(Id::new(control));
        let Some(typed) = at_home::take_apart(&text) else {
            if control == ADDRESS {
                self.at_home.address = text;
            }
            return;
        };
        if control == KEY && typed.address.is_none() {
            return;
        }
        if let Some(address) = typed.address {
            self.at_home.address = address;
        }
        ui.put(Id::new(ADDRESS), &self.at_home.address);
        if let Some(key) = typed.key {
            ui.put(Id::new(KEY), &key);
        }
    }

    /// The window was closed by its X. The first time it is said what goes on. As long as nobody
    /// is there to send to, that would be untrue, and who closes it then has to know that a step
    /// is missing: once in each run.
    fn closed(&mut self, ui: &dyn Ui) {
        self.open = false;
        self.leave();
        let shown = self.behind.shown();
        let goes_on = has_work(&shown);
        let told = match goes_on {
            true => self.told_of_closing || shown.told_of_closing,
            // A link that stands and still gives no work is one for a newer CCOmem. No step is
            // missing here then.
            false => {
                let stands = shown.link.as_ref().is_some_and(status::stands);
                self.told_of_missing || (shown.agreed && stands)
            }
        };
        if told {
            return;
        }
        let (main, text) = match goes_on {
            true => (
                "CCOmem goes on without its window.",
                "While the game runs it is read, and what you allowed is sent. To open this \
                 window again, click CCOmem in the Start menu. To end CCOmem, choose Quit CCOmem \
                 under Settings, or click the small arrow beside the clock, right-click the \
                 CCOmem icon and choose it there.",
            ),
            false => (
                "CCOmem is not ready yet.",
                "Nothing is sent before you have agreed to the notice and linked this PC. To go \
                 on with that, click CCOmem in the Start menu.",
            ),
        };
        // Escape and the X of this window mean "OK", so the button that says no says that.
        let answer = ui.ask(&Message {
            title: "CCOmem",
            main,
            text,
            yes: "Quit CCOmem",
            no: Some("OK"),
            box_text: None,
            default: DefaultButton::No,
        });
        let Ok(answer) = answer else {
            return;
        };
        match goes_on {
            true => {
                self.told_of_closing = true;
                self.behind.ask(Job::ToldOfClosing);
            }
            false => self.told_of_missing = true,
        }
        if answer.yes {
            ui.end();
        }
    }
}

/// Whether the game is read and sent to anybody: the notice is agreed to, and there is a link
/// that stands or the person's own Home Assistant.
fn has_work(shown: &Shown) -> bool {
    let linked = shown.link.as_ref().is_some_and(|link| link.ended.is_none());
    shown.agreed && (linked || matches!(shown.home_assistant, HomeAssistant::On { .. }))
}

/// How the mark of a page begins that belongs to a link. What follows is the name of its key.
const OF_LINK: &str = "link ";

impl Pages for MainWindow {
    fn names(&self) -> Vec<String> {
        let waiting = characters::waiting(&self.behind.shown()).len();
        let last_question = matches!(self.behind.linking(), Linking::Question { .. });
        let with = |name: &str, number: usize| match number {
            0 => name.to_owned(),
            _ => format!("{name} ({number})"),
        };
        vec![
            with("Status", last_question.into()),
            with("Characters", waiting),
            "Home Assistant".to_owned(),
            "Log".to_owned(),
            "Settings".to_owned(),
        ]
    }

    fn page(&self, which: usize) -> Page {
        let shown = self.behind.shown();
        Page {
            mark: self.mark(which, &shown),
            parts: self.parts(which, &shown),
        }
    }

    fn icon(&self) -> IconState {
        if let Linking::Question { .. } = self.behind.linking() {
            return IconState {
                sign: Sign::Trouble,
                tip: "CCOmem: one last question waits for you".to_owned(),
            };
        }
        let shown = self.behind.shown();
        let sign = match State::of(&shown) {
            State::WaitsForTheGame => Sign::Nothing,
            _ => self.headline(&shown).mark.sign,
        };
        IconState {
            sign,
            tip: format!("CCOmem: {}", self.headline(&shown).text),
        }
    }

    fn menu(&self) -> Vec<MenuRow> {
        let item = |id, words: &str, main| MenuRow::Item {
            id,
            words: words.to_owned(),
            main,
        };
        let shown = self.behind.shown();
        let how = match (State::of(&shown), shown.facts.upload.time) {
            (State::Good(sent), Some(time)) => format!(
                "Sending {}, last {}",
                words::count(sent as u64, "character", "characters"),
                words::ago(shown.now, time)
            ),
            _ => self.headline(&shown).text,
        };
        let mut rows = vec![
            item(MENU_OPEN, "Open CCOmem", true),
            MenuRow::Words(how),
            MenuRow::Line,
        ];
        if shown.agreed && shown.link.is_some() {
            rows.push(item(MENU_MY_DATA, "Open My data on the site", false));
            rows.push(MenuRow::Line);
        }
        rows.push(item(MENU_QUIT, "Quit CCOmem", false));
        rows
    }

    fn heard(&mut self, event: Event, ui: &dyn Ui) {
        self.look(ui);
        match event {
            Event::Opened => {
                self.open = true;
                if let Linking::Question { .. } = self.behind.linking() {
                    self.go(STATUS, ui);
                }
            }
            Event::Closed => self.closed(ui),
            Event::Page(which) => {
                self.leave();
                self.which = which;
            }
            Event::Pressed { id, mark } => {
                // Whoever wants to stop is not asked what stood there.
                if matches!(id.control, CANCEL | QUIT) || self.stands_there(id, &mark) {
                    let key_id = mark.strip_prefix(OF_LINK).unwrap_or_default();
                    self.pressed(id, key_id, ui);
                }
            }
            Event::Ticked { id, on, mark } => {
                if self.stands_there(id, &mark) {
                    let key_id = mark.strip_prefix(OF_LINK).unwrap_or_default();
                    self.ticked(id, on, key_id);
                }
            }
            Event::Typed(id) => self.typed(id.control, ui),
            Event::Menu(MENU_OPEN) => ui.show(),
            Event::Menu(MENU_MY_DATA) => {
                self.from_menu = self.ask(Job::Open(Place::MyData));
                if !self.from_menu {
                    ui.show();
                }
            }
            Event::Menu(MENU_QUIT) => ui.end(),
            Event::Menu(_) | Event::Woken => {}
            Event::MessageClicked => {
                let to = match self.behind.linking() {
                    Linking::Question { .. } => STATUS,
                    _ if self.questions.waiting.is_empty() => STATUS,
                    _ => CHARACTERS,
                };
                self.go(to, ui);
                ui.show();
            }
        }
    }
}

impl MainWindow {
    fn headline(&self, shown: &Shown) -> Headline {
        headline(shown, &|unix| self.behind.clock(unix))
    }

    /// Whether the page that the person saw is the one that is there, and has what they used.
    fn stands_there(&self, id: Id, mark: &str) -> bool {
        let page = self.page(self.which);
        page.mark == mark && page.ids().contains(&id)
    }
}
