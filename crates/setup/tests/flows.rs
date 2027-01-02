//! What a person goes through when they install CCOmem, remove it, or switch raw access,
//! with stand-ins for everything outside. Each stand-in writes down every call, so a test
//! sees what was done and in which order.
//!
//! No window opens here, Windows is asked for nothing, and nothing on the PC is changed.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use ccomem_notice::{
    needs_notice, notice, stored_decision, Answer, Decision, Notice, NOTICE_VERSION,
};
use ccomem_ports::testkit::FakeStore;
use ccomem_ports::{Clock, Store, StoreError};
use ccomem_setup::elevated::Step;
use ccomem_setup::flows::{go, Flow, OwnFolder, Ports, Rights, SignIn, Starter, Windows};
use ccomem_setup::machine::Outcome;
use ccomem_setup::names::FolderPath;
use ccomem_setup::sentences as say;
use ccomem_setup::status::{Ended, Status};
use ccomem_setup::words::{parse, Command, Service, Switch};
use ccomem_win_setup::{elevate_request, ElevateError, WinError, Window};
use ccomem_win_ui::{Choices, ChoicesWords, DefaultButton, Message, MessageAnswer, Start, UiError};
use serde_json::{json, Value};

/// A made-up time at which the person answers. Windows' question takes a minute.
const NOW: u64 = 1_767_225_600;

/// What stands below the two choices of start.
const EXPLAINS: &str =
    "Start with Windows: CCOmem is there whenever you play. Start when I ask: it runs from the \
     moment you open it in the Start menu until you choose Quit CCOmem.\n\nCCOmem is not made by \
     the makers of the game, and the rules of the game may not allow tools like it. You use it at \
     your own risk.";

const SIGN_IN_COMMAND: &str = r#""X:\Program Files\CCOmem\ccomemw.exe" run"#;

/// A window that only tells something, or asks: all of it but the title, which is always
/// the same.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    main: String,
    text: String,
    yes: String,
    no: Option<String>,
    box_text: Option<String>,
    default: DefaultButton,
}

/// One call to something outside.
#[derive(Debug, Clone, PartialEq)]
enum Call {
    Notice(Notice, bool, bool),
    /// With a service, and the way to start that was chosen at first.
    Choices(bool, Start),
    Message(Shown),
    /// The same in front of all other windows.
    InFront(Shown),
    AtWork(String),
    WorkIsDone,
    AskWindows(Vec<String>),
    TakeHere(Step),
    Keep(String, Option<Value>),
    SignIn(Option<String>),
    Start(String, String, Window),
    Run(String, String, Window, Option<Duration>),
    RemoveOwnFolder,
}

type Calls = Rc<RefCell<Vec<Call>>>;

/// How everything outside behaves.
struct Pc {
    desktop: bool,
    notice: Result<Answer, UiError>,
    choices: Result<Option<Choices>, UiError>,
    /// The answer to every question. A window with one button is just closed.
    message: Result<MessageAnswer, UiError>,
    elevated: bool,
    windows_says: Result<u32, ElevateError>,
    here: Ended,
    store: FakeStore,
    sign_in_fails: bool,
    /// How each program ends that is run, by its words. One that is not named ends with 0.
    runs: Vec<(&'static str, Outcome<Option<u32>>)>,
    start_fails: bool,
    own_folder_goes: bool,
    from_install_folder: bool,
    /// A CCOmem of this account runs when setup begins.
    app_runs: bool,
}

/// A PC on which everything works and the person says yes to everything and ticks no box.
fn pc() -> Pc {
    Pc {
        desktop: true,
        notice: Ok(Answer {
            agreed: true,
            share: false,
        }),
        choices: Ok(Some(Choices {
            start: Start::Windows,
        })),
        message: Ok(MessageAnswer {
            yes: true,
            box_ticked: false,
        }),
        elevated: false,
        windows_says: Ok(0),
        here: Status::Done.into(),
        store: FakeStore::new(),
        sign_in_fails: false,
        runs: Vec::new(),
        start_fails: false,
        own_folder_goes: true,
        from_install_folder: false,
        app_runs: false,
    }
}

fn failure() -> WinError {
    WinError {
        call: "a made-up call",
        code: 5,
    }
}

fn shown(message: &Message<'_>) -> Shown {
    assert_eq!(message.title, "CCOmem setup");
    Shown {
        main: message.main.to_string(),
        text: message.text.to_string(),
        yes: message.yes.to_string(),
        no: message.no.map(str::to_string),
        box_text: message.box_text.map(str::to_string),
        default: message.default,
    }
}

struct FakeWindows {
    calls: Calls,
    desktop: bool,
    notice: Result<Answer, UiError>,
    choices: Result<Option<Choices>, UiError>,
    message: Result<MessageAnswer, UiError>,
}

impl Windows for FakeWindows {
    fn can_show(&self) -> bool {
        self.desktop
    }

    fn notice(&mut self, notice: &Notice, share: bool, again: bool) -> Result<Answer, UiError> {
        let call = Call::Notice(notice.clone(), share, again);
        self.calls.borrow_mut().push(call);
        self.notice
    }

    fn choices(
        &mut self,
        words: &ChoicesWords<'_>,
        with_service: bool,
    ) -> Result<Option<Choices>, UiError> {
        let (main, text, explains) = if with_service {
            (say::HOW_TO_START, "", EXPLAINS)
        } else {
            (
                say::INSTALL_QUESTION,
                say::NO_SERVICE_NOTE,
                say::AT_YOUR_OWN_RISK,
            )
        };
        let expected = ChoicesWords {
            title: "CCOmem setup",
            main,
            text,
            start_with_windows: "Start with Windows",
            start_when_asked: "Start when I ask",
            chosen: words.chosen,
            explains,
            foot: "Next, Windows asks whether this app from an unknown publisher may make \
                   changes to your device: click Yes there. Nothing on this PC has changed yet.",
            install: "Install",
            cancel: "Cancel",
        };
        assert_eq!(*words, expected);
        let call = Call::Choices(with_service, words.chosen);
        self.calls.borrow_mut().push(call);
        self.choices
    }

    fn message(&mut self, message: &Message<'_>) -> Result<MessageAnswer, UiError> {
        let call = Call::Message(shown(message));
        self.calls.borrow_mut().push(call);
        self.message
    }

