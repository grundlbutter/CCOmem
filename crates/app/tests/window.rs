//! The pages of the window, held against states that are made up: what stands there, and what
//! comes of a click. No window is made here.

#[path = "window/made_up.rs"]
mod made_up;

use ccomem_app::address::AddressError;
use ccomem_app::jobs::{Done, Job, Linking, Place, Secret};
use ccomem_app::link::{NotLinked, Unlinked};
use ccomem_app::programs::Setup;
use ccomem_app::proto::Refusal;
use ccomem_app::shown::{Came, Character, Facts, GameReader, HomeAssistant, Life, LinkEnd, Shown};
use ccomem_app::state::{Choice, StateError, Trouble};
use ccomem_app::web::WebError;
use ccomem_app::window::{headline, MainWindow, State};
use ccomem_ha::{OffOutcome, SetupOutcome, TestOutcome, Verdict};
use ccomem_notice::{Answer, Notice};
use ccomem_ports::WebFailure;
use ccomem_win_ui::{
    Button, ButtonKind, Event, FieldKind, Id, Look, MenuRow, Message, MessageAnswer, Page, Pages,
    Part, Sign, Ui, UiError,
};
use ccomem_win_user::SignIn;
use made_up::*;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::time::Duration;

const STATUS: usize = 0;
const CHARACTERS: usize = 1;
const AT_HOME: usize = 2;
const LOG: usize = 3;
const SETTINGS: usize = 4;

/// A window on no screen. What the pages ask of it is written down.
#[derive(Default)]
struct Screen {
    fields: RefCell<HashMap<Id, String>>,
    went_to: Cell<Option<usize>>,
    messages: RefCell<Vec<String>>,
    /// Whether the last message is no longer needed.
    message_over: Cell<bool>,
    asked: RefCell<Vec<String>>,
    /// Whether the person presses the button that says yes.
    yes: Cell<bool>,
    /// Windows shows no question.
    no_question: Cell<bool>,
    notice: Cell<Option<Answer>>,
    /// What was shown with the notice: the choice, and whether it was agreed before.
    notice_with: Cell<Option<(bool, bool)>>,
    copied: RefCell<Vec<String>>,
    blinked: Cell<usize>,
    opened: Cell<usize>,
    ended: Cell<bool>,
}

impl Ui for Screen {
    fn redraw(&self) {}

    fn show(&self) {
        self.opened.set(self.opened.get() + 1);
    }

    fn go_to(&self, page: usize) {
        self.went_to.set(Some(page));
    }

    fn typed(&self, field: Id) -> String {
        self.fields
            .borrow()
            .get(&field)
            .cloned()
            .unwrap_or_default()
    }

    fn put(&self, field: Id, text: &str) {
        self.fields.borrow_mut().insert(field, text.to_owned());
    }

    fn message(&self, title: &str, text: &str) {
        self.message_over.set(false);
        self.messages.borrow_mut().push(format!("{title}. {text}"));
    }

    fn message_over(&self) {
        self.message_over.set(true);
    }

    fn ask(&self, message: &Message<'_>) -> Result<MessageAnswer, UiError> {
        let (no, main) = (message.no.unwrap_or(""), message.main);
        let all = [main, message.text, message.yes, no].join("|");
        // Windows cuts a word that is wider than its question, and the kit refuses it.
        let longest = all.split(|sign: char| sign.is_whitespace() || sign == '|');
        assert!(longest.map(|word| word.chars().count()).max() <= Some(36));
        self.asked.borrow_mut().push(all);
        assert_eq!(message.default, ccomem_win_ui::DefaultButton::No);
        if self.no_question.get() {
            return Err(UiError::NoDesktop);
        }
        Ok(MessageAnswer {
            yes: self.yes.get(),
            box_ticked: false,
        })
    }

    fn notice(&self, _: &Notice, share_now: bool, again: bool) -> Result<Answer, UiError> {
        self.notice_with.set(Some((share_now, again)));
        self.notice.get().ok_or(UiError::NoDesktop)
    }

    fn copy(&self, text: &str) -> bool {
        self.copied.borrow_mut().push(text.to_owned());
        true
    }

    fn blink(&self) {
        self.blinked.set(self.blinked.get() + 1);
    }

    fn end(&self) {
        self.ended.set(true);
    }
}

/// A person at the window.
struct Person {
    program: Rc<MadeUp>,
    window: MainWindow,
    screen: Screen,
    which: usize,
}

impl Person {
    fn at(which: usize, shown: Shown) -> Person {
        let program = MadeUp::new(shown);
        let window = MainWindow::before(Box::new(Given(Rc::clone(&program))));
        let mut person = Person {
            program,
            window,
            screen: Screen::default(),
            which: STATUS,
        };
        person.hear(Event::Opened);
        person.go(which);
        person
    }

    fn hear(&mut self, event: Event) {
        self.window.heard(event, &self.screen);
        if let Some(page) = self.screen.went_to.take() {
            self.which = page;
        }
    }

    fn go(&mut self, which: usize) {
        self.which = which;
        self.hear(Event::Page(which));
    }

    fn page(&self) -> Page {
        self.window.page(self.which)
    }

    /// All words of the page, a line for each part.
    fn read(&self) -> String {
        words(&self.page()).join("\n")
    }

    fn button(&self, words: &str) -> Button {
        let page = self.page();
        let all = buttons(&page);
        let found = all.iter().find(|button| button.words == words);
        found
            .unwrap_or_else(|| panic!("no button {words}:\n{}", self.read()))
            .clone()
    }

    fn press(&mut self, words: &str) {
        let (id, mark) = (self.button(words).id, self.page().mark);
        self.hear(Event::Pressed { id, mark });
    }

    fn tick(&mut self, words: &str, on: bool) {
        let page = self.page();
        let id = flat(&page).iter().find_map(|part| match part {
            Part::Tick { id, words: its, .. } if its.starts_with(words) => Some(*id),
            _ => None,
        });
        let (id, mark) = (id.expect("a box"), page.mark);
        self.hear(Event::Ticked { id, on, mark });
    }

    fn field(&self, name: &str) -> Id {
        let page = self.page();
        let id = flat(&page).iter().find_map(|part| match part {
            Part::Field(field) if field.name.contains(name) => Some(field.id),
            _ => None,
        });
        id.unwrap_or_else(|| panic!("no field {name}:\n{}", self.read()))
    }

    /// Types into a field, as the window tells it.
    fn type_into(&mut self, name: &str, text: &str) {
        let id = self.field(name);
        self.screen.put(id, text);
        self.hear(Event::Typed(id));
    }

    fn jobs(&self) -> Vec<Job> {
        self.program.asked.take()
    }

    fn link(&mut self, linking: Linking) {
        self.program.linking.replace(linking);
        self.hear(Event::Woken);
    }

    fn done(&mut self, done: Done) {
        self.program.done.borrow_mut().push(done);
        self.hear(Event::Woken);
    }

    fn change(&mut self, change: impl FnOnce(&mut Shown)) {
        change(&mut self.program.shown.borrow_mut());
        self.hear(Event::Woken);
    }
}

fn flat(page: &Page) -> Vec<Part> {
    let mut all = Vec::new();
    for part in &page.parts {
        match part {
            Part::Panel { parts, .. } => all.extend(parts.iter().cloned()),
            other => all.push(other.clone()),
        }
    }
    all
}

/// The buttons of a page, and the words that can be clicked like one.
fn buttons(page: &Page) -> Vec<Button> {
    let mut all = Vec::new();
    for part in flat(page) {
        match part {
            Part::Row { button, .. } => all.extend(button),
            Part::Buttons(buttons) => all.extend(buttons),
            Part::Link { id, words } => all.push(Button::new(id, &words)),
            _ => {}
        }
    }
    all
}

/// The texts of a page that are drawn as they are.
fn plain_words(page: &Page) -> Vec<String> {
    let mut all = Vec::new();
    for part in flat(page) {
        match part {
            Part::Text { text, .. } | Part::Row { text, .. } | Part::Sheet { text, .. } => {
                all.push(text)
            }
            Part::List { rows, .. } => all.extend(rows.into_iter().flat_map(|row| row.cells)),
            Part::Log { rows, .. } => all.extend(rows.into_iter().map(|row| row.text)),
            // The window draws the letter `&` of a link as it is.
            Part::Link { words, .. } => all.push(words),
            _ => {}
        }
    }
    all
}

/// The texts that Windows may draw in another way, or that stand outside of the page.
fn other_words(page: &Page) -> Vec<String> {
    let mut all = Vec::new();
    for part in flat(page) {
        match part {
            Part::Row { button, mark, .. } => {
                all.push(mark.word);
                all.extend(button.map(|button| button.words));
            }
            Part::Buttons(buttons) => all.extend(buttons.into_iter().map(|one| one.words)),
            Part::Tick { words, .. } => all.push(words),
            Part::Field(field) => {
                all.push(field.name);
                if let FieldKind::Plain { text } | FieldKind::ReadOnly { text } = field.kind {
                    all.push(text);
                }
            }
            Part::List { heads, .. } => all.extend(heads),
            _ => {}
        }
    }
    all
}

fn words(page: &Page) -> Vec<String> {
    [plain_words(page), other_words(page)].concat()
}

/// The ways in which a try to link can fail, and the state of each.
fn failures() -> Vec<NotLinked> {
    let file = StateError {
        name: "link.json",
        trouble: Trouble::Write,
        code: 5,
    };
    let windows = ccomem_win_user::Error::Input { call: "a call" };
    vec![
        NotLinked::Already,
        NotLinked::State(file),
        NotLinked::NoSite(WebError::NotSent),
        NotLinked::NotASite,
        NotLinked::Upload(AddressError::Port),
        NotLinked::Windows(windows),
        NotLinked::NoListener,
        NotLinked::NoCode,
        NotLinked::Refused(Refusal::Clock { now: NOW }),
        NotLinked::Refused(Refusal::TryLater),
        NotLinked::Refused(Refusal::Signature),
        NotLinked::NotUnderstood,
        NotLinked::NoBrowser,
        NotLinked::No,
        NotLinked::Cancelled,
        NotLinked::NoAnswer,
        NotLinked::NotSeen,
        NotLinked::EndedThere,
    ]
}

/// The states of linking.
fn all_linking() -> Vec<Linking> {
    let Linking::Waiting {
        code,
        left,
        goes_to,
        ..
    } = waiting()
    else {
        unreachable!();
    };
    let typing = |address: Option<&str>, wrong| Linking::Waiting {
        code: code.clone(),
        left,
        goes_to: goes_to.clone(),
        address: address.map(|text| Secret::new(text.to_owned())),
        may_type: true,
        wrong,
    };
    let mut all = vec![
        Linking::Opening,
        waiting(),
        typing(None, false),
        typing(Some("https://cco.ccoverwatch.com/link#made-up"), true),
        last_question(),
        Linking::Finishing {
            waits_for_browser: false,
        },
        Linking::Finishing {
            waits_for_browser: true,
        },
        Linking::Cancelling,
        ended(Ok(())),
    ];
    all.extend(failures().into_iter().map(|why| ended(Err(why))));
    all
}

