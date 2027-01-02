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
    Choices(bool),
    Message(Shown),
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
            home_assistant: false,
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
    }
}

fn failure() -> WinError {
    WinError {
        call: "a made-up call",
        code: 5,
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
        let (main, text) = if with_service {
            (say::HOW_TO_START, "")
        } else {
            (say::INSTALL_QUESTION, say::NO_SERVICE_NOTE)
        };
        let expected = ChoicesWords {
            title: "CCOmem setup",
            main,
            text,
            start_with_windows: "Start with Windows",
            start_when_asked: "Start when I ask",
            home_assistant: "Set up Home Assistant afterwards",
            foot: "Next, Windows asks for permission to install. Nothing on this PC has changed \
                   yet.",
            install: "Install",
            cancel: "Cancel",
        };
        assert_eq!(*words, expected);
        self.calls.borrow_mut().push(Call::Choices(with_service));
        self.choices
    }

    fn message(&mut self, message: &Message<'_>) -> Result<MessageAnswer, UiError> {
        assert_eq!(message.title, "CCOmem setup");
        self.calls.borrow_mut().push(Call::Message(Shown {
            main: message.main.to_string(),
            text: message.text.to_string(),
            yes: message.yes.to_string(),
            no: message.no.map(str::to_string),
            box_text: message.box_text.map(str::to_string),
            default: message.default,
        }));
        self.message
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

struct FakeOwnFolder(Calls, bool);

impl OwnFolder for FakeOwnFolder {
    fn remove(&mut self) -> bool {
        self.0.borrow_mut().push(Call::RemoveOwnFolder);
        self.1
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
                own_folder: &mut FakeOwnFolder(calls.clone(), self.own_folder_goes),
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

/// The last window of an install, with these sentences and the one about the command.
fn installed(sentences: &[&str]) -> Call {
    let text = [sentences, &[THE_COMMAND]].concat();
    last_window("CCOmem is installed.", &text)
}

const THE_COMMAND: &str =
    "To see how CCOmem stands, open a new Command Prompt window and type: ccomem status";

/// The same where a console may not find the app by its name.
const THE_WHOLE_COMMAND: &str =
    "To see how CCOmem stands, open a new Command Prompt window and type: \
     \"X:\\Program Files\\CCOmem\\ccomem.exe\" status";

/// Said where a CCOmem that ran was ended, and setup does not start it again.
const TO_START: &str = "CCOmem is not running now. To start it: ccomem start";

/// The same after an install that came to nothing. An earlier one may have ended before the
/// folder was in the search path.
const TO_START_BY_ITS_PATH: &str =
    "CCOmem is not running now. To start it, open a new Command Prompt window and type: \
     \"X:\\Program Files\\CCOmem\\ccomem.exe\" start";

/// Said where the step with rights found a program of CCOmem that setup had not ended.
const TO_END_IT: &str =
    "Close every CCOmem window, and sign out other Windows accounts that run CCOmem. To end a \
     CCOmem without a window, open a new Command Prompt window and type: \
     \"X:\\Program Files\\CCOmem\\ccomem.exe\" stop\n\nThen start setup again.";

/// The last window of an install, with this line and these sentences.
fn last_window(main: &str, sentences: &[&str]) -> Call {
    Call::Message(Shown {
        main: main.to_string(),
        text: sentences.join("\n\n"),
        yes: "Link this PC now".to_string(),
        no: Some("Close".to_string()),
        box_text: None,
        default: DefaultButton::No,
    })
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

/// The app, run in a console window of its own for as long as it takes.
fn in_a_console(words: &str) -> Call {
    let file = "ccomem.exe".to_string();
    Call::Run(file, words.to_string(), Window::OwnConsole, None)
}

/// The app without a window, started for good.
fn app_started() -> Call {
    let file = "ccomemw.exe".to_string();
    Call::Start(file, "run".to_string(), Window::Detached)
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

/// Everything in its order, for "Start with Windows" with the link and Home Assistant.
#[test]
fn an_install_that_starts_with_windows() {
    let mut pc = Pc {
        choices: Ok(Some(Choices {
            start: Start::Windows,
            home_assistant: true,
        })),
        ..pc()
    };

    let (status, calls) = pc.install();

    assert_eq!(status, Status::Done);
    assert_eq!(
        calls,
        [
            first_notice(SITE),
            Call::Choices(true),
            stop(),
            ask("elevated install service=auto"),
            kept_answer(false, SITE),
            kept_start("windows"),
            sign_in(Some(SIGN_IN_COMMAND)),
            installed(&[say::SENT_WHILE_LINKED, say::SENT_TO_HOME_ASSISTANT]),
            in_a_console("link"),
            in_a_console("ha setup"),
            app_started(),
        ]
    );
    let kept = stored_decision(&pc.store).expect("a decision that reads back");
    assert!(kept.agreed && !kept.share);
    assert_eq!(kept.version, NOTICE_VERSION);
    assert!(!needs_notice(Some(&kept), SITE));
}

/// "Start when I ask" and no service at all: nothing starts at sign-in, and nothing is
/// started at the end.
#[test]
fn an_install_that_starts_when_asked() {
    for (with_service, start, service) in [
        (true, Start::Ask, "service=manual"),
        (false, Start::Ask, "service=none"),
        // Without a service nothing starts with Windows, whatever the page gave back.
        (false, Start::Windows, "service=none"),
    ] {
        let mut pc = Pc {
            choices: Ok(Some(Choices {
                start,
                home_assistant: false,
            })),
            ..pc()
        };

        let (status, calls) = pc.go(Flow::Install { with_service });

        assert_eq!(status, Status::Done);
        assert_eq!(
            calls,
            [
                first_notice(SITE),
                Call::Choices(with_service),
                stop(),
                ask(&format!("elevated install {service}")),
                kept_answer(false, SITE),
                kept_start("ask"),
                sign_in(None),
                last_window(
                    "CCOmem is installed.",
                    &[say::SENT_WHILE_LINKED, THE_COMMAND, TO_START]
                ),
                in_a_console("link"),
            ]
        );
    }
    // On a PC that is new to CCOmem there was no app to end.
    for stopped in [Ok(None), Err(failure())] {
        let mut pc = Pc {
            choices: Ok(Some(Choices {
                start: Start::Ask,
                home_assistant: false,
            })),
            runs: vec![("stop", stopped)],
            ..pc()
        };
        let (_, calls) = pc.install();
        assert_eq!(calls[7], installed(&[say::SENT_WHILE_LINKED]));
    }
}

/// The person closes the last window: nothing is linked. Home Assistant needs no link, so it is
/// set up all the same for a person who ticked its box, and for nobody else.
#[test]
fn closing_the_last_window_links_nothing() {
    let closed = Ok(MessageAnswer {
        yes: false,
        box_ticked: false,
    });
    let no_window = Err(UiError::NoTaskDialog);
    for (message, home_assistant) in [(closed, false), (closed, true), (no_window, true)] {
        let mut pc = Pc {
            choices: Ok(Some(Choices {
                start: Start::Windows,
                home_assistant,
            })),
            message,
            ..pc()
        };

        let (status, calls) = pc.install();

        assert_eq!(status, Status::Done);
        let mut said = vec![say::SENT_WHILE_LINKED];
        said.extend(home_assistant.then_some(say::SENT_TO_HOME_ASSISTANT));
        let mut last = vec![installed(&said)];
        last.extend(home_assistant.then(|| in_a_console("ha setup")));
        last.push(app_started());
        assert_eq!(calls[7..], last);
    }
}

/// The box about other players starts empty, also for a person who ticked it before, and
/// is kept as they leave it.
#[test]
fn the_box_about_other_players_is_theirs() {
    for share in [false, true] {
        let before = Decision {
            agreed: true,
            share: true,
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

        assert_eq!(calls[0], first_notice(SITE));
        assert_eq!(calls[4], kept_answer(share, SITE));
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
        assert_eq!(calls[4], kept_answer(false, site), "{kept:?}");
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

        assert_eq!(pc.install(), (Status::Cancelled, vec![first_notice(SITE)]));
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

        let expected = vec![first_notice(SITE), Call::Choices(with_service)];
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
            stop(),
            ask("elevated install service=auto"),
            told("Nothing was installed.", TO_START_BY_ITS_PATH),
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
    assert_eq!(calls[4..], [told(sentence, TO_START_BY_ITS_PATH)]);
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
            let window = if elevated { 3 } else { 4 };
            let mut text = match ended.status {
                Status::DataFolder | Status::ServiceNotRegistered => vec![say::PROGRAMS_ARE_THERE],
                Status::NotToItsEnd => vec![say::NOT_KNOWN_HOW_FAR],
                Status::StillRunning => vec![TO_END_IT],
                _ => vec![],
            };
            // Of a CCOmem that still runs nobody says that it does not run. And how to start one
            // is said only where the programs of before are in their places.
            let not_running = match ended.status {
                Status::StillRunning => None,
                Status::NoFiles | Status::BadFile | Status::ServiceNotStopped => {
                    Some(TO_START_BY_ITS_PATH)
                }
                _ => Some("CCOmem is not running now."),
            };
            text.extend(not_running.filter(|_| !elevated));
            assert_eq!(
                calls[window..],
                [told(&ended.sentence(), &text.join("\n\n"))]
            );
            assert_eq!(pc.store, FakeStore::new());
        }
    }

    // A number that is none of setup's own is what Windows gives for a program that broke.
    for number in [8, 255, 256, 0x2A00_0509, 0xC000_0005] {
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
        let text = format!("{}\n\nCCOmem is not running now.", say::NOT_KNOWN_HOW_FAR);
        assert_eq!(calls[4..], [told(&sentence, &text)]);
    }
}

/// What can be missing while the install stands: it goes on, and the last window says what
/// is missing, with Windows' number.
#[test]
fn the_last_window_says_what_is_missing() {
    let of_windows = "Windows gave the error number 1053.";
    let no_entry = format!("{} {of_windows}", Status::NoEntry.sentence());
    let no_path = format!("{} {of_windows}", Status::NotOnSearchPath.sentence());
    let no_reader = "CCOmem is installed, but its reader could not be started. Windows gave the \
                     error number 1053.";
    for (status, main, mut sentences) in [
        (
            Status::NoEntry,
            say::INSTALLED,
            vec![say::SENT_WHILE_LINKED, &no_entry, THE_WHOLE_COMMAND],
        ),
        // The name alone would not be found.
        (
            Status::NotOnSearchPath,
            say::INSTALLED,
            vec![say::SENT_WHILE_LINKED, &no_path, THE_WHOLE_COMMAND],
        ),
        // Without the reader nothing works, so that comes first.
        (
            Status::ReaderNotStarted,
            no_reader,
            vec![
                say::RESTART_FOR_THE_READER,
                say::SENT_WHILE_LINKED,
                THE_WHOLE_COMMAND,
            ],
        ),
    ] {
        let ended = Ended::after(status, 1053);
        let mut pc = Pc {
            windows_says: Ok(ended.code()),
            ..pc()
        };
        let before = Some(json!("windows"));
        pc.store.set("start", before).expect("the store works");

        let (said, calls) = pc.install();

        assert_eq!(said, status);
        // An app that was ended before is started once, at the end.
        assert_eq!(
            calls[4..],
            [
                kept_answer(false, SITE),
                kept_start("windows"),
                sign_in(Some(SIGN_IN_COMMAND)),
                last_window(main, &sentences),
                in_a_console("link"),
                app_started(),
            ]
        );

        let mut elevated = Pc {
            elevated: true,
            here: ended,
            ..self::pc()
        };
        let (said, calls) = elevated.install();
        assert_eq!(said, status);
        sentences.retain(|sentence| *sentence != THE_WHOLE_COMMAND);
        let to_link = r#""X:\Program Files\CCOmem\ccomem.exe" link"#;
        let to_link = say::app_not_started_with_rights(to_link);
        sentences.extend([
            to_link.as_str(),
            say::NOTHING_KEPT_WITH_RIGHTS,
            say::STARTS_AT_NEXT_SIGN_IN,
        ]);
        assert_eq!(calls.last(), Some(&told(main, &sentences.join("\n\n"))));
    }
}

/// An app of an earlier install is ended before its files are replaced. When nothing comes
/// of the install, one that starts with Windows is started again.
#[test]
fn an_app_that_was_ended_is_started_again() {
    for (kept, stopped, started_again) in [
        (Some(json!("windows")), Ok(Some(0)), true),
        (Some(json!("windows")), Ok(None), false),
        (Some(json!("windows")), Err(failure()), false),
        (Some(json!("ask")), Ok(Some(0)), false),
        (None, Ok(Some(0)), false),
    ] {
        for (says, still_runs) in [
            (Err(ElevateError::Declined), false),
            (Ok(13), false),
            (Ok(12), true),
        ] {
            let mut pc = Pc {
                windows_says: says,
                runs: vec![("stop", stopped)],
                ..pc()
            };
            pc.store
                .set("start", kept.clone())
                .expect("the store works");

            let (_, calls) = pc.install();

            assert_eq!(calls[2], stop());
            assert_eq!(calls.contains(&app_started()), started_again, "{kept:?}");
            // One that is not started again is told of.
            let Some(Call::Message(last)) = calls.last() else {
                panic!("{calls:?}");
            };
            let told_of = last.text.contains("CCOmem is not running now.");
            let ended = pc.runs == [("stop", Ok(Some(0)))];
            assert_eq!(told_of, ended && !started_again && !still_runs, "{kept:?}");
        }
    }
}

/// The app talks to a site and never runs with administrator rights. So a setup that has
/// them starts no program at all, touches no file of the person, and says so. In their own
/// folder any program of theirs can put a link that leads somewhere else.
#[test]
fn with_the_rights_no_program_is_started() {
    let to_link = say::app_not_started_with_rights("ccomem link");
    let to_set_up = say::home_assistant_yourself("ccomem ha setup");
    for (start, own_sentence) in [
        (Start::Windows, Some(say::STARTS_AT_NEXT_SIGN_IN)),
        (Start::Ask, None),
    ] {
        let mut pc = Pc {
            elevated: true,
            choices: Ok(Some(Choices {
                start,
                home_assistant: true,
            })),
            ..pc()
        };

        let (status, calls) = pc.install();

        assert_eq!(status, Status::Done);
        let mut said = vec![
            say::SENT_WHILE_LINKED,
            say::SENT_TO_HOME_ASSISTANT,
            &to_link,
            say::NOTHING_KEPT_WITH_RIGHTS,
            &to_set_up,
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
            sign_in(None),
            Call::TakeHere(Step::Uninstall),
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
    assert_eq!(calls[7], window);
    assert_eq!(calls[8..], [in_a_console("link"), app_started()]);

    for (start, sentence) in [
        (Start::Windows, say::SIGN_IN_NOT_SET),
        (Start::Ask, say::SIGN_IN_NOT_REMOVED),
    ] {
        let mut no_entry = Pc {
            choices: Ok(Some(Choices {
                start,
                home_assistant: false,
            })),
            sign_in_fails: true,
            ..pc()
        };
        let (status, calls) = no_entry.install();
        assert_eq!(status, Status::Done);
        let mut text = vec![say::SENT_WHILE_LINKED, sentence, THE_COMMAND];
        text.extend((start == Start::Ask).then_some(TO_START));
        assert_eq!(calls[7], last_window("CCOmem is installed.", &text));
    }
}

/// An app that cannot be started is said once, and the install stands.
#[test]
fn an_app_that_does_not_start_is_said() {
    let both = Choices {
        start: Start::Windows,
        home_assistant: true,
    };
    for (runs, start_fails, last) in [
        (
            vec![("link", Err(failure()))],
            false,
            vec![in_a_console("link"), app_started()],
        ),
        (
            vec![("ha setup", Err(failure()))],
            true,
            vec![
                in_a_console("link"),
                in_a_console("ha setup"),
                app_started(),
            ],
        ),
        (
            vec![],
            true,
            vec![
                in_a_console("link"),
                in_a_console("ha setup"),
                app_started(),
            ],
        ),
    ] {
        let mut pc = Pc {
            choices: Ok(Some(both)),
            runs,
            start_fails,
            ..pc()
        };

        let (status, calls) = pc.install();

        assert_eq!(status, Status::Done);
        let (say, before) = calls[8..].split_last().expect("calls");
        assert_eq!(before, last);
        assert_eq!(*say, told(say::APP_NOT_STARTED, ""));
    }

    // One that started and ended badly has said so itself, in its own window.
    let mut pc = Pc {
        runs: vec![("link", Ok(Some(1)))],
        ..pc()
    };
    assert_eq!(pc.install().1[8..], [in_a_console("link"), app_started()]);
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
                stop(),
                sign_in(None),
                ask("elevated uninstall"),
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
            stop(),
            unlink(),
            sign_in(None),
            ask("elevated uninstall"),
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
        assert_eq!(calls[5..], [told(not_all, &said.join("\n\n"))]);
    }
}

/// A no to Windows after the PC was unlinked: the window says that nothing was removed, and
/// what was done before. The person's own folder stays.
#[test]
fn a_no_to_windows_removes_nothing() {
    for (says, main, status) in [
        (
            Err(ElevateError::Declined),
            "CCOmem was not removed.",
            Status::NotAllRemoved,
        ),
        (
            Err(ElevateError::Failed(2)),
            "Windows could not start the step with administrator rights. Windows gave the \
             error number 2.",
            Status::NotStarted,
        ),
        (
            Ok(0xC000_0005),
            "The step with administrator rights began, but it did not come to its end. Windows \
             gave the error number 3221225477.",
            Status::NotToItsEnd,
        ),
        // What an install ends with is no end of a removal.
        (
            Ok(13),
            "The step with administrator rights began, but it did not come to its end.",
            Status::NotToItsEnd,
        ),
    ] {
        let mut pc = Pc {
            windows_says: says,
            ..removing(true)
        };
        let (ended, calls) = pc.go(Flow::Uninstall);
        assert_eq!(ended, status);
        let said = [
            say::ALREADY_UNLINKED,
            say::NOT_RUNNING_NOW,
            say::NO_LONGER_AT_SIGN_IN,
        ]
        .join("\n\n");
        assert_eq!(calls[4..], [ask("elevated uninstall"), told(main, &said)]);

        // Without the box, and with an entry that stayed, that is what is said.
        let mut pc = Pc {
            windows_says: says,
            sign_in_fails: true,
            runs: vec![("stop", Ok(Some(1)))],
            ..removing(false)
        };
        let (_, calls) = pc.go(Flow::Uninstall);
        assert_eq!(calls[4..], [told(main, say::SIGN_IN_NOT_REMOVED)]);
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
        assert_eq!(calls[5..], [Call::RemoveOwnFolder, told(not_all, &said)]);
    }

    let mut own_files_left = Pc {
        own_folder_goes: false,
        ..removing(true)
    };
    let (status, calls) = own_files_left.go(Flow::Uninstall);
    assert_eq!(status, Status::NotAllRemoved);
    let said = [say::WHAT_STAYS, say::OWN_FILES_NOT_REMOVED].join("\n\n");
    assert_eq!(calls[6], told(not_all, &said));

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
    assert_eq!(calls[4], told(not_all, &said));
}

// ---- Raw access.

fn raw_question() -> Call {
    Call::Message(Shown {
        main: "Switch raw access on?".to_string(),
        text: say::RAW_WARNING.to_string(),
        yes: "Switch it on".to_string(),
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
            told("Raw access is on.", ""),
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
        [ask("elevated raw off"), told("Raw access is off.", "")]
    );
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
            "Raw access could not be switched.",
        ),
        (
            Ok(Ended::after(Status::RawNotSwitched, 1053).code()),
            Status::RawNotSwitched,
            "Raw access could not be switched. Windows gave the error number 1053.",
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