    fn question_in_front(&mut self, question: &Message<'_>) -> Result<MessageAnswer, UiError> {
        let call = Call::InFront(shown(question));
        self.calls.borrow_mut().push(call);
        self.message
    }

    fn at_work(&mut self, text: &str) {
        self.calls.borrow_mut().push(Call::AtWork(text.to_string()));
    }

    fn work_is_done(&mut self) {
        self.calls.borrow_mut().push(Call::WorkIsDone);
    }
}

struct FakeRights<'a> {
    calls: Calls,
    elevated: bool,
    windows_says: Result<u32, ElevateError>,
    here: Ended,
    now: &'a Cell<u64>,
}

impl Rights for FakeRights<'_> {
    fn is_elevated(&self) -> bool {
        self.elevated
    }

    fn ask_windows(&mut self, words: &[&str]) -> Result<u32, ElevateError> {
        let words = words.iter().map(|word| word.to_string()).collect();
        self.calls.borrow_mut().push(Call::AskWindows(words));
        self.now.set(self.now.get() + 60);
        self.windows_says
    }

    fn take_here(&mut self, step: Step) -> Ended {
        self.calls.borrow_mut().push(Call::TakeHere(step));
        self.here
    }
}

struct FakeSettings<'a>(Calls, &'a mut FakeStore);

impl Store for FakeSettings<'_> {
    fn get(&self, key: &str) -> Option<Value> {
        self.1.get(key)
    }

    fn set(&mut self, key: &str, value: Option<Value>) -> Result<(), StoreError> {
        let call = Call::Keep(key.to_string(), value.clone());
        self.0.borrow_mut().push(call);
        self.1.set(key, value)
    }
}

struct FakeSignIn(Calls, bool);

impl SignIn for FakeSignIn {
    fn set(&mut self, command: Option<&str>) -> Outcome<()> {
        let call = Call::SignIn(command.map(str::to_string));
        self.0.borrow_mut().push(call);
        if self.1 {
            Err(failure())
        } else {
            Ok(())
        }
    }
}

struct FakeStarter {
    calls: Calls,
    runs: Vec<(&'static str, Outcome<Option<u32>>)>,
    start_fails: bool,
}

impl Starter for FakeStarter {
    fn start(&mut self, file: &str, words: &[&str], window: Window) -> Outcome<()> {
        let call = Call::Start(file.to_string(), words.join(" "), window);
        self.calls.borrow_mut().push(call);
        if self.start_fails {
            Err(failure())
        } else {
            Ok(())
        }
    }

    fn run(
        &mut self,
        file: &str,
        words: &[&str],
        window: Window,
        limit: Option<Duration>,
    ) -> Outcome<Option<u32>> {
        let words = words.join(" ");
        let call = Call::Run(file.to_string(), words.clone(), window, limit);
        self.calls.borrow_mut().push(call);
        let ended = self.runs.iter().find(|(of, _)| *of == words);
        ended.map_or(Ok(Some(0)), |(_, ended)| *ended)
    }
}

struct FakeOwnFolder {
    calls: Calls,
    app_runs: bool,
    goes: bool,
}

impl OwnFolder for FakeOwnFolder {
    /// It counts only before the app is asked to end: a look after that says nothing.
    fn has_running_app(&self) -> bool {
        let asked = |call: &Call| matches!(call, Call::Run(_, word, ..) if word == "stop");
        self.app_runs && !self.calls.borrow().iter().any(asked)
    }

    fn remove(&mut self) -> bool {
        self.calls.borrow_mut().push(Call::RemoveOwnFolder);
        self.goes
    }
}

struct SharedClock<'a>(&'a Cell<u64>);

impl Clock for SharedClock<'_> {
    fn now(&self) -> u64 {
        self.0.get()
    }
}

impl Pc {
    /// Goes through a flow. Gives how it ended and every call to something outside.
    fn go(&mut self, flow: Flow) -> (Status, Vec<Call>) {
        let calls = Calls::default();
        let now = Cell::new(NOW);
        let install_folder = FolderPath::new(r"X:\Program Files")
            .expect("a folder")
            .ccomem();
        let status = go(
            &mut Ports {
                windows: &mut FakeWindows {
                    calls: calls.clone(),
                    desktop: self.desktop,
                    notice: self.notice,
                    choices: self.choices,
                    message: self.message,
                },
                rights: &mut FakeRights {
                    calls: calls.clone(),
                    elevated: self.elevated,
                    windows_says: self.windows_says,
                    here: self.here,
                    now: &now,
                },
                store: &mut FakeSettings(calls.clone(), &mut self.store),
                sign_in: &mut FakeSignIn(calls.clone(), self.sign_in_fails),
                starter: &mut FakeStarter {
                    calls: calls.clone(),
                    runs: self.runs.clone(),
                    start_fails: self.start_fails,
                },
                own_folder: &mut FakeOwnFolder {
                    calls: calls.clone(),
                    app_runs: self.app_runs,
                    goes: self.own_folder_goes,
                },
                clock: &SharedClock(&now),
                install_folder: &install_folder,
                from_install_folder: self.from_install_folder,
            },
            flow,
        );
        let calls = calls.take();
        (status, calls)
    }

    fn install(&mut self) -> (Status, Vec<Call>) {
        self.go(Flow::Install { with_service: true })
    }
}

/// The notice as it must reach the window: for this site, with the box empty.
fn first_notice(site: &str) -> Call {
    Call::Notice(notice(site).expect("a good name"), false, false)
}

/// The question of Windows for these words.
fn ask(words: &str) -> Call {
    Call::AskWindows(words.split(' ').map(str::to_string).collect())
}

/// A window with one button that only tells something.
fn told(main: &str, text: &str) -> Call {
    Call::Message(Shown {
        main: main.to_string(),
        text: text.to_string(),
        yes: "Close".to_string(),
        no: None,
        box_text: None,
        default: DefaultButton::Yes,
    })
}

/// The last window of an install where all was done, with these sentences and the one about the
/// Start menu.
fn installed(sentences: &[&str]) -> Call {
    let text = [sentences, &[say::IN_THE_START_MENU]].concat();
    last_window("CCOmem is installed.", &text)
}

/// The last window of an install, with this line and these sentences.
fn last_window(main: &str, sentences: &[&str]) -> Call {
    Call::Message(Shown {
        main: main.to_string(),
        text: sentences.join("\n\n"),
        yes: "Open CCOmem".to_string(),
        no: Some("Close".to_string()),
        box_text: None,
        default: DefaultButton::Yes,
    })
}