/// Every headline: how it comes about, its sign, its words, the line below it, its button.
#[rustfmt::skip]
fn table() -> Vec<(Shown, State, Sign, &'static str, &'static str, &'static str)> {
    let with = |change: &dyn Fn(&mut Shown)| {
        let mut shown = good();
        change(&mut shown);
        shown
    };
    let reader = |reader| with(&|shown| shown.facts.reader = reader);
    let ended = |end| with(&|shown| shown.link.as_mut().unwrap().ended = Some(end));
    let game = |change: &dyn Fn(&mut ccomem_app::reader::Counts)| with(&|shown| {
        let mut counts = ccomem_app::reader::Counts { read: 1, ..counts(2) };
        change(&mut counts);
        shown.facts.game = Some(counts);
    });
    let file = |trouble| with(&|shown| {
        shown.trouble = Some(StateError { name: "link.json", trouble, code: 5 });
    });
    let sending = |came, next: Option<u64>, later: Option<u64>| with(&|shown| {
        (shown.facts.upload, shown.facts.upload.next) = (upload(came), None);
        shown.facts.upload.next = next.map(|next| NOW + next);
        shown.facts.upload.later = later.map(|later| NOW + later);
    });
    let (no_game, nobody) = (
        |shown: &mut Shown| {
            shown.facts.game = Some(counts(0));
            shown.facts.in_world.clear();
        },
        |shown: &mut Shown| {
            shown.facts.game = Some(ccomem_app::reader::Counts { read: 0, no_character: 1, ..counts(1) });
            shown.facts.in_world.clear();
        },
    );
    let fails = |change: &dyn Fn(&mut Shown)| with(&|shown| {
        shown.home_assistant = home_assistant();
        shown.facts.tried = tried("refused");
        change(shown);
    });
    use Sign::{Good, Trouble as Stop, Waiting as Wait};
    let first = upload(Came::NoneYet);
    vec![
        (with(&|shown| shown.life = Life::InConsole), State::InConsole, Stop,
            "CCOmem already runs in a console window",
            "That is a window with white text on black. Close it, then open CCOmem again.", "Close"),
        (Shown::default(), State::Starting, Wait,
            "One moment: CCOmem is looking",
            "This takes up to 15 seconds after the start.", ""),
        (file(Trouble::Broken), State::OwnFiles, Stop,
            "CCOmem cannot read its own files",
            "So nothing is sent. Restart the PC. If this stays, please send a report.", "Copy for a report"),
        (file(Trouble::Write), State::OwnFilesFull, Stop,
            "CCOmem cannot write its own files",
            "So nothing is sent. Is the disk full? If not, restart the PC. If this stays, send a report.", "Copy for a report"),
        (Shown { agreed: false, ..agreed() }, State::NotAgreed, Stop,
            "First read what happens with your data",
            "CCOmem reads and sends nothing before you have read the notice and clicked I agree.", "Read the notice"),
        (reader(GameReader::Missing), State::ReaderMissing, Stop,
            "A part of CCOmem is missing: the game reader",
            "It looks at the game for CCOmem. A virus scanner may have removed it. Setup puts it back.", "Repair CCOmem"),
        (reader(GameReader::AnotherProgram), State::ReaderStranger, Stop,
            "Another program answers for the game reader",
            "Nothing is read or sent. Restart the PC. If it stays so, an administrator has to find that program.", ""),
        (reader(GameReader::NotRunning), State::ReaderNotRunning, Stop,
            "The game reader is not running",
            "It is the part of CCOmem that looks at the game. Nothing new is read until it runs.", "Start it"),
        (reader(GameReader::DoesNotStart), State::ReaderDoesNotStart, Stop,
            "The game reader does not start",
            "Restart this PC. If it still does not start then, repair CCOmem. Your link stays.", "Repair CCOmem"),
        (reader(GameReader::NoAnswer), State::ReaderNoAnswer, Stop,
            "The game reader gives no answer that CCOmem can use",
            "Restart this PC. If this stays, repair CCOmem. Your link stays.", "Repair CCOmem"),
        (agreed(), State::NotLinked, Stop,
            "This PC is not linked to your account yet",
            "Nothing is sent before that. Your browser opens, you sign in to cco.ccoverwatch.com and click Link.", "Link this PC"),
        (ended(LinkEnd::OnTheSite), State::EndedOnTheSite, Stop,
            "The link of this PC was ended on the site",
            "You or an admin did that there. Link this PC again, then choose your characters once more.", "Link this PC again"),
        (ended(LinkEnd::OutOfStep), State::LinkAgain, Stop,
            "This PC has to be linked again",
            "The old link does not work any more. After linking, choose your characters once more.", "Link this PC again"),
        (ended(LinkEnd::KeyGone), State::LinkAgain, Stop,
            "This PC has to be linked again",
            "The old link does not work any more. After linking, choose your characters once more.", "Link this PC again"),
        (ended(LinkEnd::NotConfirmed), State::LinkAgain, Stop,
            "This PC has to be linked again",
            "The old link does not work any more. After linking, choose your characters once more.", "Link this PC again"),
        (ended(LinkEnd::TooOld), State::TooOld, Stop,
            "This CCOmem is too old for the site",
            "Nothing goes to the site. Get the new CCOmem and install it over this one. Your link stays.", "Where to get it"),
        (game(&|counts| counts.unknown_build = 1), State::UnknownBuild, Stop,
            "CCOmem does not know this version of the game yet",
            "The game was updated, and this CCOmem cannot read the new one. A report helps to make a CCOmem that can.", "Copy for a report"),
        ({
            let mut shown = game(&|counts| counts.unknown_build = 1);
            shown.facts.newest = Some("0.3.0".into());
            shown
        }, State::UnknownBuildNewer, Stop,
            "CCOmem does not know this version of the game yet",
            "There is a new CCOmem that may know it. Install it over this one. Your link stays.", "Where to get it"),
        (game(&|counts| counts.refused = 1), State::Refused, Stop,
            "Windows does not let CCOmem look at the game",
            "Close the game and start it again. If this stays, restart the PC.", ""),
        (game(&|counts| counts.stopped = 1), State::Stopped, Stop,
            "CCOmem stopped reading this game window",
            "Two things in it did not fit together, so it reads no more of it. Close the game and start it again.", ""),
        (game(&|counts| counts.unreadable = 1), State::Unreadable, Stop,
            "CCOmem cannot read the game yet",
            "Enter the world with a character and wait a minute. If this stays, start the game again.", ""),
        (linked(vec![alpha(Choice::NotAsked)]), State::FirstWaits(1), Stop,
            "Nothing goes to the site yet: choose your characters",
            "CCOmem found Alpha. Nothing of it goes to the site before you say yes.", "Choose characters"),
        (linked(vec![alpha(Choice::NotAsked), bravo(Choice::NotAsked)]), State::FirstWaits(2), Stop,
            "Nothing goes to the site yet: choose your characters",
            "CCOmem found 2 characters. Nothing of them goes to the site before you say yes.", "Choose characters"),
        // In the evening the game is closed, and the question is still the first thing.
        ({
            let mut shown = linked(vec![alpha(Choice::Send), bravo(Choice::NotAsked)]);
            no_game(&mut shown);
            shown
        }, State::Waits(1), Stop,
            "A new character waits for your answer",
            "Bravo does not go to the site before you say yes. Your other characters go on as before.", "Choose characters"),
        (linked(vec![alpha(Choice::Send), bravo(Choice::NotAsked), charlie(Choice::NotAsked)]), State::Waits(2), Stop,
            "2 new characters wait for your answer",
            "They do not go to the site before you say yes. Your other characters go on as before.", "Choose characters"),
        // The question comes first, and it does not hide that nothing gets through.
        ({
            let mut shown = sending(Came::Clock, None, None);
            shown.characters.push(charlie(Choice::NotAsked));
            shown
        }, State::Waits(1), Stop,
            "A new character waits for your answer",
            "Charlie does not go to the site before you say yes. The others do not get through: see Last upload.", "Choose characters"),
        ({
            let mut shown = sending(Came::Wait, Some(4 * MINUTE), None);
            shown.characters.push(charlie(Choice::NotAsked));
            shown
        }, State::Waits(1), Stop,
            "A new character waits for your answer",
            "Charlie does not go to the site before you say yes. Your other characters go on as before.", "Choose characters"),
        (linked(vec![alpha(Choice::Never)]), State::NoneAllowed, Stop,
            "None of your characters goes to the site",
            "You said no to all of them. You can change that at any time.", "Choose characters"),
        (linked(vec![alpha(Choice::Skipped)]), State::KeptAway, Stop,
            "None of your characters goes to the site",
            "The site keeps them away, usually because you deleted them there. You can change that.", "Choose characters"),
        (sending(Came::NoAnswer { not_secure: false }, Some(4 * MINUTE), None), State::NoAnswer, Stop,
            "The site did not answer",
            "Is this PC online? CCOmem tries again by itself in 4 minutes. Nothing is lost.", ""),
        (sending(Came::NoAnswer { not_secure: true }, Some(4 * MINUTE), None), State::NotSecure, Stop,
            "The site did not answer",
            "Is this PC online, and is its clock right? CCOmem tries again by itself in 4 minutes.", ""),
        (sending(Came::Wait, Some(4 * MINUTE), None), State::SiteWaits, Wait,
            "The site asked CCOmem to wait",
            "You have nothing to do. It goes on by itself at 22:50. Nothing is lost.", ""),
        (sending(Came::NotUsable, None, None), State::NotUsable, Stop,
            "The site could not use the last upload",
            "That is a fault in CCOmem or on the site, not yours. Please send a report.", "Copy for a report"),
        (sending(Came::NotUnderstood, None, None), State::NotUnderstood, Stop,
            "The site gave an answer that CCOmem does not know",
            "CCOmem tries again by itself. If this stays, please send a report.", "Copy for a report"),
        (sending(Came::NotFit, None, None), State::NotFit, Stop,
            "CCOmem cannot send what it has read",
            "Nothing of it left this PC. That is a fault in CCOmem, not yours. Please send a report.", "Copy for a report"),
        (sending(Came::Clock, None, None), State::ClockAhead, Stop,
            "The time on this PC is wrong",
            "The clock may look right while the time zone is wrong. Set both, then wait about a minute.", "Open the time settings"),
        (sending(Came::Clock, None, Some(4 * MINUTE)), State::ClockCured(NOW + 4 * MINUTE), Wait,
            "The clock is right again: sending waits until 22:50",
            "What was read before carries a later time, and the site takes it only then. You have nothing to do.", ""),
        (sending(Came::Clock, None, Some(2 * HOUR)), State::ClockCured(NOW + 2 * HOUR), Wait,
            "The clock is right again: sending waits until 2 Jan, 00:46",
            "What was read before carries a later time, and the site takes it only then. You have nothing to do.", ""),
        ({
            let mut shown = linked(vec![alpha(Choice::Send)]);
            shown.facts.upload = first.clone();
            shown
        }, State::FirstUpload, Wait,
            "Almost there: the first upload is on its way",
            "It goes out within about a minute. Then you find Alpha on the site, under My data.", ""),
        (with(&|shown| shown.facts.upload = first.clone()), State::FirstUpload, Wait,
            "Almost there: the first upload is on its way",
            "It goes out within about a minute. Then you find your characters on the site, under My data.", ""),
        (with(&|shown| shown.home_assistant = HomeAssistant::KeyNotRead), State::HomeAssistantKey, Stop,
            "Home Assistant does not get your characters",
            "The key for it cannot be read on this PC. Give CCOmem the key once more.", "Look at Home Assistant"),
        (fails(&|_| {}), State::HomeAssistantFails, Stop,
            "Home Assistant does not get your characters",
            "It did not take the last message. CCOmem tries again by itself.", "Look at Home Assistant"),
        (reader(GameReader::Looking), State::Looking, Wait,
            "One moment: CCOmem is looking",
            "This takes up to 15 seconds after the start.", ""),
        ({
            let mut shown = linked(Vec::new());
            no_game(&mut shown);
            shown
        }, State::StartTheGame, Wait,
            "Ready. Now start the game",
            "Enter the world with a character. CCOmem then asks you here whether it may be sent.", ""),
        ({
            let mut shown = at_home();
            shown.characters.clear();
            no_game(&mut shown);
            shown
        }, State::StartTheGame, Wait,
            "Ready. Now start the game",
            "Enter the world with a character. Your Home Assistant then shows it.", ""),
        (with(&no_game), State::WaitsForTheGame, Wait,
            "Ready: CCOmem waits for the game",
            "Nothing is wrong. It goes on by itself as soon as you play.", ""),
        (with(&nobody), State::NobodyInTheWorld, Wait,
            "The game is open, but nobody is in the world yet",
            "Enter the world with a character. CCOmem sees it within about 15 seconds.", ""),
        ({
            let mut shown = linked(vec![charlie(Choice::Never), alpha(Choice::Send)]);
            shown.characters[1].seen = None;
            shown
        }, State::AllowedNotSeen, Wait,
            "Ready: CCOmem waits for a character that you allowed",
            "None of them was seen here yet. Enter the world with one, and it is sent by itself.", ""),
        (good(), State::Good(2), Good,
            "All good: 2 characters are being sent",
            "About once a minute while you play, and only when something changed.", "Open My data"),
        ({
            let mut shown = linked(vec![alpha(Choice::Send)]);
            shown.facts.upload = upload(Came::Taken);
            shown
        }, State::Good(1), Good,
            "All good: 1 character is being sent",
            "About once a minute while you play, and only when something changed.", "Open My data"),
        ({
            let mut shown = at_home();
            shown.facts.tried = None;
            shown
        }, State::FirstMessage, Wait,
            "Almost there: the first message is on its way",
            "Your Home Assistant gets it within about a minute.", ""),
        (at_home(), State::GoodAtHome, Good,
            "All good: Home Assistant gets your characters",
            "This PC is not linked to the site, and Home Assistant does not need that.", ""),
        (sending(Came::Ended, None, None), State::NotKnown, Stop,
            "Nothing is sent at the moment",
            "CCOmem does not know why. Please send a report.", "Copy for a report"),
    ]
}