/// The window that stands there while setup is at work. Who has the rights already is not told
/// of a question that never comes.
fn at_work() -> Call {
    Call::AtWork(say::INSTALLING.to_string())
}

fn removes() -> Call {
    Call::AtWork(say::REMOVING.to_string())
}

/// What the settings keep of the answer.
fn kept_answer(share: bool, site: &str) -> Call {
    let decision = Decision {
        agreed: true,
        share,
        version: NOTICE_VERSION,
        at: NOW,
        site: Some(site.to_string()),
    };
    Call::Keep("consent".to_string(), Some(decision.to_json()))
}

fn kept_start(word: &str) -> Call {
    Call::Keep("start".to_string(), Some(json!(word)))
}

/// The app, started to go on in the background.
fn app_started() -> Call {
    let file = "ccomemw.exe".to_string();
    Call::Start(file, "run".to_string(), Window::Detached)
}

/// The app, started to open its window.
fn app_opened() -> Call {
    let file = "ccomemw.exe".to_string();
    Call::Start(file, "show".to_string(), Window::Detached)
}

/// The app, asked to have the one that runs for this Windows account end.
fn stop() -> Call {
    let (file, word) = ("ccomem.exe".to_string(), "stop".to_string());
    Call::Run(file, word, Window::Hidden, Some(Duration::from_secs(30)))
}

fn sign_in(command: Option<&str>) -> Call {
    Call::SignIn(command.map(str::to_string))
}

const SITE: &str = "cco.ccoverwatch.com";

// ---- The install.

#[test]
fn without_a_desktop_no_flow_does_anything() {
    for elevated in [false, true] {
        for flow in [
            Flow::Install { with_service: true },
            Flow::Install {
                with_service: false,
            },
            Flow::Uninstall,
            Flow::Raw(Switch::On),
            Flow::Raw(Switch::Off),
        ] {
            let mut pc = Pc {
                desktop: false,
                elevated,
                ..pc()
            };

            assert_eq!(pc.go(flow), (Status::NoDesktop, vec![]), "{flow:?}");
        }
    }
}

/// Everything in its order, for "Start with Windows".
#[test]
fn an_install_that_starts_with_windows() {
    let mut pc = pc();

    let (status, calls) = pc.install();

    assert_eq!(status, Status::Done);
    assert_eq!(
        calls,
        [
            first_notice(SITE),
            Call::Choices(true, Start::Windows),
            at_work(),
            stop(),
            ask("elevated install service=auto"),
            Call::WorkIsDone,
            kept_answer(false, SITE),
            kept_start("windows"),
            sign_in(Some(SIGN_IN_COMMAND)),
            installed(&[say::SENT_WHILE_LINKED]),
            app_opened(),
        ]
    );
    let kept = stored_decision(&pc.store).expect("a decision that reads back");
    assert!(kept.agreed && !kept.share);
    assert_eq!(kept.version, NOTICE_VERSION);
    assert!(!needs_notice(Some(&kept), SITE));
}

/// "Start when I ask" and no service at all: nothing starts at sign-in.
#[test]
fn an_install_that_starts_when_asked() {
    for (with_service, start, service) in [
        (true, Start::Ask, "service=manual"),
        (false, Start::Ask, "service=none"),
        // Without a service nothing starts with Windows, whatever the page gave back.
        (false, Start::Windows, "service=none"),
    ] {
        let mut pc = Pc {
            choices: Ok(Some(Choices { start })),
            ..pc()
        };

        let (status, calls) = pc.go(Flow::Install { with_service });

        assert_eq!(status, Status::Done);
        assert_eq!(
            calls,
            [
                first_notice(SITE),
                Call::Choices(with_service, Start::Windows),
                at_work(),
                stop(),
                ask(&format!("elevated install {service}")),
                Call::WorkIsDone,
                kept_answer(false, SITE),
                kept_start("ask"),
                sign_in(None),
                installed(&[say::SENT_WHILE_LINKED]),
                app_opened(),
            ]
        );
    }
}

/// "Close" opens nothing. It starts CCOmem where it starts with Windows, and where one ran before
/// setup, and nowhere else. "Open CCOmem" opens it in every case, and starts no second one.
#[test]
fn the_last_window_starts_one_or_none() {
    let button = |yes| {
        Ok(MessageAnswer {
            yes,
            box_ticked: false,
        })
    };
    for (start, app_runs, goes_on) in [
        (Start::Windows, false, true),
        (Start::Windows, true, true),
        (Start::Ask, true, true),
        (Start::Ask, false, false),
    ] {
        // A window that cannot be shown opens nothing either.
        for (message, opens) in [
            (button(true), true),
            (button(false), false),
            (Err(UiError::NoTaskDialog), false),
        ] {
            let mut pc = Pc {
                choices: Ok(Some(Choices { start })),
                message,
                app_runs,
                ..pc()
            };

            let (status, calls) = pc.install();

            assert_eq!(status, Status::Done);
            let expected = match (opens, goes_on) {
                (true, _) => vec![app_opened()],
                (false, true) => vec![app_started()],
                (false, false) => vec![],
            };
            assert_eq!(calls[9], installed(&[say::SENT_WHILE_LINKED]));
            assert_eq!(calls[10..], expected, "{start:?} {app_runs} {opens}");
        }
    }
}

/// The way to start that was chosen before is chosen at first. Setup with administrator rights
/// does not go by what is kept in the person's own folder.
#[test]
fn the_way_chosen_before_comes_first() {
    for (kept, elevated, first) in [
        (None, false, Start::Windows),
        (Some(json!("windows")), false, Start::Windows),
        (Some(json!("ask")), false, Start::Ask),
        (Some(json!("something else")), false, Start::Windows),
        (Some(json!(7)), false, Start::Windows),
        (Some(json!("ask")), true, Start::Windows),
    ] {
        let mut pc = Pc { elevated, ..pc() };
        pc.store
            .set("start", kept.clone())
            .expect("the store works");

        let (status, calls) = pc.install();

        assert_eq!(status, Status::Done);
        assert_eq!(calls[1], Call::Choices(true, first), "{kept:?}");
        // What counts is what the page gives back, and not what was chosen at first.
        if !elevated {
            assert!(calls.contains(&kept_start("windows")), "{calls:?}");
        }
    }
}

/// The box about other players starts empty, also for a person who ticked it before, and
/// is kept as they leave it. The window is told of the tick, to say so beside the box. An answer
/// that was no agreement ticked nothing.
#[test]
fn the_box_about_other_players_is_theirs() {
    for (share, agreed, before) in [
        (false, true, true),
        (true, true, true),
        (true, true, false),
        (false, false, true),
    ] {
        let told = agreed && before;
        let before = Decision {
            agreed,
            share: before,
            version: NOTICE_VERSION,
            at: 1,
            site: Some(SITE.to_string()),
        };
        let mut pc = Pc {
            notice: Ok(Answer {
                agreed: true,
                share,
            }),
            ..pc()
        };
        pc.store
            .set("consent", Some(before.to_json()))
            .expect("the store works");

        let (_, calls) = pc.install();

        let words = notice(SITE).expect("a good name");
        assert_eq!(calls[0], Call::Notice(words, told, false));
        assert_eq!(calls[6], kept_answer(share, SITE));
        let kept = stored_decision(&pc.store).expect("a decision");
        assert_eq!(kept.share, share);
    }
}

/// The notice names the site that this account sends to: the host of the one in the
/// settings, or the usual one when there is none that a notice can name.
#[test]
fn the_notice_names_the_site_in_use() {
    let too_long = "a".repeat(254);
    for (kept, site) in [
        (None, SITE),
        (Some(json!("https://example.com")), "example.com"),
        (Some(json!("https://example.com/games/cco")), "example.com"),
        (Some(json!("https://Example.COM:8443/")), "example.com"),
        (Some(json!("http://127.0.0.1:8080")), "127.0.0.1"),
        (Some(json!("example.com")), "example.com"),
        (Some(json!("example.com:443")), "example.com"),
        (Some(json!("https://example.com?a=b")), "example.com"),
        (Some(json!("")), SITE),
        (Some(json!("https://")), SITE),
        (Some(json!("https://:443")), SITE),
        (Some(json!("file://example.com/x")), SITE),
        (Some(json!("https://someone@example.com")), SITE),
        (Some(json!("https://someone:1@example.com")), SITE),
        (Some(json!("https://example.com\n")), SITE),
        (Some(json!("https://ex\u{e4}mple.com")), SITE),
        (Some(json!("https://[::1]:8080")), SITE),
        (Some(json!(too_long)), SITE),
        (Some(json!(7)), SITE),
        (Some(json!({"host": "example.com"})), SITE),
    ] {
        let mut pc = pc();
        pc.store.set("site", kept.clone()).expect("the store works");

        let (_, calls) = pc.install();

        assert_eq!(calls[0], first_notice(site), "{kept:?}");
        assert_eq!(calls[6], kept_answer(false, site), "{kept:?}");
        assert_eq!(pc.store.get("site"), kept, "the site itself stays");
    }
}

#[test]
fn a_cancel_at_the_notice_ends_it() {
    for share in [false, true] {
        let mut pc = Pc {
            notice: Ok(Answer {
                agreed: false,
                share,
            }),
            ..pc()
        };

        let agree = "To install CCOmem, start setup again and click I agree.";
        let expected = vec![first_notice(SITE), told("Nothing was installed.", agree)];
        assert_eq!(pc.install(), (Status::Cancelled, expected));
        assert_eq!(pc.store, FakeStore::new());
    }
}

#[test]
fn a_notice_that_cannot_be_shown_ends_it() {
    for error in [
        UiError::WordTooLong,
        UiError::NoDesktop,
        UiError::NoTaskDialog,
        UiError::Windows { code: 5 },
    ] {
        let mut pc = Pc {
            notice: Err(error),
            ..pc()
        };

        let expected = [
            first_notice(SITE),
            told(
                "The notice could not be shown, so nothing was installed.",
                "",
            ),
        ];
        assert_eq!(pc.install(), (Status::NoDesktop, expected.to_vec()));
    }
}

#[test]
fn a_cancel_at_the_choices_ends_it() {
    for with_service in [false, true] {
        let mut pc = Pc {
            choices: Ok(None),
            ..pc()
        };

        let press = "To install CCOmem, start setup again and click Install.";
        let expected = vec![
            first_notice(SITE),
            Call::Choices(with_service, Start::Windows),
            told("Nothing was installed.", press),
        ];
        assert_eq!(
            pc.go(Flow::Install { with_service }),
            (Status::Cancelled, expected)
        );
        assert_eq!(pc.store, FakeStore::new());
    }

    // A page that cannot be shown is no choice either.
    let mut pc = Pc {
        choices: Err(UiError::NoTaskDialog),
        ..pc()
    };
    let (status, calls) = pc.install();
    assert_eq!(status, Status::NoDesktop);
    assert_eq!(calls[2..], [told("Nothing was installed.", "")]);
}

#[test]
fn a_no_to_windows_installs_nothing() {
    let mut pc = Pc {
        windows_says: Err(ElevateError::Declined),
        ..pc()
    };

    let (status, calls) = pc.install();

    assert_eq!(status, Status::Cancelled);
    assert_eq!(
        calls[2..],
        [
            at_work(),
            stop(),
            ask("elevated install service=auto"),
            Call::WorkIsDone,
            told("Nothing was installed.", say::TO_INSTALL_ALLOW),
        ]
    );
    assert_eq!(pc.store, FakeStore::new());
}

#[test]
fn a_step_windows_cannot_start_is_said() {
    let mut pc = Pc {
        windows_says: Err(ElevateError::Failed(1155)),
        ..pc()
    };

    let (status, calls) = pc.install();

    assert_eq!(status, Status::NotStarted);
    let sentence = "Windows could not start the step with administrator rights. Windows gave \
                    the error number 1155.";
    let text = "Nothing was changed. Restart this PC, then start setup again.";
    assert_eq!(calls[5..], [Call::WorkIsDone, told(sentence, text)]);
}