/// What holds for every headline.
fn fits(shown: &Shown) -> ccomem_app::window::Headline {
    let head = headline(shown, &clock);
    let long = |text: &str| text.chars().count();
    assert!((1..=60).contains(&long(&head.text)), "{}", head.text);
    assert!((1..=110).contains(&long(&head.line)), "{}", head.line);
    assert!(!head.mark.word.is_empty());
    head
}

#[test]
fn the_table_of_headlines() {
    for (shown, state, sign, text, line, button) in table() {
        assert_eq!(State::of(&shown), state);
        let head = fits(&shown);
        assert_eq!(
            (head.mark.sign, &*head.text, &*head.line),
            (sign, text, line)
        );
        let words = head.button.as_ref().map_or("", |button| &button.words);
        assert_eq!(words, button, "{text}");
        // The page begins with it, and has no other button with the same words.
        let page = Person::at(STATUS, shown).page();
        let Some(Part::Row { look, text, .. }) = page.parts.first() else {
            panic!("no headline");
        };
        assert_eq!((look, text), (&Look::Large, &head.text));
    }
}

/// The README says of every headline what to do. It names each with the window's own words.
#[test]
fn the_readme_names_every_headline() {
    let readme = include_str!("../../../README.md");
    let from = readme.find("| The large line | What you do |").unwrap();
    let rows = readme[from..]
        .lines()
        .take_while(|line| line.starts_with('|'));
    let cells = rows.filter_map(|row| row.split('|').nth(1));
    let named: Vec<&str> = cells
        .flat_map(|cell| cell.split('"').skip(1).step_by(2))
        .map(|words| words.trim_end_matches("...").trim_end())
        .collect();
    let bare = |text: &str| -> String {
        text.trim_start_matches(|sign: char| sign.is_ascii_digit())
            .to_owned()
    };
    let begins = |text: &str, words: &str| bare(text).starts_with(&bare(words));
    for (shown, ..) in table() {
        let text = fits(&shown).text;
        assert!(named.iter().any(|words| begins(&text, words)), "{text}");
    }
    for words in named {
        let mut all = table().into_iter().map(|(shown, ..)| fits(&shown).text);
        assert!(all.any(|text| begins(&text, words)), "{words}");
    }
}