/// Every way the part with administrator rights can end but those that go on: its sentence is
/// shown, with Windows' number when there is one, and nothing is done as the person.
#[test]
fn a_failed_step_ends_the_install() {
    let failed = Status::ALL
        .into_iter()
        .filter(|status| !status.is_installed());
    for step in failed.flat_map(|status| [status.into(), Ended::after(status, 1053)]) {
        for elevated in [false, true] {
            let mut pc = Pc {
                elevated,
                windows_says: Ok(step.code()),
                here: step,
                ..pc()
            };

            let (status, calls) = pc.install();

            // An install with the rights never ends with some of them: then something else
            // ended it.
            let ended = match step.status.code() {
                10..=16 => step,
                _ if elevated => step,
                _ => Status::NotToItsEnd.into(),
            };
            assert_eq!(status, ended.status);
            // With the rights no app is run, and so none is asked to end.
            let window = if elevated { 5 } else { 6 };
            let text = match ended.status {
                Status::DataFolder | Status::ServiceNotRegistered => say::PROGRAMS_ARE_THERE,
                Status::NotToItsEnd => say::NOT_KNOWN_HOW_FAR,
                Status::StillRunning if elevated => say::END_IT_WITHOUT_RIGHTS,
                Status::StillRunning => say::END_IT_FIRST,
                Status::BadFile => say::A_FILE_WAS_TAKEN,
                Status::ServiceNotStopped => say::RESTART_AND_TRY_AGAIN,
                Status::ProgramFolder => say::DELETE_THE_FOLDER_FIRST,
                _ => "",
            };
            let works = match elevated {
                true => say::INSTALLING_WITH_RIGHTS,
                false => say::INSTALLING,
            };
            assert_eq!(calls[2], Call::AtWork(works.to_string()));
            assert_eq!(calls[window - 1], Call::WorkIsDone);
            assert_eq!(calls[window..], [told(&ended.sentence(), text)]);
            assert_eq!(pc.store, FakeStore::new());
        }
    }

    // A number that is none of setup's own is what Windows gives for a program that broke.
    for number in [9, 255, 256, 0x2A00_0509, 0xC000_0005] {
        let mut pc = Pc {
            windows_says: Ok(number),
            ..pc()
        };
        let (ended, calls) = pc.install();
        assert_eq!(ended, Status::NotToItsEnd, "{number}");
        let sentence = format!(
            "The step with administrator rights began, but it did not come to its end. \
             Windows gave the error number {number}."
        );
        assert_eq!(calls[6..], [told(&sentence, say::NOT_KNOWN_HOW_FAR)]);
    }
}

/// What can be missing while the install stands: it goes on, and the last window says what
/// is missing, with Windows' number.
#[test]
fn the_last_window_says_what_is_missing() {
    let of_windows = "Windows gave the error number 1053.";
    let no_entry = format!("{} {of_windows}", Status::NoEntry.sentence());
    let no_path = format!("{} {of_windows}", Status::NotOnSearchPath.sentence());
    let not_in_start = "CCOmem is installed, but its entry in the Start menu could not be made. \
                        Windows gave the error number 1053.";
    let no_reader = "CCOmem is installed, but its game reader could not be started. Windows gave \
                     the error number 1053.";
    for (status, main, mut sentences) in [
        (
            Status::NoEntry,
            say::INSTALLED,
            vec![say::SENT_WHILE_LINKED, &no_entry],
        ),
        (
            Status::NotOnSearchPath,
            say::INSTALLED,
            vec![say::SENT_WHILE_LINKED, &no_path],
        ),
        (
            Status::NoStartEntry,
            say::INSTALLED,
            vec![say::SENT_WHILE_LINKED, not_in_start],
        ),
        // Without the reader nothing works, so that comes first.
        (
            Status::ReaderNotStarted,
            no_reader,
            vec![say::RESTART_FOR_THE_READER, say::SENT_WHILE_LINKED],
        ),
    ] {
        let ended = Ended::after(status, 1053);
        let mut pc = Pc {
            windows_says: Ok(ended.code()),
            ..pc()
        };

        let (said, calls) = pc.install();

        assert_eq!(said, status);
        // Another thing can be missing that nobody tells of, so the Start menu is not named.
        assert_eq!(
            calls[5..],
            [
                Call::WorkIsDone,
                kept_answer(false, SITE),
                kept_start("windows"),
                sign_in(Some(SIGN_IN_COMMAND)),
                last_window(main, &sentences),
                app_opened(),
            ]
        );

        let mut elevated = Pc {
            elevated: true,
            here: ended,
            ..self::pc()
        };
        let (said, calls) = elevated.install();
        assert_eq!(said, status);
        sentences.extend([
            say::NOT_OPENED_WITH_RIGHTS,
            match status {
                Status::NoStartEntry => say::SETUP_CAN_OPEN_IT,
                _ => say::OPEN_IT_YOURSELF,
            },
            say::NOTHING_KEPT_WITH_RIGHTS,
            say::STARTS_AT_NEXT_SIGN_IN,
        ]);
        assert_eq!(calls.last(), Some(&told(main, &sentences.join("\n\n"))));
    }
}

/// Who ended a CCOmem that ran starts it again, whatever came of the install, and however that
/// one was started before. None is started where none ran: the app gives the same answer to the
/// question to end in both cases.
#[test]
fn an_app_that_was_ended_is_started_again() {
    for app_runs in [false, true] {
        for says in [
            Err(ElevateError::Declined),
            Err(ElevateError::Failed(5)),
            Ok(11),
            Ok(12),
            Ok(13),
            Ok(14),
            Ok(15),
            Ok(0xC000_0005),
        ] {
            for (stopped, start_fails) in [
                (Ok(Some(0)), false),
                (Ok(Some(0)), true),
                (Ok(None), false),
                (Err(failure()), false),
            ] {
                let mut pc = Pc {
                    windows_says: says,
                    runs: vec![("stop", stopped)],
                    start_fails,
                    app_runs,
                    ..pc()
                };
                // What is kept of the choice before does not matter.
                let kept = json!(if start_fails { "ask" } else { "windows" });
                pc.store.set("start", Some(kept)).expect("the store works");

                let (status, calls) = pc.install();

                assert_eq!(calls[3], stop());
                let starts = calls.iter().filter(|call| matches!(call, Call::Start(..)));
                let starts: Vec<&Call> = starts.collect();
                assert_eq!(starts, vec![&app_started(); usize::from(app_runs)]);
                // It is told of only when it could not be started.
                let Some(Call::Message(last)) = calls.last() else {
                    panic!("{calls:?}");
                };
                let told_of = last.text.ends_with("CCOmem is not running now.");
                let still_runs = status == Status::StillRunning;
                assert_eq!(
                    told_of,
                    app_runs && start_fails && !still_runs,
                    "{status:?}"
                );
            }
        }
    }
}