/// Every mixture of what can be known has a sentence, and "All good" is earned.
#[test]
fn no_state_is_without_a_headline() {
    let readers = [
        GameReader::NotAsked,
        GameReader::Looking,
        GameReader::Running,
        GameReader::NotRunning,
    ];
    let games = [None, Some(0), Some(1)];
    let cames = [
        Came::NoneYet,
        Came::Taken,
        Came::NoAnswer { not_secure: false },
        Came::NotUnderstood,
        Came::Wait,
        Came::NotUsable,
        Came::NotFit,
        Came::Clock,
        Came::Ended,
    ];
    let choices = [
        None,
        Some(Choice::Send),
        Some(Choice::Never),
        Some(Choice::NotAsked),
        Some(Choice::Skipped),
    ];
    let homes = [
        HomeAssistant::Off,
        home_assistant(),
        HomeAssistant::KeyNotRead,
    ];
    let ends = [None, Some(LinkEnd::OnTheSite), Some(LinkEnd::TooOld)];
    let (mut all, mut not_known) = (0, 0);
    for reader in readers {
        for game in games {
            for came in cames {
                for choice in choices {
                    for home in &homes {
                        for word in [None, Some("taken"), Some("timed-out")] {
                            for (is_linked, end) in [(false, None)]
                                .into_iter()
                                .chain(ends.map(|end| (true, end)))
                            {
                                let who = choice.map(alpha).into_iter().collect();
                                let mut shown = linked(who);
                                if game != Some(1) {
                                    shown.facts.in_world.clear();
                                }
                                shown.facts = Facts {
                                    reader,
                                    game: game.map(counts),
                                    upload: upload(came),
                                    tried: word.and_then(tried),
                                    ..shown.facts
                                };
                                shown.home_assistant = home.clone();
                                match is_linked {
                                    true => shown.link.as_mut().unwrap().ended = end,
                                    false => shown.link = None,
                                }
                                let head = fits(&shown);
                                all += 1;
                                not_known += usize::from(State::of(&shown) == State::NotKnown);
                                if head.mark.sign != Sign::Good {
                                    continue;
                                }
                                let on = matches!(home, HomeAssistant::On { .. });
                                assert!(reader == GameReader::Running && game == Some(1));
                                assert!(!on || word != Some("timed-out"));
                                assert!(match is_linked {
                                    true => {
                                        end.is_none()
                                            && came == Came::Taken
                                            && choice == Some(Choice::Send)
                                    }
                                    false => on && word == Some("taken"),
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(all, 4 * 3 * 9 * 5 * 3 * 3 * 4);
    // Only an end of the link that nobody gave a reason for.
    assert!(not_known > 0 && not_known < all / 100, "{not_known}");
}

/// A name of 64 wide letters leaves the line short enough, and stands in no headline.
#[test]
fn a_long_name_breaks_no_line() {
    let long = "\u{4e2d}".repeat(64);
    for choice in [Choice::NotAsked, Choice::Send] {
        for others in [vec![], vec![bravo(Choice::Send)]] {
            let mut all = vec![character(1, &long, 1, choice)];
            all.extend(others);
            let mut shown = linked(all);
            shown.facts.upload = upload(Came::NoneYet);
            let head = fits(&shown);
            assert!(!head.text.contains('\u{4e2d}'));
        }
    }
    let mut shown = agreed();
    shown.site = "a".repeat(200);
    assert!(fits(&shown).line.contains("the site"));
}

/// None of the program's files could be read since it started.
fn nothing_read() -> Shown {
    Shown {
        now: NOW,
        life: Life::Going,
        trouble: Some(StateError {
            name: "settings.json",
            trouble: Trouble::Read,
            code: 32,
        }),
        ..Shown::default()
    }
}

/// The whole window in many states: every page of every headline, and every state of linking.
fn everywhere(look: &mut dyn FnMut(&Person)) {
    let mut states: Vec<Shown> = table().into_iter().map(|row| row.0).collect();
    let odd = |choice| character(9, "Al&pha", 1, choice);
    let mut most = linked(vec![
        bravo(Choice::NotAsked),
        odd(Choice::NotAsked),
        charlie(Choice::Skipped),
        character(8, "Del&ta", 1, Choice::Send),
    ]);
    most.home_assistant = home_assistant();
    most.facts.newest = Some("0.3.0".to_owned());
    most.sign_in = Some(SignIn::OffInTaskManager);
    most.log = log();
    most.link.as_mut().unwrap().account = "ac&count".to_owned();
    most.characters[3].seen.as_mut().unwrap().banks = false;
    states.push(most.clone());
    states.push(nothing_read());
    for others_read in [Some(true), None] {
        states.push(Shown {
            sign_in: None,
            others_read,
            ..most.clone()
        });
    }
    for shown in states {
        for which in 0..5 {
            look(&Person::at(which, shown.clone()));
        }
    }
    for linking in all_linking() {
        let mut person = Person::at(STATUS, most.clone());
        person.link(linking);
        look(&person);
    }
    let mut person = Person::at(STATUS, agreed());
    person.press("Link this PC");
    look(&person);
    for (which, words) in [(STATUS, "See it"), (CHARACTERS, "See first")] {
        let mut shown = most.clone();
        shown.facts.upload = upload(Came::Taken);
        let mut person = Person::at(which, shown);
        let all = buttons(&person.page());
        let button = all.iter().find(|one| one.words.starts_with(words));
        let words = button.expect("a way to see it").words.clone();
        person.press(&words);
        look(&person);
        let body = Some(body());
        person.done(match which {
            STATUS => Done::LastSent(body),
            _ => Done::Preview { uid: Some(2), body },
        });
        look(&person);
    }
    let mut person = Person::at(AT_HOME, most);
    person.press("Change");
    look(&person);
}

/// A page has each id once, one button at most that Enter presses, and no yes among those.
#[test]
fn every_page_is_well_made() {
    let (mut guarded, mut pages) = (BTreeSet::new(), 0);
    everywhere(&mut |person| {
        let page = person.page();
        pages += 1;
        let ids = page.ids();
        let once: BTreeSet<Id> = ids.iter().copied().collect();
        assert_eq!(once.len(), ids.len(), "{}", person.read());
        let of = |kind| {
            buttons(&page)
                .into_iter()
                .filter(move |one| one.kind == kind)
        };
        assert!(of(ButtonKind::Default).count() <= 1, "{}", person.read());
        guarded.extend(of(ButtonKind::Guarded).map(|one| one.words));
        for says_yes in ["Yes", "Send it", "I agree"] {
            assert!(of(ButtonKind::Default).all(|one| one.words != says_yes));
            assert!(of(ButtonKind::Plain).all(|one| one.words != says_yes));
        }
        // The page begins with one large line, and has no other.
        let large = flat(&page)
            .iter()
            .filter(|part| {
                matches!(
                    part,
                    Part::Text {
                        look: Look::Large,
                        ..
                    } | Part::Row {
                        look: Look::Large,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(large, 1, "{}", person.read());
    });
    assert!(pages > 250);
    assert_eq!(guarded.into_iter().collect::<Vec<_>>(), ["Send it", "Yes"]);
}

/// Nobody has to type a command, and no word is there that only a builder knows.
#[test]
fn the_words_are_plain() {
    let typed = [
        "ccomem consent",
        "ccomem link",
        "ccomem unlink",
        "ccomem ha",
        "ccomem characters",
        "ccomem status",
        "ccomem preview",
        "ccomem sent",
        "ccomem stop",
        "ccomem start",
    ];
    let mut seen = 0;
    everywhere(&mut |person| {
        let page = person.page();
        for part in flat(&page) {
            if let Part::Sheet { .. } = part {
                // What is sent is shown as it is.
                continue;
            }
            let one = Page {
                parts: vec![part],
                ..Page::default()
            };
            for text in words(&one) {
                seen += 1;
                let small = text.to_lowercase();
                let of = |sign: char| !sign.is_alphanumeric();
                for word in small.split(of) {
                    let builders = [
                        "service",
                        "pipe",
                        "batch",
                        "webhook",
                        "uid",
                        "client",
                        "clients",
                        "json",
                        "http status",
                        "nobody else",
                    ];
                    assert!(!builders.contains(&word), "{text}");
                }
                assert!(!typed.iter().any(|typed| text.contains(typed)), "{text}");
                assert!(!small.contains("nobody else sees"), "{text}");
            }
        }
    });
    assert!(seen > 2000);
}

/// Windows swallows an `&` in some places, and others are seen over a stream or on a locked
/// screen. Names stand in none of them.
#[test]
fn names_stand_only_in_texts_drawn_as_is() {
    let names = [
        "Alpha", "Al&pha", "Bravo", "Charlie", "Del&ta", "delta", "ac&count",
    ];
    let mut seen = BTreeSet::new();
    everywhere(&mut |person| {
        let page = person.page();
        let icon = person.window.icon();
        let mut elsewhere = other_words(&page);
        elsewhere.extend(person.window.names());
        assert!(icon.tip.chars().count() <= 127);
        elsewhere.push(icon.tip);
        elsewhere.extend(
            person
                .window
                .menu()
                .into_iter()
                .filter_map(|row| match row {
                    MenuRow::Item { words, .. } | MenuRow::Words(words) => Some(words),
                    MenuRow::Line => None,
                }),
        );
        elsewhere.extend(person.screen.messages.borrow().iter().cloned());
        for text in &elsewhere {
            assert!(!names.iter().any(|name| text.contains(name)), "{text}");
        }
        for text in plain_words(&page) {
            seen.extend(names.iter().filter(|name| text.contains(*name)).copied());
        }
    });
    assert_eq!(seen.len(), names.len(), "{seen:?}");
}

#[test]
fn before_the_notice_one_thing_can_be_done() {
    let mut shown = Shown {
        agreed: false,
        ..agreed()
    };
    shown.share = true;
    for which in [STATUS, CHARACTERS, AT_HOME] {
        let person = Person::at(which, shown.clone());
        let all: Vec<String> = buttons(&person.page())
            .into_iter()
            .map(|button| button.words)
            .collect();
        assert_eq!(all, ["Read the notice"]);
    }
    let mut person = Person::at(STATUS, shown);
    // A cancel changes nothing.
    let answer = |agreed, share| Some(Answer { agreed, share });
    person.screen.notice.set(answer(false, false));
    person.press("Read the notice");
    assert_eq!(person.jobs(), []);
    person.screen.notice.set(answer(true, true));
    person.press("Read the notice");
    let agree = Answer {
        agreed: true,
        share: true,
    };
    assert_eq!(
        person.jobs(),
        [Job::Agree {
            site: SITE.to_owned(),
            answer: agree
        }]
    );
    // The box for the other players makes no answer where there is none.
    person.go(SETTINGS);
    let page = person.page();
    let tick = flat(&page).into_iter().find_map(|part| match part {
        Part::Tick {
            words, ticked, on, ..
        } if words.starts_with("Share") => Some((ticked, on)),
        _ => None,
    });
    assert_eq!(tick, Some((false, false)));
}

#[test]
fn a_notice_that_does_not_open_is_told_of() {
    let mut person = Person::at(SETTINGS, good());
    person.press("Read the notice");
    assert_eq!(person.screen.notice_with.get(), Some((false, true)));
    assert!(person.read().contains("could not show the notice"));
}

#[test]
fn an_answer_is_for_who_was_on_the_screen() {
    let shown = linked(vec![alpha(Choice::NotAsked), bravo(Choice::NotAsked)]);
    let mut person = Person::at(CHARACTERS, shown);
    let page = person.page();
    let of = |words: &str| -> Vec<Id> {
        let all = buttons(&page).into_iter();
        all.filter(|one| one.words == words)
            .map(|one| one.id)
            .collect()
    };
    let (yes, no) = (of("Send it"), of("Do not send it"));
    let press = |person: &mut Person, id| {
        let mark = page.mark.clone();
        person.hear(Event::Pressed { id, mark });
        person.jobs()
    };
    let answer = |uid, send| {
        vec![Job::Choose {
            key_id: KEY_ID.to_owned(),
            uid,
            send,
        }]
    };
    assert_eq!(press(&mut person, yes[1]), answer(2, true));
    assert_eq!(press(&mut person, no[0]), answer(1, false));
    // Somebody answered for Bravo elsewhere: that question is gone.
    person.change(|shown| shown.characters[1].choice = Choice::Never);
    assert_eq!(press(&mut person, yes[1]), []);
    // Another link is there, and asks the same of Alpha.
    person.change(|shown| shown.link.as_mut().unwrap().key_id = "another".to_owned());
    assert!(person.page().ids().contains(&yes[0]));
    assert_eq!(press(&mut person, yes[0]), []);
}

/// No button for one character takes the place of one for another, and a click that was meant
/// for a row that has just moved allows nobody.
#[test]
fn a_new_question_comes_below_the_old_ones() {
    let shown = linked(vec![alpha(Choice::NotAsked), charlie(Choice::Never)]);
    let mut person = Person::at(CHARACTERS, shown);
    let asks = |person: &Person| -> Vec<u64> {
        let all = buttons(&person.page()).into_iter();
        all.filter(|one| one.words == "Send it")
            .map(|one| one.id.about)
            .collect()
    };
    assert_eq!(asks(&person), [1]);
    person.change(|shown| shown.characters.push(bravo(Choice::NotAsked)));
    assert_eq!(asks(&person), [1, 2]);
    assert_eq!(person.window.names()[CHARACTERS], "Characters (2)");

    let page = person.page();
    let id = flat(&page).into_iter().find_map(|part| match part {
        Part::List { control, rows, .. } => Some(Id::about(control, rows[0].about)),
        _ => None,
    });
    let tick = |person: &mut Person, on| {
        let (id, mark) = (id.unwrap(), page.mark.clone());
        person.hear(Event::Ticked { id, on, mark });
        person.jobs().len()
    };
    assert_eq!(tick(&mut person, true), 0);
    // A no is taken at any time.
    assert_eq!(tick(&mut person, false), 1);
    person.program.running.set(Duration::from_secs(101));
    assert_eq!(tick(&mut person, true), 1);
}

#[test]
fn the_page_of_the_characters() {
    let mut shown = good();
    shown.characters[1].choice = Choice::Skipped;
    shown.home_assistant = home_assistant();
    shown.link.as_mut().unwrap().send_new = true;
    let mut person = Person::at(CHARACTERS, shown);
    let read = person.read();
    for text in [
        "Ticked characters go to the account delta at cco.ccoverwatch.com. The people who run \
         that site can read them.",
        "Your own Home Assistant gets all your characters, also those that you do not tick here.",
        "1 minute ago",
        "the site keeps it away",
        "yesterday",
        "click Take again on the site",
        "This also sends a friend's character that is played here under your Windows account.",
    ] {
        assert!(read.contains(text), "{text}\n{read}");
    }
    person.tick("Send new characters", false);
    assert_eq!(
        person.jobs(),
        [Job::SendNew {
            key_id: KEY_ID.to_owned(),
            on: false
        }]
    );
    person.press("Open it");
    assert_eq!(person.jobs(), [Job::Open(Place::Options)]);

    let empty = Person::at(CHARACTERS, linked(Vec::new()));
    assert!(empty.read().contains("it appears here"));
    // Without a link, or with one that is over, nobody is asked.
    for shown in [at_home(), {
        let mut shown = linked(vec![alpha(Choice::NotAsked)]);
        shown.link.as_mut().unwrap().ended = Some(LinkEnd::OnTheSite);
        shown
    }] {
        let person = Person::at(CHARACTERS, shown);
        assert!(!person.read().contains("Send it"));
        assert!(person.read().contains("no character goes to the site"));
        assert_eq!(person.window.names()[CHARACTERS], "Characters");
        assert!(person.screen.messages.borrow().is_empty());
    }
}

#[test]
fn what_would_be_sent_can_be_seen_first() {
    let mut person = Person::at(CHARACTERS, linked(vec![alpha(Choice::NotAsked)]));
    person.press("See first what would be sent of Alpha");
    assert_eq!(person.jobs(), [Job::Preview(Some(1))]);
    assert!(person.read().contains("One moment"));
    // An answer about somebody else is not it.
    person.done(Done::Preview {
        uid: Some(2),
        body: Some(body()),
    });
    assert!(person.read().contains("One moment"));
    person.done(Done::Preview {
        uid: Some(1),
        body: Some(body()),
    });
    let read = person.read();
    let line = "Alpha, level 130: 2 worn pieces, 2 things in the bag, silver.";
    assert!(
        read.contains(line) && read.contains("\"format\":1"),
        "{read}"
    );
    person.press("Back");
    person.button("Send it");

    person.press("See first what would be sent of Alpha");
    person.done(Done::File(StateError {
        name: "link.json",
        trouble: Trouble::Read,
        code: 5,
    }));
    assert!(person.read().contains("cannot read one of its own files"));
    person.button("Send it");

    // What was sent is seen from the page "Status".
    let mut person = Person::at(STATUS, good());
    person.press("See it");
    assert_eq!(person.jobs(), [Job::LastSent]);
    person.done(Done::LastSent(None));
    assert!(person
        .read()
        .contains("Nothing is kept of the last upload."));
}

#[test]
fn the_rows_of_the_status() {
    let mut shown = good();
    shown.facts.newest = Some("0.3.0".to_owned());
    shown.home_assistant = home_assistant();
    shown.facts.tried = tried("taken");
    shown.sign_in = Some(SignIn::Off);
    shown.characters[0].seen.as_mut().unwrap().banks = false;
    let mut person = Person::at(STATUS, shown);
    let open_each = "Warehouses and banks: open each one once in the game.";
    let read = person.read();
    for text in [
        "There is a newer CCOmem (0.3.0). Install it over this one: your link stays.",
        "This PC is linked to the account delta at cco.ccoverwatch.com",
        "The game reader is running (the part of CCOmem that looks at the game)",
        "The game is open: 2 windows, Alpha and Bravo are in the world",
        "Characters: 2 go to the site, 1 does not",
        open_each,
        "Last upload: 1 minute ago, the site has it",
        "Home Assistant: connected, last message 1 minute ago",
        "CCOmem does not start with Windows. Open it before you play, or change that under \
         Settings.",
    ] {
        assert!(read.contains(text), "{text}\n{read}");
    }
    person.change(|shown| shown.facts.game.as_mut().unwrap().listening = 1);
    assert!(person
        .read()
        .contains("one moment, CCOmem is getting ready for them"));
    person.change(|shown| shown.characters[0].seen.as_mut().unwrap().banks = true);
    assert!(!person.read().contains("Warehouses"));

    // What was seen before the reader stopped is not said any more.
    person.change(|shown| shown.facts.reader = GameReader::NotRunning);
    assert!(!person.read().contains("The game is open"));
    person.change(|shown| {
        shown.facts.reader = GameReader::Running;
        let game = shown.facts.game.as_mut().unwrap();
        (game.read, game.refused) = (1, 1);
    });
    assert!(person
        .read()
        .contains("2 windows, and CCOmem cannot read all of them"));

    person.press("Where to get it");
    person.press("Change");
    assert_eq!(person.jobs(), [Job::Open(Place::HowToLink)]);
    assert_eq!(person.which, CHARACTERS);
}

/// The row says what goes to the site, and nothing goes there from a CCOmem that is too old.
#[test]
fn the_row_of_the_characters() {
    use Choice::{Never, Send, Skipped};
    let row = |characters: Vec<Character>, end| {
        let mut shown = linked(characters);
        shown.link.as_mut().unwrap().ended = end;
        let page = Person::at(STATUS, shown).page();
        let row = flat(&page).into_iter().find_map(|part| match part {
            Part::Row { mark, text, .. } if text.starts_with("Characters: ") => {
                Some((mark.sign, text["Characters: ".len()..].to_owned()))
            }
            _ => None,
        });
        row.expect("the row")
    };
    let too_old = Some(LinkEnd::TooOld);
    for (who, end, sign, text) in [
        (vec![alpha(Send)], None, Sign::Good, "1 goes to the site"),
        (
            vec![alpha(Send), bravo(Never), charlie(Skipped)],
            None,
            Sign::Good,
            "1 goes to the site, 2 do not",
        ),
        (
            vec![bravo(Never)],
            None,
            Sign::Nothing,
            "none goes to the site, 1 does not",
        ),
        (vec![alpha(Send)], too_old, Sign::Nothing, "1 is allowed"),
        (
            vec![alpha(Send), bravo(Send), charlie(Never)],
            too_old,
            Sign::Nothing,
            "2 are allowed, 1 is not",
        ),
        (
            vec![bravo(Never), charlie(Never)],
            too_old,
            Sign::Nothing,
            "none is allowed, 2 are not",
        ),
    ] {
        assert_eq!(row(who, end), (sign, text.to_owned()));
    }
}

/// A job that could not be done says so on the page on which it was asked for.
#[test]
fn what_was_not_done_is_told() {
    for (done, which, says) in [
        (Done::OtherLink, LOG, "a link that is not there any more"),
        (Done::OtherSite, STATUS, "Read the notice once more."),
        (
            Done::NotAgreed,
            SETTINGS,
            "you have not agreed to the notice yet",
        ),
        (Done::NoPage, AT_HOME, "There is no page for that yet."),
        (
            Done::StaysAway {
                uid: 1,
                why: ccomem_app::ensure::NoReader::NotRunning,
            },
            CHARACTERS,
            "Your yes was not kept",
        ),
    ] {
        let mut person = Person::at(which, good());
        person.done(done);
        assert!(person.read().contains(says), "{}", person.read());
        // It is gone when the person comes back.
        person.go(which);
        assert!(!person.read().contains(says));
    }
}

#[test]
fn what_a_headline_offers_is_done() {
    let reader = |reader| {
        let mut shown = good();
        shown.facts.reader = reader;
        shown
    };
    let mut person = Person::at(STATUS, reader(GameReader::NotRunning));
    person.press("Start it");
    assert_eq!(person.jobs(), [Job::StartReader]);
    person.done(Done::Reader(Err(ccomem_app::ensure::NoReader::Declined)));
    assert!(person.read().contains("Windows got no permission"));

    let mut person = Person::at(STATUS, reader(GameReader::Missing));
    person.press("Repair CCOmem");
    assert_eq!(person.jobs(), [Job::Repair]);
    person.done(Done::Setup(Setup::NotThere));
    assert!(person.read().contains("Start the setup file") && !person.screen.ended.get());
    person.press("Repair CCOmem");
    person.done(Done::Setup(Setup::Opened));
    assert!(person.screen.ended.get());

    let mut person = Person::at(STATUS, with_upload(Came::Clock));
    person.press("Open the time settings");
    assert_eq!(person.jobs(), [Job::Open(Place::TimeSettings)]);

    let mut person = Person::at(STATUS, with_upload(Came::NotUsable));
    person.press("Copy for a report");
    person.done(Done::Report("the report".to_owned()));
    assert_eq!(person.screen.copied.take(), ["the report"]);
    assert!(person.read().contains("Copied. Paste it into a message"));

    // While something else is at work, that is said.
    person.program.busy.set(true);
    person.press("Copy for a report");
    assert!(person.read().contains("still busy"));
}

#[test]
fn linking_from_the_first_click_on() {
    let mut person = Person::at(CHARACTERS, agreed());
    person.press("Link this PC");
    assert_eq!((person.which, person.jobs()), (STATUS, vec![]));
    assert!(person
        .read()
        .contains("No account there? Ask the person who gave you CCOmem."));
    person.type_into("Name of this PC", "  The PC\tupstairs ");
    person.press("Link this PC");
    let label = "The PC upstairs".to_owned();
    assert_eq!(person.jobs(), [Job::Link { label }]);

    person.link(Linking::Opening);
    person.button("Cancel");
    person.link(waiting());
    let read = person.read();
    for text in [
        "7K4M92",
        "3. Come back to this window and answer one last question.",
        "Time left: 4:31. What you let this PC send goes to: cco.ccoverwatch.com",
        "asks for the long code of the page after one minute",
    ] {
        assert!(read.contains(text), "{text}\n{read}");
    }
    person.press("Open the page again");
    assert_eq!(person.jobs(), [Job::OpenAgain]);

    assert_eq!(person.screen.blinked.get(), 0);
    person.link(last_question());
    person.hear(Event::Woken);
    assert_eq!(person.screen.blinked.get(), 1);
    assert_eq!(person.window.names()[STATUS], "Status (1)");
    let asks = "This PC will send your characters to the account delta at cco.ccoverwatch.com. \
                Start?";
    assert!(person.read().contains(asks));
    person.press("Yes");
    let (attempt, yes) = (3, true);
    assert_eq!(person.jobs(), [Job::SaysYes { attempt, yes }]);

    person.link(Linking::Finishing {
        waits_for_browser: true,
    });
    assert!(!person.button("Cancel").on);
    person.link(ended(Ok(())));
    person.change(|shown| {
        *shown = linked(Vec::new());
        shown.facts.game = Some(counts(0));
    });
    assert!(person
        .read()
        .contains("Now start the game and enter the world"));
    person.press("Go on");
    assert!(person.read().contains("Ready. Now start the game"));
}

/// The time that is left changes each second. In a text that counts for the button it would
/// never wake.
#[test]
fn the_time_left_is_a_dim_text() {
    let mut person = Person::at(STATUS, agreed());
    person.link(waiting());
    let page = person.page();
    let time = flat(&page).into_iter().find_map(|part| match part {
        Part::Text { look, text } if text.contains("4:31") => Some(look),
        _ => None,
    });
    assert_eq!(time, Some(Look::Dim));
}

/// An answer to one try is none to the next, and what was meant for the page before is no yes.
#[test]
fn a_yes_is_for_this_try_only() {
    let mut person = Person::at(STATUS, agreed());
    person.link(waiting());
    let before = person.page().mark;
    person.link(last_question());
    let yes = person.button("Yes").id;
    person.hear(Event::Pressed {
        id: yes,
        mark: before,
    });
    assert_eq!(person.jobs(), []);
    let mark = person.page().mark;
    person.link(Linking::Question {
        attempt: 4,
        account: "echo".to_owned(),
        site: SITE.to_owned(),
    });
    person.hear(Event::Pressed { id: yes, mark });
    assert_eq!(person.jobs(), []);
    // One that came too late is not told of as if something else was at work.
    let mut person = Person::at(STATUS, agreed());
    person.link(last_question());
    person.program.busy.set(true);
    person.press("Yes");
    assert!(!person.read().contains("busy"));
    // A cancel that was clicked while the question came is a cancel all the same.
    let mut person = Person::at(STATUS, agreed());
    person.link(waiting());
    let (cancel, mark) = (person.button("Cancel").id, person.page().mark);
    person.program.linking.replace(last_question());
    person.hear(Event::Pressed { id: cancel, mark });
    assert_eq!(person.jobs(), [Job::CancelLink]);
}

#[test]
fn the_long_code_can_be_typed() {
    let mut person = Person::at(STATUS, agreed());
    let typing = |address: Option<&str>, wrong| {
        let Linking::Waiting {
            code,
            left,
            goes_to,
            ..
        } = waiting()
        else {
            unreachable!();
        };
        Linking::Waiting {
            code,
            left,
            goes_to,
            address: address.map(|text| Secret::new(text.to_owned())),
            may_type: true,
            wrong,
        }
    };
    person.link(typing(None, false));
    assert!(person
        .read()
        .contains("Nothing happened here after you clicked Link?"));
    person.type_into("long code", "0123456789ABCDEF");
    person.press("Go on");
    let jobs = person.jobs();
    let [Job::TypedCode(code)] = &jobs[..] else {
        panic!("{jobs:?}");
    };
    assert_eq!(code.expose(), "0123456789ABCDEF");
    person.link(typing(Some("https://example.com/link#made-up"), true));
    let read = person.read();
    assert!(read.contains("That is not a code. It has 16 letters and digits."));
    assert!(read.contains("Your browser could not be opened."));
    person.press("Copy the address");
    assert_eq!(
        person.screen.copied.take(),
        ["https://example.com/link#made-up"]
    );
}

#[test]
fn each_failure_of_linking_has_a_sentence() {
    let mut said = BTreeSet::new();
    for why in failures() {
        let mut person = Person::at(STATUS, agreed());
        person.link(ended(Err(why)));
        said.insert(person.read());
        if why == NotLinked::Already {
            person.press("Close");
        } else {
            let wanted = matches!(why, NotLinked::No | NotLinked::Cancelled);
            person.press(if wanted { "Link this PC" } else { "Try again" });
            assert!(person.read().contains("Name of this PC on the site"));
            person.press("Not now");
        }
        // It is over, and the window does not come back to it.
        person.hear(Event::Woken);
        assert!(person.read().contains("This PC is not linked"));
    }
    assert!(said.len() >= 15, "{}", said.len());
    let mut person = Person::at(STATUS, agreed());
    person.link(Linking::Ended {
        came: Err(NotLinked::NoAnswer),
        site_knows: false,
    });
    let unlink_there = "If this PC stands there under My data, Options, unlink it there.";
    assert!(person.read().contains(unlink_there));
    person.link(ended(Err(NotLinked::NotSeen)));
    assert!(!person.read().contains(unlink_there));
    let read = person.read();
    assert!(read.contains("your browser did not come back to the site signed in"));
    assert!(!read.contains("another account"), "{read}");
    // Where another account is open, only its "Sign out" helps, and that stands on the site.
    for why in [NotLinked::EndedThere, NotLinked::No, NotLinked::Cancelled] {
        person.link(ended(Err(why)));
        let read = person.read();
        assert!(
            read.contains("cco.ccoverwatch.com") && read.contains("click Sign out"),
            "{read}"
        );
    }
    // Another try shows what becomes of it.
    person.link(ended(Err(NotLinked::NotSeen)));
    person.press("Try again");
    person.press("Link this PC");
    person.link(Linking::Opening);
    person.link(ended(Err(NotLinked::NoCode)));
    assert!(person.read().contains("the 5 minutes ran out"));
    // Who goes to another page has seen it.
    person.go(LOG);
    person.go(STATUS);
    assert!(person.read().contains("This PC is not linked"));
}

/// The key that the tests type, put together here so that it is nowhere as a whole.
fn secret() -> String {
    "Zq7-xK_2".repeat(4)
}

/// The person pastes the whole address that Home Assistant shows. The key goes into its own
/// field at once, whatever the rest looks like.
#[test]
fn a_key_in_the_address_is_moved_at_once() {
    let off = || Person::at(AT_HOME, good());
    for (pasted, address) in [
        (
            "http://192.168.1.20:8123/api/webhook/{}",
            "http://192.168.1.20:8123",
        ),
        ("  192.168.1.20:8123/API/Webhook/{}/ ", "192.168.1.20:8123"),
        ("htp:/example com/api/webhook/{}?x", "htp:/example com"),
        ("/api/webhook/{}", ""),
        ("webhook/{}", ""),
        // The key alone, in the wrong field.
        ("{}", "http://homeassistant.local:8123"),
    ] {
        let mut person = off();
        person.type_into("Address", &pasted.replace("{}", &secret()));
        let typed = |name| person.screen.typed(person.field(name));
        assert_eq!(
            (typed("Address"), typed("Key")),
            (address.to_owned(), secret())
        );
        let page = format!("{:?}", person.page());
        assert!(!page.contains(&secret()[..8]), "{page}");
    }
    // The same in the field for the key, where nobody sees what it is.
    let mut person = off();
    person.type_into(
        "Key",
        &format!("https://example.com/api/webhook/{}", secret()),
    );
    let typed = |name| person.screen.typed(person.field(name));
    assert_eq!(
        (typed("Address"), typed("Key")),
        ("https://example.com".to_owned(), secret())
    );
    // An address stays as it is typed.
    let mut person = off();
    person.type_into("Address", "https://example.com");
    assert!(!person.read().contains("not encrypted"));
    person.type_into("Address", "homeassistant.local");
    assert!(person.read().contains("This address is not encrypted."));
    assert_eq!(
        person.screen.typed(person.field("Address")),
        "homeassistant.local"
    );
}

#[test]
fn setting_up_home_assistant() {
    let mut person = Person::at(AT_HOME, good());
    assert!(person
        .read()
        .contains("Only for people who have Home Assistant"));
    person.type_into("Address", "http://192.168.1.20:8123");
    person.press("Connect");
    assert_eq!(person.jobs(), []);
    assert!(person
        .read()
        .contains("Put in the address and the key first."));
    person.type_into("Key", &secret());
    person.press("Connect");
    let jobs = person.jobs();
    let [Job::Connect { address, key }] = &jobs[..] else {
        panic!("{jobs:?}");
    };
    assert_eq!(
        (address.expose(), key.expose()),
        ("http://192.168.1.20:8123", &*secret())
    );
    person.program.busy.set(true);
    assert!(!person.button("Connect").on && person.read().contains("sends a test message"));
    person.program.busy.set(false);

    let wrong_key = SetupOutcome::NotTaken(Verdict::SomethingElseAnswered);
    for (address, came, says) in [
        (
            "http://192.168.1.20:8123",
            SetupOutcome::NoAnswer(WebFailure::TimedOut),
            "Nothing answered at http://192.168.1.20:8123. Is Home Assistant switched on?",
        ),
        (
            "http://192.168.1.20:8123",
            wrong_key.clone(),
            "Home Assistant answered, but it does not know this key.",
        ),
        (
            "https://example.com",
            wrong_key,
            "Use the address that you use at home, not the one for outside.",
        ),
        (
            "https://example.com",
            SetupOutcome::FromOutside,
            "Use the address that you use at home, not the one for outside.",
        ),
        (
            "http://192.168.1.20:8123",
            SetupOutcome::BadKey,
            "That is not the key.",
        ),
    ] {
        person.type_into("Address", address);
        person.done(Done::Connected(came));
        assert!(person.read().contains(says), "{says}\n{}", person.read());
        // What was typed stays for another try.
        assert_eq!(person.screen.typed(person.field("Key")), secret());
    }
    let key = person.field("Key");
    person.done(Done::Connected(SetupOutcome::Connected));
    assert_eq!(person.screen.typed(key), "");
}

#[test]
fn home_assistant_changed_and_turned_off() {
    let mut shown = good();
    shown.home_assistant = home_assistant();
    shown.facts.tried = tried("taken");
    let mut person = Person::at(AT_HOME, shown);
    let read = person.read();
    assert!(read.contains("Home Assistant is connected. Last message: 1 minute ago."));
    assert!(read.contains("Address: http://homeassistant.local:8123"));
    assert!(read.contains("choose Turn off before you leave"));
    assert!(read.contains("also those that you do not send to the site"));
    person.press("Send a test message");
    person.done(Done::Tested(TestOutcome::Answered(Verdict::Taken)));
    assert!(person.read().contains("took the test message"));
    person.press("Change");
    person.field("Key");
    person.press("Leave it as it was");
    person.press("Turn off");
    assert_eq!(person.jobs(), [Job::TestMessage, Job::HomeAssistantOff]);
    person.done(Done::HomeAssistantOff(OffOutcome::Off));
    assert!(person.read().contains("Home Assistant is off."));
    // A key that cannot be read can be given again, or given up.
    let mut shown = good();
    shown.home_assistant = HomeAssistant::KeyNotRead;
    let person = Person::at(AT_HOME, shown);
    assert!(person.read().contains("The key cannot be read"));
    person.button("Connect");
    person.button("Turn off");
}

#[test]
fn the_log_has_the_times_of_this_pc() {
    let mut shown = good();
    shown.log = log();
    let mut person = Person::at(LOG, shown.clone());
    let rows = |person: &Person| {
        let page = person.page();
        let rows = flat(&page).into_iter().find_map(|part| match part {
            Part::Log { rows, .. } => Some(rows),
            _ => None,
        });
        rows.expect("a log")
    };
    let times: Vec<String> = rows(&person).into_iter().map(|row| row.time).collect();
    assert_eq!(
        (&*times[0], &*times[1], &**times.last().unwrap()),
        ("22:44:50", "22:43:50", "31 Dec, 21:46")
    );
    person.press("Look again");
    assert_eq!(person.program.looked_again.get(), 1);
    assert!(person.read().contains("looks at the game once more"));
    let mut nobody = Person::at(LOG, agreed());
    nobody.press("Look again");
    assert!(nobody
        .read()
        .contains("CCOmem does not look at the game yet."));
    person.press("Copy for a report");
    assert_eq!(person.jobs(), [Job::Report]);
    person.done(Done::Report("lines".to_owned()));
    assert_eq!(person.screen.copied.take(), ["lines"]);
    assert!(person.read().contains("Copied. Paste it into a message"));
    shown.log = (0..100).flat_map(|_| log()).collect();
    assert_eq!(rows(&Person::at(LOG, shown)).len(), 200);
}

#[test]
fn unlinking_asks_once_and_says_what_stays() {
    let mut shown = good();
    shown.home_assistant = home_assistant();
    shown.facts.tried = tried("taken");
    let mut person = Person::at(SETTINGS, shown);
    assert!(person
        .read()
        .contains("Linked to the account delta at cco.ccoverwatch.com."));
    person.press("Unlink this PC");
    assert_eq!(person.jobs(), []);
    let asked = person.screen.asked.take().remove(0);
    for text in [
        "the account delta at cco.ccoverwatch.com",
        "stays there until you delete it: My data, then Options",
        "Home Assistant goes on. You turn it off on its own page.",
        "|Unlink this PC|Cancel",
    ] {
        assert!(asked.contains(text), "{text}\n{asked}");
    }
    person.screen.yes.set(true);
    person.press("Unlink this PC");
    let key_id = KEY_ID.to_owned();
    assert_eq!(person.jobs(), [Job::Unlink { key_id }]);
    person.change(|shown| shown.link = None);
    person.done(Done::Unlinked(Unlinked {
        told: false,
        left: None,
    }));
    assert!(person
        .read()
        .contains("If this PC still stands there under My data, Options, unlink it there."));
}

/// The name of an account may be one word that is longer than a line, such as an address.
#[test]
fn a_long_name_keeps_nobody_linked() {
    let mut shown = good();
    let link = shown.link.as_mut().unwrap();
    link.account = "firstname.lastname@students.example.com".to_owned();
    link.site_name = "characters-of-the-whole-guild.example.com".to_owned();
    let mut person = Person::at(SETTINGS, shown);
    person.screen.yes.set(true);
    person.press("Unlink this PC");
    let asked = person.screen.asked.take().remove(0);
    assert!(
        asked.contains("the account firstname.lastname@stud\u{2026} at"),
        "{asked}"
    );
    let key_id = KEY_ID.to_owned();
    assert_eq!(person.jobs(), [Job::Unlink { key_id }]);
    // Where Windows shows no question at all, the person hears that nothing came of it.
    person.screen.no_question.set(true);
    person.press("Unlink this PC");
    assert_eq!(person.jobs(), []);
    assert!(person.read().contains("so this PC is still linked"));
}

/// What a job came to waits on its own page for a person who looked at another one meanwhile. It
/// goes when they leave that page or do something else there.
#[test]
fn what_came_of_a_job_waits_on_its_page() {
    let not_told = || {
        Done::Unlinked(Unlinked {
            told: false,
            left: None,
        })
    };
    let text = "The site could not be told";
    let mut person = Person::at(STATUS, agreed());
    person.done(not_told());
    assert!(!person.read().contains(text));
    person.go(LOG);
    person.done(Done::Tested(TestOutcome::Answered(Verdict::Taken)));
    person.go(SETTINGS);
    assert!(person.read().contains(text), "{}", person.read());
    person.go(STATUS);
    person.go(SETTINGS);
    assert!(!person.read().contains(text));
    // That of the other page is still there.
    person.go(AT_HOME);
    let read = person.read();
    person.go(STATUS);
    person.go(AT_HOME);
    assert_ne!(read, person.read());

    let mut person = Person::at(SETTINGS, agreed());
    person.done(not_told());
    person.tick("Tell me", false);
    assert!(!person.read().contains(text));
}

/// A link that stood no more makes room for a new one. What is left of it stands with the new
/// one, and nothing says that this PC is not linked.
#[test]
fn what_is_left_of_the_old_link_is_said() {
    let over = |told, left| Done::OldLinkOff(Unlinked { told, left });
    let file = StateError {
        name: "sent",
        trouble: Trouble::Remove,
        code: 32,
    };
    for (done, text) in [
        (over(true, None), None),
        (over(false, None), Some("unlink the older one there")),
        (
            over(true, Some(file)),
            Some("could not be removed from this PC"),
        ),
    ] {
        let mut shown = good();
        shown.link.as_mut().unwrap().ended = Some(LinkEnd::OnTheSite);
        let mut person = Person::at(STATUS, shown);
        person.link(Linking::Opening);
        person.done(done);
        person.link(waiting());
        person.press("Open the page again");
        for came in [ended(Ok(())), ended(Err(NotLinked::NoAnswer))] {
            person.link(came);
            let read = person.read();
            assert!(text.is_none_or(|text| read.contains(text)), "{read}");
            assert!(!read.contains("This PC is unlinked"), "{read}");
            assert_eq!(read.contains("old link"), text.is_some(), "{read}");
        }
        person.press("Try again");
        person.press("Link this PC");
        person.link(ended(Ok(())));
        assert!(!person.read().contains("old link"));
    }
}

/// Telling the site that a link is off can take a minute, and a new link waits for that.
#[test]
fn a_site_that_is_still_told_is_named() {
    let text = "first tells the site that the old link is off. This can take a minute.";
    let mut person = Person::at(SETTINGS, agreed());
    assert!(!person.read().contains(text));
    person.program.telling.set(true);
    assert!(person.read().contains(text));
    person.go(STATUS);
    person.link(Linking::Opening);
    assert!(person.read().contains(text));
    person.program.telling.set(false);
    assert!(person.read().contains("opens your browser"));
}

/// The window is closed, and the page was chosen in the menu of the icon. What went wrong is seen.
#[test]
fn a_page_not_opened_opens_the_window() {
    const MY_DATA: u16 = 2;
    let mut shown = good();
    shown.told_of_closing = true;
    let mut person = Person::at(STATUS, shown);
    person.hear(Event::Closed);
    let opened = |person: &Person| person.screen.opened.get();
    person.hear(Event::Menu(MY_DATA));
    assert_eq!(person.jobs(), [Job::Open(Place::MyData)]);
    person.done(Done::Kept);
    assert_eq!(opened(&person), 0);
    // What comes of anything else does not open it.
    person.done(Done::NoPage);
    assert_eq!(opened(&person), 0);
    person.hear(Event::Menu(MY_DATA));
    person.done(Done::NoPage);
    assert_eq!(opened(&person), 1);
    person.hear(Event::Closed);
    person.program.busy.set(true);
    person.hear(Event::Menu(MY_DATA));
    assert_eq!(opened(&person), 2);
    assert!(person.read().contains("busy"));
}

/// Where no file can be read, no page says something about what stands in them.
#[test]
fn files_not_read_are_not_taken_as_empty() {
    for which in [STATUS, CHARACTERS, AT_HOME, SETTINGS] {
        let person = Person::at(which, nothing_read());
        let read = person.read();
        assert!(read.contains("cannot read its own files"), "{read}");
        for text in [
            "is not linked",
            "First read",
            "not agreed",
            "it appears here",
        ] {
            assert!(!read.contains(text), "{text}\n{read}");
        }
        for button in ["Link this PC", "Unlink this PC", "Connect"] {
            assert!(!buttons(&person.page())
                .iter()
                .any(|one| one.words == button));
        }
    }
    // A file that is in use for a moment leaves everything as it was.
    let mut shown = good();
    shown.trouble = nothing_read().trouble;
    assert!(Person::at(SETTINGS, shown).read().contains("Linked to"));
}

/// A link that is over is not shown as one that stands, and one that is there can be ended also by
/// a person who has not agreed to the notice of today.
#[test]
fn a_link_that_is_over_or_from_before() {
    let words = |person: &Person| -> Vec<String> {
        let all = buttons(&person.page()).into_iter();
        all.map(|button| button.words).collect()
    };
    let mut over = good();
    over.link.as_mut().unwrap().ended = Some(LinkEnd::OnTheSite);
    let person = Person::at(SETTINGS, over.clone());
    assert!(person
        .read()
        .contains("The link of this PC to the account delta at cco.ccoverwatch.com is over."));
    let offered = words(&person);
    assert!(offered.contains(&"Link this PC again".to_owned()));
    assert!(!offered.contains(&"Unlink this PC".to_owned()));
    over.agreed = false;
    assert!(!words(&Person::at(SETTINGS, over)).contains(&"Link this PC again".to_owned()));

    let before = Shown {
        agreed: false,
        ..good()
    };
    let mut person = Person::at(SETTINGS, before);
    assert!(person.read().contains("Linked to the account delta"));
    person.screen.yes.set(true);
    person.press("Unlink this PC");
    let key_id = KEY_ID.to_owned();
    assert_eq!(person.jobs(), [Job::Unlink { key_id }]);
}

#[test]
fn the_page_of_the_settings() {
    let mut person = Person::at(SETTINGS, good());
    person.tick("Start CCOmem", false);
    person.tick("Tell me", false);
    person.tick("Share", true);
    assert_eq!(
        person.jobs(),
        [Job::SignIn(false), Job::TellOfNew(false), Job::Share(true)]
    );
    person.change(|shown| shown.sign_in = Some(SignIn::OffInTaskManager));
    assert!(person
        .read()
        .contains("switched off in Windows' Task Manager"));
    person.press("Quit CCOmem");
    assert!(person.screen.ended.get());
}

/// Setup asks in a window of its own, and ends this program itself after the person's yes. So who
/// changes their mind there goes on with CCOmem as before.
#[test]
fn a_removal_or_a_repair_can_be_given_up() {
    let mut person = Person::at(SETTINGS, good());
    person.press("Remove CCOmem from this PC");
    assert_eq!(person.jobs(), [Job::Remove]);
    let read = person.read();
    assert!(read.contains("Nothing is removed before you click Remove there."));
    for (came, text) in [
        (Setup::Ended(1), "Nothing was changed."),
        (Setup::Ended(18), "CCOmem was not removed."),
        (Setup::NotThere, "CCOmem was not removed."),
    ] {
        person.done(Done::Setup(came));
        assert!(person.read().contains(text), "{}", person.read());
        assert!(!person.screen.ended.get());
    }
    person.done(Done::Setup(Setup::Ended(0)));
    assert!(person.screen.ended.get());

    let mut shown = good();
    shown.facts.reader = GameReader::Missing;
    let mut person = Person::at(STATUS, shown);
    person.press("Repair CCOmem");
    assert_eq!(person.jobs(), [Job::Repair]);
    assert!(person
        .read()
        .contains("Setup opens in a window of its own."));
    for (came, text) in [
        (Setup::Ended(1), "Nothing was changed."),
        (Setup::Ended(13), "CCOmem was not repaired."),
        (Setup::Ended(0), "CCOmem is repaired."),
    ] {
        person.done(Done::Setup(came));
        assert!(person.read().contains(text), "{}", person.read());
    }
    assert!(!person.screen.ended.get());
    // A second click while setup is open opens no second one, and says why.
    person.program.busy.set(true);
    person.press("Repair CCOmem");
    assert!(person.read().contains("Is a window of its setup open?"));
}

#[test]
fn others_read_when_the_person_wants_it() {
    let row = "Other programs on this PC can read the game through CCOmem";
    let may = "Programs that you run on this PC can read the game itself through CCOmem";
    let ends = "Within a minute the game is not read any more, unless another program on this PC \
                asks CCOmem for it.";
    let mut person = Person::at(SETTINGS, good());
    let read = person.read();
    assert!(read.contains("Only for a tool you trust that asks for it, such as an overlay."));
    assert!(read.contains(ends) && !read.contains(may), "{read}");
    assert!(!Person::at(STATUS, good()).read().contains(row));

    person.press("Let other programs read it");
    assert_eq!(person.jobs(), [Job::OthersRead(true)]);
    assert!(person
        .read()
        .contains("CCOmem asks you now in a window of its own"));
    for (came, text) in [
        (Setup::Ended(1), "Nothing was changed."),
        (Setup::Ended(15), "That did not go as it should."),
        (Setup::Ended(52), "One that runs already goes on as before."),
        (
            Setup::NotThere,
            "Setup is not on this PC any more, so nothing was changed.",
        ),
    ] {
        person.done(Done::OthersRead(came));
        assert!(person.read().contains(text), "{}", person.read());
        person.button("Let other programs read it");
    }
    // Setup has said itself that it worked. The page shows how it stands.
    person.change(|shown| shown.others_read = Some(true));
    person.done(Done::OthersRead(Setup::Ended(0)));
    assert!(!person.screen.ended.get());
    let read = person.read();
    assert!(
        read.contains(may) && !read.contains("asks you now"),
        "{read}"
    );
    assert!(read.contains("The game is still read while another program") && !read.contains(ends));

    let mut shown = good();
    shown.others_read = Some(true);
    let mut status = Person::at(STATUS, shown);
    assert!(status.read().contains(row));
    status.press("Settings");
    status.press("Do not allow it any more");
    assert_eq!(status.jobs(), [Job::OthersRead(false)]);
    assert!(status.read().contains("Windows asks you now"));

    person.change(|shown| shown.others_read = None);
    let read = person.read();
    assert!(read.contains("Windows did not say whether they can read the game itself"));
    assert!(!read.contains("Let other programs read it") && !read.contains("any more\""));
}

/// What another program reads is not hidden from a person who has agreed to nothing yet.
#[test]
fn what_others_may_read_is_not_hidden() {
    let mut shown = Shown {
        agreed: false,
        ..agreed()
    };
    let line = |shown: &Shown| fits(shown).line;
    assert!(line(&shown).contains("CCOmem reads and sends nothing before you have read"));
    shown.others_read = Some(true);
    let text = line(&shown);
    assert!(
        text.contains("may already read the game") && !text.contains("reads and sends nothing")
    );
    for which in [CHARACTERS, AT_HOME] {
        let person = Person::at(which, shown.clone());
        assert!(person
            .read()
            .contains("CCOmem sends nothing before you agreed to it."));
        shown.others_read = Some(false);
        let person = Person::at(which, shown.clone());
        assert!(person
            .read()
            .contains("CCOmem reads and sends nothing before you agreed to it."));
        shown.others_read = Some(true);
    }
}

#[test]
fn the_first_x_says_what_goes_on() {
    let mut person = Person::at(STATUS, good());
    person.hear(Event::Closed);
    let asked = person.screen.asked.take();
    assert_eq!(
        asked,
        [
            "CCOmem goes on without its window.|While the game runs it is read, and what you \
             allowed is sent. To open this window again, click CCOmem in the Start menu. To end \
             CCOmem, choose Quit CCOmem under Settings, or click the small arrow beside the clock, \
             right-click the CCOmem icon and choose it there.|Quit CCOmem|OK"
        ]
    );
    assert_eq!(person.jobs(), [Job::ToldOfClosing]);
    assert!(!person.screen.ended.get());
    person.hear(Event::Opened);
    person.hear(Event::Closed);
    assert!(person.screen.asked.take().is_empty());

    let mut shown = good();
    shown.told_of_closing = true;
    let mut person = Person::at(STATUS, shown);
    person.hear(Event::Closed);
    assert!(person.screen.asked.take().is_empty());

    let mut person = Person::at(STATUS, good());
    person.screen.yes.set(true);
    person.hear(Event::Closed);
    assert!(person.screen.ended.get());
}

/// Who closes the window before anything can be sent is not told that it is. A step is missing, and
/// that is said once in each run. The usual words come as soon as they are true.
#[test]
fn the_first_x_says_that_a_step_is_missing() {
    let missing = "CCOmem is not ready yet.|Nothing is sent before you have agreed to the notice \
                   and linked this PC. To go on with that, click CCOmem in the Start menu.|Quit \
                   CCOmem|OK";
    let close = |person: &mut Person| {
        person.hear(Event::Opened);
        person.hear(Event::Closed);
        person.screen.asked.take()
    };
    let not_agreed = Shown {
        agreed: false,
        ..good()
    };
    let mut over = good();
    over.link.as_mut().unwrap().ended = Some(LinkEnd::OnTheSite);
    for shown in [not_agreed, agreed(), over] {
        let mut person = Person::at(STATUS, shown);
        assert_eq!(close(&mut person), [missing]);
        // What is kept for good is that the other words were said, and they were not.
        assert_eq!(person.jobs(), []);
        assert!(close(&mut person).is_empty());
        person.change(|shown| *shown = good());
        assert!(close(&mut person)[0].starts_with("CCOmem goes on without its window."));
        assert_eq!(person.jobs(), [Job::ToldOfClosing]);
    }
    // Home Assistant alone is somebody to send to.
    let mut person = Person::at(STATUS, at_home());
    assert!(close(&mut person)[0].starts_with("CCOmem goes on without its window."));
    // With a CCOmem that is too old for the site neither is true.
    let mut too_old = good();
    too_old.link.as_mut().unwrap().ended = Some(LinkEnd::TooOld);
    let mut person = Person::at(STATUS, too_old);
    assert!(close(&mut person).is_empty());
    assert_eq!(person.jobs(), []);
}

#[test]
fn a_new_character_is_told_of_once() {
    let mut person = Person::at(STATUS, linked(vec![alpha(Choice::NotAsked)]));
    let told = |person: &Person| person.screen.messages.take();
    let says = "A new character was found. May it be sent to your account? Click here to answer.";
    assert_eq!(told(&person), [says]);
    person.hear(Event::Woken);
    assert!(told(&person).is_empty());
    person.change(|shown| shown.characters.push(bravo(Choice::NotAsked)));
    assert_eq!(told(&person), [says]);
    // Who is sent without a question is none.
    person.change(|shown| shown.characters.push(charlie(Choice::Send)));
    assert!(told(&person).is_empty());
    // Windows may hold a message back. It is over when nobody waits any more.
    assert!(!person.screen.message_over.get());
    person.change(|shown| shown.characters[0].choice = Choice::Send);
    assert!(!person.screen.message_over.get());
    person.change(|shown| shown.characters[1].choice = Choice::Never);
    assert!(person.screen.message_over.get());
    person.screen.message_over.set(false);
    person.change(|shown| shown.characters[1].choice = Choice::NotAsked);
    assert!(!person.screen.message_over.get());
    assert!(told(&person).is_empty());
    person.hear(Event::MessageClicked);
    assert_eq!((person.which, person.screen.opened.get()), (CHARACTERS, 1));
    // At the next start the question is open still.
    let shown = person.program.shown.borrow().clone();
    assert_eq!(told(&Person::at(STATUS, shown.clone())), [says]);
    let quiet = Shown {
        tell_of_new: false,
        ..shown
    };
    let mut person = Person::at(STATUS, quiet);
    assert!(told(&person).is_empty());
    // And switching it on tells of nothing old.
    person.change(|shown| shown.tell_of_new = true);
    assert!(told(&person).is_empty());
}

/// The last question of linking comes while the window is closed.
#[test]
fn the_last_question_finds_a_closed_window() {
    let mut person = Person::at(LOG, agreed());
    person.link(waiting());
    person.hear(Event::Closed);
    person.link(last_question());
    assert_eq!(person.screen.messages.take().len(), 1);
    assert_eq!(person.window.icon().sign, Sign::Trouble);
    assert!(!person.screen.message_over.get());
    person.hear(Event::MessageClicked);
    assert_eq!(person.which, STATUS);
}

#[test]
fn the_icon_and_its_menu() {
    let menu = |shown: Shown| {
        let rows = Person::at(STATUS, shown).window.menu().into_iter();
        let words = rows.map(|row| match row {
            MenuRow::Item { words, main, .. } => format!("{words}{}", if main { "!" } else { "" }),
            MenuRow::Words(words) => format!("({words})"),
            MenuRow::Line => "-".to_owned(),
        });
        words.collect::<Vec<String>>()
    };
    assert_eq!(
        menu(good()),
        [
            "Open CCOmem!",
            "(Sending 2 characters, last 1 minute ago)",
            "-",
            "Open My data on the site",
            "-",
            "Quit CCOmem"
        ]
    );
    assert_eq!(
        menu(agreed()),
        [
            "Open CCOmem!",
            "(This PC is not linked to your account yet)",
            "-",
            "Quit CCOmem"
        ]
    );
    let mut person = Person::at(STATUS, good());
    for (number, did) in [(1, (1, 0, false)), (2, (1, 1, false)), (3, (1, 1, true))] {
        person.hear(Event::Menu(number));
        let asked = person.program.asked.borrow().len();
        let screen = &person.screen;
        assert_eq!((screen.opened.get(), asked, screen.ended.get()), did);
    }
    let sign = |shown| Person::at(STATUS, shown).window.icon().sign;
    let mut no_game = good();
    no_game.facts.game = Some(counts(0));
    no_game.facts.in_world.clear();
    assert_eq!(sign(good()), Sign::Good);
    assert_eq!(sign(no_game), Sign::Nothing);
    assert_eq!(sign(with_upload(Came::Wait)), Sign::Waiting);
    assert_eq!(sign(linked(vec![alpha(Choice::NotAsked)])), Sign::Trouble);
}