/// The app talks to a site and never runs with administrator rights. So a setup that has
/// them starts no program at all, touches no file of the person, and says so. In their own
/// folder any program of theirs can put a link that leads somewhere else.
#[test]
fn with_the_rights_no_program_is_started() {
    for (start, own_sentence) in [
        (Start::Windows, Some(say::STARTS_AT_NEXT_SIGN_IN)),
        (Start::Ask, None),
    ] {
        let mut pc = Pc {
            elevated: true,
            app_runs: true,
            choices: Ok(Some(Choices { start })),
            ..pc()
        };

        let (status, calls) = pc.install();

        assert_eq!(status, Status::Done);
        let mut said = vec![
            say::SENT_WHILE_LINKED,
            "Setup was started with administrator rights. CCOmem must not run with them, so \
             setup does not open it.",
            "Open CCOmem from the Start menu.",
            say::NOTHING_KEPT_WITH_RIGHTS,
        ];
        said.extend(own_sentence);
        let last = told("CCOmem is installed.", &said.join("\n\n"));
        assert_eq!(calls.last(), Some(&last));
        assert!(!calls
            .iter()
            .any(|call| matches!(call, Call::Run(..) | Call::Start(..) | Call::Keep(..))));
        // The missing answer is no yes: CCOmem asks before it does anything.
        assert!(needs_notice(stored_decision(&pc.store).as_ref(), SITE));
    }

    let mut pc = Pc {
        elevated: true,
        app_runs: true,
        ..removing(true)
    };
    let (status, calls) = pc.go(Flow::Uninstall);
    assert_eq!(status, Status::Done);
    let question = Call::Message(Shown {
        main: "Remove CCOmem from this PC?".to_string(),
        text: [say::WHAT_IS_REMOVED, say::NO_UNLINK_WITH_RIGHTS].join("\n\n"),
        yes: "Remove".to_string(),
        no: Some("Cancel".to_string()),
        box_text: None,
        default: DefaultButton::No,
    });
    let said = [say::WHAT_STAYS, say::OWN_FILES_STAY].join("\n\n");
    assert_eq!(
        calls,
        [
            question,
            Call::AtWork("Removing CCOmem. This takes up to a minute.".to_string()),
            Call::TakeHere(Step::Uninstall),
            Call::WorkIsDone,
            sign_in(None),
            told("CCOmem is removed from this PC.", &said),
        ]
    );
}

/// A process that has administrator rights already takes the step itself and never asks.
#[test]
fn with_the_rights_nobody_is_asked() {
    for (flow, step) in [
        (
            Flow::Install { with_service: true },
            Step::Install(Service::Auto),
        ),
        (
            Flow::Install {
                with_service: false,
            },
            Step::Install(Service::NoService),
        ),
        (Flow::Uninstall, Step::Uninstall),
        (Flow::Raw(Switch::On), Step::Raw(Switch::On)),
        (Flow::Raw(Switch::Off), Step::Raw(Switch::Off)),
    ] {
        let mut pc = Pc {
            elevated: true,
            windows_says: Err(ElevateError::Declined),
            ..pc()
        };

        let (status, calls) = pc.go(flow);

        assert_eq!(status, Status::Done);
        assert!(calls.contains(&Call::TakeHere(step)), "{calls:?}");
        assert!(!calls.iter().any(|call| matches!(call, Call::AskWindows(_))));
    }
}

/// Settings that cannot be written, and a sign-in entry that cannot be: said in the last
/// window, and the install stands.
#[test]
fn what_could_not_be_kept_is_said() {
    let mut no_store = pc();
    no_store.store.fail_writes(true);
    let (status, calls) = no_store.install();
    assert_eq!(status, Status::Done);
    let window = installed(&[say::SENT_WHILE_LINKED, say::CHOICES_NOT_KEPT]);
    assert_eq!(calls[9..], [window, app_opened()]);

    for (start, sentence) in [
        (Start::Windows, say::SIGN_IN_NOT_SET),
        (Start::Ask, say::SIGN_IN_NOT_REMOVED),
    ] {
        let mut no_entry = Pc {
            choices: Ok(Some(Choices { start })),
            sign_in_fails: true,
            ..pc()
        };
        let (status, calls) = no_entry.install();
        assert_eq!(status, Status::Done);
        assert_eq!(calls[9], installed(&[say::SENT_WHILE_LINKED, sentence]));
    }
}

/// An app that cannot be started is said, and the install stands.
#[test]
fn an_app_that_does_not_start_is_said() {
    for (yes, tried) in [(true, app_opened()), (false, app_started())] {
        let mut pc = Pc {
            message: Ok(MessageAnswer {
                yes,
                box_ticked: false,
            }),
            start_fails: true,
            ..pc()
        };

        let (status, calls) = pc.install();

        assert_eq!(status, Status::Done);
        assert_eq!(calls[10..], [tried, told(say::APP_NOT_STARTED, "")]);
    }
}

// ---- The removal.

/// The question before a removal.
fn remove_question() -> Call {
    Call::Message(Shown {
        main: "Remove CCOmem from this PC?".to_string(),
        text: say::WHAT_IS_REMOVED.to_string(),
        yes: "Remove".to_string(),
        no: Some("Cancel".to_string()),
        box_text: Some(say::ALSO_UNLINK_BOX.to_string()),
        default: DefaultButton::No,
    })
}

fn unlink() -> Call {
    let limit = Some(Duration::from_secs(30));
    Call::Run(
        "ccomem.exe".to_string(),
        "unlink".to_string(),
        Window::Hidden,
        limit,
    )
}

/// A PC on which the person says yes to the removal.
fn removing(box_ticked: bool) -> Pc {
    Pc {
        message: Ok(MessageAnswer {
            yes: true,
            box_ticked,
        }),
        ..pc()
    }
}

#[test]
fn a_cancelled_removal_changes_nothing() {
    for (message, status) in [(false, Status::Cancelled), (true, Status::Cancelled)]
        .map(|(box_ticked, status)| {
            let answer = MessageAnswer {
                yes: false,
                box_ticked,
            };
            (Ok(answer), status)
        })
        .into_iter()
        .chain([(Err(UiError::NoTaskDialog), Status::NoDesktop)])
    {
        let mut pc = Pc { message, ..pc() };

        assert_eq!(pc.go(Flow::Uninstall), (status, vec![remove_question()]));
    }
}

#[test]
fn a_removal_without_the_box() {
    for from_install_folder in [false, true] {
        let mut pc = Pc {
            from_install_folder,
            ..removing(false)
        };

        let (status, calls) = pc.go(Flow::Uninstall);

        let mut said = vec![say::WHAT_STAYS, say::OWN_FILES_STAY];
        if from_install_folder {
            said.push(say::SETUP_FILE_GOES_LATER);
        }
        assert_eq!(status, Status::Done);
        assert_eq!(
            calls,
            [
                remove_question(),
                removes(),
                stop(),
                ask("elevated uninstall"),
                Call::WorkIsDone,
                sign_in(None),
                told("CCOmem is removed from this PC.", &said.join("\n\n")),
            ]
        );
    }
}

/// With the box, the PC is unlinked before Windows is asked, while the app is still there,
/// and the person's own folder goes last.
#[test]
fn a_removal_with_the_box() {
    let mut pc = removing(true);

    let (status, calls) = pc.go(Flow::Uninstall);

    assert_eq!(status, Status::Done);
    assert_eq!(
        calls,
        [
            remove_question(),
            removes(),
            stop(),
            unlink(),
            ask("elevated uninstall"),
            Call::WorkIsDone,
            sign_in(None),
            Call::RemoveOwnFolder,
            told("CCOmem is removed from this PC.", say::WHAT_STAYS),
        ]
    );
}

/// An unlinking that failed, did not end in time or could not be started is said, and the
/// removal goes on. The person's own files stay then: only they say which key is CCOmem's.
#[test]
fn an_unlinking_that_failed_is_said() {
    for ended in [Ok(Some(1)), Ok(None), Err(failure())] {
        let mut pc = Pc {
            runs: vec![("unlink", ended)],
            ..removing(true)
        };

        let (status, calls) = pc.go(Flow::Uninstall);

        assert_eq!(status, Status::NotAllRemoved);
        let said = [
            say::WHAT_STAYS,
            say::NOT_UNLINKED,
            say::OWN_FILES_AND_KEY_LEFT,
        ];
        let not_all = "Not everything could be removed.";
        assert_eq!(calls[7..], [told(not_all, &said.join("\n\n"))]);
    }
}

/// A no to Windows after the PC was unlinked: the window says that nothing was removed, and
/// what was done before. The person's own folder stays, CCOmem goes on starting with Windows, and
/// one that ran before runs again.
#[test]
fn a_no_to_windows_removes_nothing() {
    let in_part = Some(say::REMOVED_IN_PART);
    for (says, main, status, how_far) in [
        (
            Err(ElevateError::Declined),
            "CCOmem was not removed.",
            Status::NotAllRemoved,
            None,
        ),
        (
            Err(ElevateError::Failed(2)),
            "Windows could not start the step with administrator rights. Windows gave the \
             error number 2.",
            Status::NotStarted,
            None,
        ),
        (
            Ok(0xC000_0005),
            "The step with administrator rights began, but it did not come to its end. Windows \
             gave the error number 3221225477.",
            Status::NotToItsEnd,
            in_part,
        ),
        // What an install ends with is no end of a removal.
        (
            Ok(13),
            "The step with administrator rights began, but it did not come to its end.",
            Status::NotToItsEnd,
            in_part,
        ),
    ] {
        let mut pc = Pc {
            windows_says: says,
            ..removing(true)
        };
        let (ended, calls) = pc.go(Flow::Uninstall);
        assert_eq!(ended, status);
        let said: Vec<&str> = how_far.into_iter().chain([say::ALREADY_UNLINKED]).collect();
        let window = told(main, &said.join("\n\n"));
        let works = [ask("elevated uninstall"), Call::WorkIsDone, window];
        assert_eq!(calls[4..], works);

        // Without the box, where one ran.
        for start_fails in [false, true] {
            let mut pc = Pc {
                windows_says: says,
                app_runs: true,
                start_fails,
                ..removing(false)
            };
            let (_, calls) = pc.go(Flow::Uninstall);
            let mut said: Vec<&str> = how_far.into_iter().collect();
            said.extend(start_fails.then_some(say::OPEN_IT_AGAIN));
            let window = told(main, &said.join("\n\n"));
            assert_eq!(calls[4..], [Call::WorkIsDone, app_started(), window]);
        }
    }
}

/// Something is left behind: the window says so, and the status too.
#[test]
fn a_removal_that_left_something() {
    let not_all = "Not everything could be removed.";

    // What the step says is left, by the number it ended with. Nothing else is said of it: a
    // program that goes at the restart only where there is one.
    for (code, left) in [
        (21, vec![say::IN_USE_GOES_LATER]),
        (22, vec![say::DATA_LEFT]),
        (24, vec![say::SERVICE_LEFT]),
        (28, vec![say::ENTRY_LEFT]),
        (36, vec![say::PROGRAM_FOLDER_LEFT]),
        (23, vec![say::IN_USE_GOES_LATER, say::DATA_LEFT]),
        (18, vec![say::FOLDERS_NOT_NAMED]),
    ] {
        let mut left_by_the_step = Pc {
            windows_says: Ok(code),
            from_install_folder: true,
            ..removing(true)
        };
        let (status, calls) = left_by_the_step.go(Flow::Uninstall);
        assert_eq!(status, Status::NotAllRemoved);
        let mut said = vec![say::WHAT_STAYS];
        if code != 18 {
            said.push(say::SETUP_FILE_GOES_LATER);
        }
        said.extend(left);
        let said = said.join("\n\n");
        assert_eq!(calls[7..], [Call::RemoveOwnFolder, told(not_all, &said)]);
    }

    let mut own_files_left = Pc {
        own_folder_goes: false,
        ..removing(true)
    };
    let (status, calls) = own_files_left.go(Flow::Uninstall);
    assert_eq!(status, Status::NotAllRemoved);
    let said = [say::WHAT_STAYS, say::OWN_FILES_NOT_REMOVED].join("\n\n");
    assert_eq!(calls[8], told(not_all, &said));

    let mut entry_left = Pc {
        sign_in_fails: true,
        ..removing(false)
    };
    let (status, calls) = entry_left.go(Flow::Uninstall);
    assert_eq!(status, Status::NotAllRemoved);
    let said = [
        say::WHAT_STAYS,
        say::OWN_FILES_STAY,
        say::SIGN_IN_NOT_REMOVED,
    ]
    .join("\n\n");
    assert_eq!(calls[6], told(not_all, &said));
}

// ---- Raw access.

fn raw_question() -> Call {
    Call::InFront(Shown {
        main: "Let other programs read the game through CCOmem?".to_string(),
        text: say::RAW_WARNING.to_string(),
        yes: "Allow it".to_string(),
        no: Some("Cancel".to_string()),
        box_text: None,
        default: DefaultButton::No,
    })
}

#[test]
fn raw_on_asks_first() {
    let (status, calls) = pc().go(Flow::Raw(Switch::On));
    assert_eq!(status, Status::Done);
    assert_eq!(
        calls,
        [
            raw_question(),
            ask("elevated raw on"),
            told(say::RAW_IS_ON, say::RAW_CAN_GO_OFF),
        ]
    );

    let no = MessageAnswer {
        yes: false,
        box_ticked: true,
    };
    for (message, status) in [
        (Ok(no), Status::Cancelled),
        (Err(UiError::NoTaskDialog), Status::NoDesktop),
    ] {
        let mut pc = Pc { message, ..pc() };
        let ended = pc.go(Flow::Raw(Switch::On));
        assert_eq!(ended, (status, vec![raw_question()]));
    }
}

#[test]
fn raw_off_asks_nothing() {
    let (status, calls) = pc().go(Flow::Raw(Switch::Off));

    assert_eq!(status, Status::Done);
    assert_eq!(
        calls,
        [
            ask("elevated raw off"),
            told(say::RAW_IS_OFF, say::RAW_CAN_COME_BACK),
        ]
    );
}

/// Without a service nobody can start the reader again that runs now.
#[test]
fn a_switch_for_the_next_start_is_said() {
    for switch in [Switch::On, Switch::Off] {
        let mut pc = Pc {
            windows_says: Ok(52),
            ..pc()
        };
        let (status, calls) = pc.go(Flow::Raw(switch));
        assert_eq!(status, Status::RawAtNextStart);
        let main = "This holds from the next start of the game reader on.";
        let last = calls.last().expect("a window");
        assert_eq!(last, &told(main, say::RAW_READER_GOES_ON));
    }
}

#[test]
fn a_raw_switch_that_failed_is_said() {
    for (says, status, sentence) in [
        (
            Err(ElevateError::Declined),
            Status::Cancelled,
            "Cancelled: nothing was changed.",
        ),
        (
            Err(ElevateError::Failed(5)),
            Status::NotStarted,
            "Windows could not start the step with administrator rights. Windows gave the \
             error number 5.",
        ),
        (
            Ok(19),
            Status::RawNotSwitched,
            "Whether other programs can read the game through CCOmem could not be changed.",
        ),
        (
            Ok(Ended::after(Status::RawNotSwitched, 1053).code()),
            Status::RawNotSwitched,
            "Whether other programs can read the game through CCOmem could not be changed. Windows gave the error number 1053.",
        ),
        (
            Ok(18),
            Status::NotToItsEnd,
            "The step with administrator rights began, but it did not come to its end.",
        ),
    ] {
        for switch in [Switch::On, Switch::Off] {
            let mut pc = Pc {
                windows_says: says,
                ..pc()
            };

            let (ended, calls) = pc.go(Flow::Raw(switch));

            assert_eq!(ended, status);
            assert_eq!(calls.last(), Some(&told(sentence, "")));
        }
    }
}

// ---- The words of the steps, and who may ask Windows.

/// The words that a step is started with are words that setup understands as that step, and
/// words that the request to Windows takes.
#[test]
fn each_step_has_words_that_setup_takes() {
    let own = Path::new(r"X:\made up\ccomem-setup.exe");
    let system = Path::new(r"X:\Windows\System32");
    for (step, command) in [
        (
            Step::Install(Service::Auto),
            Command::ElevatedInstall(Service::Auto),
        ),
        (
            Step::Install(Service::Manual),
            Command::ElevatedInstall(Service::Manual),
        ),
        (
            Step::Install(Service::NoService),
            Command::ElevatedInstall(Service::NoService),
        ),
        (Step::Uninstall, Command::ElevatedUninstall),
        (Step::Raw(Switch::On), Command::ElevatedRaw(Switch::On)),
        (Step::Raw(Switch::Off), Command::ElevatedRaw(Switch::Off)),
    ] {
        assert_eq!(parse(step.words()), Ok(command));
        assert!(elevate_request(own, system, step.words()).is_ok());
    }
}

/// Every file of Rust under a folder.
fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).expect("a folder of the source") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|end| end == "rs") {
            found.push(path);
        }
    }
}

/// The function that asks Windows for administrator rights is made in one file, named by
/// its crate, and called in one place: the real wiring of the flows. No test names it.
#[test]
fn only_the_wiring_asks_windows() {
    // The names are put together here, so that this file does not hold them.
    let function = concat!("run_", "elevated");
    let call = concat!("run_", "elevated(");
    let verb = concat!("\"run", "as\"");
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the folder of all crates");
    let mut files = Vec::new();
    sources(crates, &mut files);
    assert!(files.len() > 30, "the whole source is read");

    let (mut named, mut called, mut verbs) = (Vec::new(), Vec::new(), Vec::new());
    for file in files {
        let text = fs::read_to_string(&file).expect("a file of the source");
        let name = file
            .strip_prefix(crates)
            .expect("a file under the crates")
            .to_string_lossy()
            .replace('\\', "/");
        let tests = text
            .split_once("#[cfg(test)]")
            .map_or("", |(_, tests)| tests);
        assert!(!tests.contains(function), "a test of {name} names it");
        for _ in text.matches(call) {
            called.push(name.clone());
        }
        if text.contains(function) {
            named.push(name.clone());
        }
        if text.contains(verb) {
            verbs.push(name);
        }
    }
    for list in [&mut named, &mut called, &mut verbs] {
        list.sort();
    }

    assert_eq!(
        named,
        [
            "setup/src/wiring.rs",
            "win-setup/src/lib.rs",
            "win-setup/src/rights.rs",
        ]
    );
    // Once where it is made, and once where it is called.
    assert_eq!(called, ["setup/src/wiring.rs", "win-setup/src/rights.rs"]);
    // The other one is the app, which starts the installed reader in that way.
    assert_eq!(
        verbs,
        ["win-setup/src/rights.rs", "win-user/src/programs.rs"]
    );
}
