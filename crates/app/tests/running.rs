//! The running app from end to end: whom it sends to, that neither of the two
//! waits for the other, that there is one app only, and how it is started,
//! ended and started again.

mod common;

use ccomem_app::address::Address;
use ccomem_app::commands::{self, Command};
use ccomem_app::outside::{CtrlCOrCommand, Stop};
use ccomem_app::programs::Setup;
use ccomem_app::run::{CannotStart, Over};
use ccomem_app::startstop::{set_starts_with_windows, NotSet};
use ccomem_app::state::App;
use ccomem_app::web::{Step, Web, WebError};
use ccomem_ports::{Store, WebFailure};
use ccomem_win_user::{ServiceState, SetupStep, SignIn};
use common::pc::{hold_as_app, HaDoes, Pc, AWAY};
use common::{random_text, set};
use serde_json::json;
use std::cell::RefCell;
use std::os::windows::fs::OpenOptionsExt;
use std::process::{Command as Program, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

const NOTHING_TO_DO: &str = "Nothing to do yet. Link this PC (ccomem link) or set up Home \
                             Assistant (ccomem ha setup).";
const RUNS_ALREADY: &str = "CCOmem is already running for this Windows account. ccomem status \
                            shows what it does; ccomem stop ends it.";
const IN_BACKGROUND: &str = "CCOmem is running in the background. ccomem status shows what it \
                             does; ccomem stop ends it.";

// ---- Whom it sends to ----

#[test]
fn with_a_link_alone_only_the_site_hears() {
    let pc = Pc::new();
    pc.at(100, |pc| pc.set_silver(6));
    assert!(pc.run(500));
    assert_eq!(pc.times(), [0, 100]);
    assert_eq!(pc.messages(), []);
}

#[test]
fn with_home_assistant_alone_only_it_hears() {
    let pc = Pc::new();
    pc.without_link();
    pc.set_up_ha();
    pc.at(100, |pc| pc.set_silver(6));
    assert!(pc.run(500), "{:?}", pc.said.borrow());
    assert_eq!(pc.times(), [0; 0]);
    let sent = [(0, true), (100, true), (400, true), (500, false)];
    assert_eq!(pc.messages(), sent);
    let messages = pc.ha.messages.lock().unwrap();
    assert_eq!(messages[0].1["characters"][0]["name"], "Alpha");
    assert_eq!(messages[1].1["characters"][0]["silver"], 6);
    assert_eq!(pc.said("sending to your Home Assistant only"), 1);
    assert_eq!(pc.said("Home Assistant: it took the message."), 1);
    let tried = pc.home().tried().unwrap();
    assert_eq!((tried.word, tried.time), ("taken", common::NOW + 400));
    assert!(pc.log().contains(" home-assistant taken 0\n"));
}

#[test]
fn with_both_each_hears_in_its_own_time() {
    let pc = Pc::new();
    pc.set_up_ha();
    pc.at(100, |pc| pc.set_silver(6));
    pc.at(130, |pc| pc.set_silver(7));
    assert!(pc.run(200));
    assert_eq!(pc.times(), [0, 100, 160]);
    let sent = [(0, true), (100, true), (130, true), (200, false)];
    assert_eq!(pc.messages(), sent);
}

#[test]
fn with_neither_it_says_what_to_do() {
    let pc = Pc::new();
    pc.without_link();
    for command in [Command::Run, Command::Start] {
        assert!(!pc.command(command));
    }
    assert_eq!(
        pc.run_held(100),
        Over::CannotStart(CannotStart::NothingToDo)
    );
    assert_eq!(pc.said(NOTHING_TO_DO), 2);
    assert_eq!(pc.has.borrow().connects, 0);
    assert_eq!(pc.log().matches("not-started nothing-to-do").count(), 1);
}

#[test]
fn home_assistant_can_come_and_go() {
    let pc = Pc::new();
    pc.at(100, |pc| pc.set_up_ha());
    pc.at(200, |pc| assert!(pc.command(Command::HaOff)));
    pc.at(210, |pc| pc.set_silver(6));
    assert!(pc.run(300));
    assert_eq!(pc.messages(), [(100, true)]);
    assert_eq!(pc.times(), [0, 210]);
    assert_eq!(pc.home().tried(), None);
    // Without a link nobody is left then.
    let pc = Pc::new();
    pc.without_link();
    pc.set_up_ha();
    pc.at(100, |pc| assert!(pc.command(Command::HaOff)));
    assert!(!pc.run(300));
    assert_eq!(pc.said("Home Assistant was switched off"), 1);
    assert_eq!(pc.messages(), [(0, true)]);
}

#[test]
fn a_yes_taken_back_silences_both() {
    let pc = Pc::new();
    pc.set_up_ha();
    pc.at(35, |pc| {
        pc.answer_notice(json!({"agreed": false}));
        pc.set_silver(6);
    });
    assert!(!pc.run(300));
    // Not even the last message goes.
    assert_eq!((pc.times(), pc.messages()), (vec![0], vec![(0, true)]));
}

// ---- Neither waits for the other ----

#[test]
fn failing_messages_hold_up_no_batch() {
    let pc = Pc::new();
    pc.set_up_ha();
    *pc.ha.does.lock().unwrap() = HaDoes::Fail;
    for second in (5..600).step_by(5) {
        pc.at(second, move |pc| pc.set_silver(second));
    }
    assert!(pc.run(600));
    assert_eq!(pc.times(), (0..600).step_by(60).collect::<Vec<u64>>());
    let tries: Vec<u64> = pc.messages().iter().map(|one| one.0).collect();
    assert_eq!(tries, [0, 30, 90, 210, 510, 600]);
    let text = "Home Assistant: it could not be reached. It is tried again.";
    assert_eq!(pc.said(text), 1);
}

#[test]
fn hanging_messages_hold_up_no_batch() {
    let pc = Pc::new();
    pc.set_up_ha();
    *pc.ha.does.lock().unwrap() = HaDoes::Hang;
    for second in (5..600).step_by(5) {
        pc.at(second, move |pc| pc.set_silver(second));
    }
    // The last message is taken again.
    pc.at(590, |pc| *pc.ha.does.lock().unwrap() = HaDoes::Take);
    let started = Instant::now();
    assert!(pc.run(600));
    assert_eq!(pc.times(), (0..600).step_by(60).collect::<Vec<u64>>());
    let messages = pc.messages();
    assert_eq!(messages[0], (0, true));
    // The one under way is given up at the end, and the last one goes all the same.
    assert_eq!(messages.last(), Some(&(600, false)));
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// A way to a site that takes its whole time limit and then fails.
struct SlowSite<'a> {
    pc: &'a Pc,
    /// How many messages Home Assistant had when each request was over.
    heard: Rc<RefCell<Vec<usize>>>,
}

impl Web for SlowSite<'_> {
    fn send(
        &self,
        _: &str,
        _: &Address,
        _: &[(&str, &str)],
        _: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        // The message of the same look gets there while this request is under way.
        let (before, started) = (self.heard.borrow().len(), Instant::now());
        while self.pc.messages().len() <= before && started.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.heard.borrow_mut().push(self.pc.messages().len());
        self.pc.wait_seconds(35);
        Err(WebError::Failed {
            step: Step::Receive,
            code: 12002,
        })
    }
}

#[test]
fn a_site_that_hangs_holds_up_no_message() {
    let pc = Pc::new();
    pc.set_up_ha();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let site = SlowSite {
        pc: &pc,
        heard: Rc::clone(&heard),
    };
    pc.at(90, |pc| pc.set_silver(6));
    let mut outside = pc.outside();
    outside.web = &site;
    pc.until.set(200);
    let home = pc.home();
    assert!(commands::run(Command::Run, &outside, &home));
    // The site was tried at 0, and again a minute after that try was over.
    assert_eq!(*heard.borrow(), [1, 2]);
    let messages = pc.messages();
    assert_eq!((messages[0], messages.len()), ((0, true), 3));
    assert_eq!(messages.last(), Some(&(200, false)));
}

#[test]
fn an_ended_link_leaves_the_messages() {
    let pc = Pc::new();
    pc.set_up_ha();
    pc.door().standing["linked"] = json!(false);
    pc.at(100, |pc| pc.set_silver(6));
    assert!(pc.run(200));
    assert_eq!(pc.times(), [0]);
    let sent = [(0, true), (100, true), (200, false)];
    assert_eq!(pc.messages(), sent);
    // The next run knows it from the start.
    assert!(pc.run(300));
    assert_eq!(pc.times(), [0]);
    assert_eq!(pc.messages()[3..], [(200, true), (300, false)]);
    assert_eq!(pc.said("this PC is no longer linked"), 2);
}

#[test]
fn a_reader_that_is_away_ends_no_message() {
    let pc = Pc::new();
    pc.set_up_ha();
    pc.at(5, |pc| pc.has.borrow_mut().error = Some(AWAY));
    pc.at(400, |pc| pc.has.borrow_mut().error = None);
    assert!(pc.run(420));
    // Nothing is said of a time in which nothing was known.
    let messages = pc.messages();
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert_eq!((messages[0], messages[2]), ((0, true), (420, false)));
    assert!(messages[1].0 >= 400);
}

// ---- One app ----

#[test]
fn a_second_one_says_so() {
    let pc = Pc::new();
    pc.at(100, |pc| assert!(pc.command(Command::Run)));
    pc.at(120, |pc| assert!(pc.command(Command::Start)));
    pc.at(130, |pc| {
        assert_eq!(pc.home().running_app(), Some(App::Console));
    });
    assert!(pc.run(200));
    assert_eq!(pc.said(RUNS_ALREADY), 2);
    assert_eq!(pc.plays.borrow().app_starts, 0);
    assert_eq!(pc.home().running_app(), None);
    assert!(!pc.folder.join("run.lock").exists());
}

/// Set for the copy of this test program that the next test starts.
const CHILD: &str = "CCOMEM_TEST_LOCK";

#[test]
fn a_killed_app_leaves_the_lock_free() {
    if let Some(folder) = std::env::var_os(CHILD) {
        let _held = hold_as_app(&ccomem_app::state::Home::new(folder.into()));
        println!("held");
        std::thread::sleep(Duration::from_secs(60));
        return;
    }
    let pc = Pc::new();
    let mut child = Program::new(std::env::current_exe().unwrap())
        .args(["a_killed_app_leaves_the_lock_free", "--nocapture"])
        .env(CHILD, &pc.folder)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while pc.home().running_app().is_none() && started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let running = pc.home().running_app();
    let second = pc.home().only_app();
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(running, Some(App::Background));
    assert!(matches!(second, Ok(None)));
    assert_eq!(pc.home().running_app(), None);
    assert!(pc.home().only_app().unwrap().is_some());
    // What a power cut leaves behind is no running app either.
    std::fs::write(pc.folder.join("run.lock"), "b").unwrap();
    assert_eq!(pc.home().running_app(), None);
}

// ---- Stop ----

#[test]
fn the_loop_ends_soon_after_it_is_asked() {
    let pc = Pc::new();
    pc.set_up_ha();
    let asked = Rc::new(RefCell::new(None));
    let keeps = Rc::clone(&asked);
    pc.at(33, move |pc| {
        *keeps.borrow_mut() = Some(pc.home().ask_end().unwrap());
    });
    assert!(pc.run(500));
    assert!(pc.running.get() <= Duration::from_secs(35));
    // Home Assistant hears that it ended.
    let last = pc.messages().last().copied().unwrap();
    assert!(!last.1 && last.0 <= 35);
    asked.take();
    assert!(!pc.folder.join("run.stop").exists());
}

#[test]
fn a_left_over_stop_ends_nothing() {
    let pc = Pc::new();
    std::fs::write(pc.folder.join("run.stop"), "").unwrap();
    assert!(pc.run(100));
    assert!(pc.running.get() >= Duration::from_secs(100));
    assert!(!pc.folder.join("run.stop").exists());
}

#[test]
fn stop_with_nothing_running() {
    let pc = Pc::new();
    std::fs::write(pc.folder.join("run.stop"), "").unwrap();
    assert!(pc.command(Command::Stop));
    assert_eq!(
        *pc.said.borrow(),
        ["CCOmem is not running for this Windows account."]
    );
    assert!(!pc.folder.join("run.stop").exists());
    // Where there is no folder, none is made.
    let nowhere = std::env::temp_dir().join(format!("ccomem-test-{}", random_text()));
    let home = ccomem_app::state::Home::new(nowhere.clone());
    let stopped = commands::run(Command::Stop, &pc.outside(), &home);
    assert!(stopped && !nowhere.exists());
}

#[test]
fn stop_waits_until_the_app_has_ended() {
    let pc = Pc::new();
    pc.plays.borrow_mut().app = Some(hold_as_app(&pc.home()));
    assert!(!pc.command(Command::Stop));
    assert_eq!(pc.said("It did not end within 10 seconds."), 1);
    let waited = pc.running.get().as_secs();
    assert_eq!(waited, 10);
    pc.at(waited + 3, |pc| {
        assert!(pc.home().end_asked());
        pc.plays.borrow_mut().app = None;
    });
    assert!(pc.command(Command::Stop));
    assert_eq!(pc.said("CCOmem has stopped."), 1);
    assert_eq!(pc.home().running_app(), None);
    assert!(!pc.home().end_asked());
}

// ---- Start ----

#[test]
fn start_needs_the_reader_and_the_app() {
    let pc = Pc::new();
    pc.has.borrow_mut().error = Some(AWAY);
    pc.plays.borrow_mut().service = ServiceState::Stopped;
    assert!(pc.command(Command::Start));
    let plays = pc.plays.borrow();
    let counts = (plays.service_starts, plays.asked, plays.app_starts);
    assert_eq!(counts, (1, 0, 1));
    assert_eq!(*pc.said.borrow(), [IN_BACKGROUND]);
}

#[test]
fn start_says_when_the_app_does_not_begin() {
    let pc = Pc::new();
    pc.plays.borrow_mut().begins = false;
    assert!(!pc.command(Command::Start));
    assert_eq!(pc.said("did not start in the background"), 1);
    assert!((5..7).contains(&pc.running.get().as_secs()));
}

#[test]
fn windows_asks_only_when_it_may() {
    const WILL_ASK: &str = "Windows will now ask for permission to start the reader.";
    for (command, attended, asks) in [
        (Command::Start, false, true),
        (Command::Run, true, true),
        (Command::Run, false, false),
        (Command::Status, true, false),
        (Command::Characters, true, false),
        (Command::Preview, true, false),
    ] {
        let pc = Pc::new();
        pc.has.borrow_mut().error = Some(AWAY);
        pc.attended.set(attended);
        pc.until.set(100);
        let done = pc.command(command.clone());
        let waits = command == Command::Run && !asks;
        assert_eq!(done, waits || command == Command::Status, "{command:?}");
        assert_eq!(pc.plays.borrow().asked, usize::from(asks), "{command:?}");
        assert_eq!(pc.said(WILL_ASK), usize::from(asks));
        assert_eq!(
            pc.said("The reader was not started."),
            usize::from(asks),
            "{command:?}"
        );
        let how = pc.said("not running. Start it with: ccomem start");
        assert_eq!(how, usize::from(!asks), "{command:?}");
    }
    // The program that stays has no such question at its start, also with a person there.
    let pc = Pc::new();
    pc.has.borrow_mut().error = Some(AWAY);
    pc.attended.set(true);
    assert_eq!(pc.run_held(100), Over::Asked);
    assert_eq!(pc.plays.borrow().asked, 0);
    // After a yes it goes on.
    let pc = Pc::new();
    pc.has.borrow_mut().error = Some(AWAY);
    pc.attended.set(true);
    pc.plays.borrow_mut().allows = true;
    assert!(pc.run(100));
    assert_eq!(pc.times(), [0]);
}

#[test]
fn a_stopped_service_is_started() {
    for command in [
        Command::Run,
        Command::Status,
        Command::Characters,
        Command::Preview,
    ] {
        let pc = Pc::new();
        pc.has.borrow_mut().error = Some(AWAY);
        pc.plays.borrow_mut().service = ServiceState::Stopped;
        pc.until.set(100);
        assert!(pc.command(command.clone()), "{command:?}");
        let plays = pc.plays.borrow();
        assert_eq!((plays.service_starts, plays.asked), (1, 0), "{command:?}");
    }
    // One that stops while the app runs is started again.
    let pc = Pc::new();
    pc.at(50, |pc| {
        pc.plays.borrow_mut().service = ServiceState::Stopped;
        pc.has.borrow_mut().error = Some(AWAY);
    });
    pc.at(60, |pc| pc.set_silver(6));
    assert!(pc.run(200));
    assert_eq!(pc.plays.borrow().service_starts, 1);
    assert_eq!(pc.times().len(), 2);
}

#[test]
fn without_a_reader_nothing_is_started() {
    for command in [
        Command::Run,
        Command::Start,
        Command::Characters,
        Command::Preview,
        Command::Status,
    ] {
        let pc = Pc::new();
        pc.has.borrow_mut().error = Some(AWAY);
        pc.plays.borrow_mut().file = false;
        pc.plays.borrow_mut().service = ServiceState::Stopped;
        assert!(!pc.command(command.clone()), "{command:?}");
        let text = "CCOmem's reader is not installed on this PC. Run ccomem-setup.exe first.";
        assert_eq!(pc.said(text), 1, "{command:?}");
        assert_eq!(pc.plays.borrow().service_starts, 0);
        assert!(pc.running.get() < Duration::from_secs(1));
    }
}

/// What Windows goes by and what the program keeps of the choice say the same, or neither is
/// changed.
#[test]
fn starting_with_windows_is_set_in_both_places() {
    let pc = Pc::new();
    let start = |pc: &Pc| pc.home().store().unwrap().get("start");
    for (on, entry, word) in [
        (true, SignIn::On, "windows"),
        (true, SignIn::On, "windows"),
        (false, SignIn::Off, "ask"),
    ] {
        let set = set_starts_with_windows(&pc.outside(), &pc.home(), on);
        assert_eq!(set, Ok(()));
        assert_eq!(pc.plays.borrow().sign_in, entry);
        assert_eq!(start(&pc), Some(json!(word)));
    }
    // Windows says no.
    pc.plays.borrow_mut().sign_in_kept = false;
    let set = set_starts_with_windows(&pc.outside(), &pc.home(), true);
    assert!(matches!(set, Err(NotSet::Windows(_))), "{set:?}");
    assert_eq!(start(&pc), Some(json!("ask")));
    // The settings cannot be used.
    pc.plays.borrow_mut().sign_in_kept = true;
    std::fs::write(pc.folder.join("settings.json"), "{").unwrap();
    let set = set_starts_with_windows(&pc.outside(), &pc.home(), true);
    assert!(matches!(set, Err(NotSet::File(_))), "{set:?}");
    assert_eq!(pc.plays.borrow().sign_in, SignIn::Off);
}

/// The settings can be read and not be written: another program holds the file.
#[test]
fn an_entry_without_the_setting_is_taken_back() {
    let pc = Pc::new();
    set(&pc.home(), "start", json!("ask"));
    let file = pc.folder.join("settings.json");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&file)
        .unwrap();
    let set = set_starts_with_windows(&pc.outside(), &pc.home(), true);
    drop(held);
    assert!(matches!(set, Err(NotSet::File(_))), "{set:?}");
    assert_eq!(pc.plays.borrow().sign_in, SignIn::Off);
}

// ---- Setup, the overview and the status ----

#[test]
fn setup_does_what_setup_does() {
    let steps = [
        SetupStep::Install,
        SetupStep::Uninstall,
        SetupStep::RawOn,
        SetupStep::RawOff,
    ];
    let pc = Pc::new();
    // It is no business of the gate: the person may not have agreed yet.
    pc.answer_notice(json!(null));
    for (ended, status) in [(0, 0), (1, 1), (17, 17), (0xC000_0005, 1)] {
        pc.plays.borrow_mut().setup = Setup::Ended(ended);
        for step in steps {
            let command = Command::Setup(step);
            assert_eq!(commands::status(command, &pc.outside(), &pc.home()), status);
        }
    }
    assert_eq!(pc.plays.borrow().steps, steps.repeat(4));
    assert!(pc.said.borrow().is_empty());
    // One that replaces this program's own file is not waited for.
    pc.plays.borrow_mut().setup = Setup::Opened;
    assert!(pc.command(Command::Setup(SetupStep::Install)));
    let text = "Setup opens in a window of its own.";
    assert_eq!(pc.said.take(), [text]);
    pc.plays.borrow_mut().setup = Setup::NotThere;
    assert!(!pc.command(Command::Setup(SetupStep::Install)));
    let text = "CCOmem is not installed on this PC. Get ccomem-setup.exe from where you got \
                this program, and start it from a new, empty folder.";
    assert_eq!(*pc.said.borrow(), [text]);
}

/// A Home Assistant that takes the test message of `ccomem ha setup`.
struct Takes;

impl ccomem_ports::Web for Takes {
    fn post_json(&self, _: &str, _: &[u8], _: u32) -> Result<(u16, Vec<u8>), WebFailure> {
        let taken = br#"{"ok": true, "integration": "cco", "format": 1}"#;
        Ok((200, taken.to_vec()))
    }
}

#[test]
fn home_assistant_alone_gives_it_work() {
    for (chosen, runs, starts, told) in [
        (json!(null), false, 0, 1),
        (json!("ask"), false, 0, 1),
        // As after a link, CCOmem does not wait for the next start of Windows.
        (json!("windows"), false, 1, 0),
        // An app that runs sees it by itself.
        (json!("windows"), true, 0, 0),
    ] {
        let pc = Pc::new();
        pc.without_link();
        set(&pc.home(), "start", chosen);
        let _held = runs.then(|| hold_as_app(&pc.home()));
        let typed = ["http://127.0.0.1:8123", "made-up-made-up-made-up-"];
        pc.typed.borrow_mut().extend(typed);
        let mut outside = pc.outside();
        outside.ha_web = &Takes;
        assert!(commands::run(Command::HaSetup, &outside, &pc.home()));
        assert_eq!(pc.plays.borrow().app_starts, starts);
        assert_eq!(pc.said(IN_BACKGROUND), starts);
        assert_eq!(pc.said("To begin sending: ccomem start"), told);
    }
    // One that was not set up gives nothing to do.
    let pc = Pc::new();
    set(&pc.home(), "start", json!("windows"));
    assert!(!pc.command(Command::HaSetup));
    assert_eq!(pc.plays.borrow().app_starts, 0);
    assert_eq!(pc.said("To begin sending"), 0);
}

#[test]
fn an_app_knows_who_ended_it() {
    let pc = Pc::new();
    let home = pc.home();
    let stop = CtrlCOrCommand::new(&home);
    assert_eq!((stop.asked(), stop.by_command()), (false, false));
    let asks = home.ask_end().unwrap();
    assert!(asks.is_some());
    assert_eq!((stop.asked(), stop.by_command()), (true, true));
    drop(asks);
    assert_eq!((stop.asked(), stop.by_command()), (false, false));
}

#[test]
fn the_overview_starts_nothing() {
    let pc = Pc::new();
    pc.has.borrow_mut().error = Some(AWAY);
    pc.plays.borrow_mut().service = ServiceState::Stopped;
    pc.attended.set(true);
    assert!(pc.command(Command::Overview));
    let plays = pc.plays.borrow();
    assert_eq!((plays.service_starts, plays.asked), (0, 0));
    assert_eq!(pc.has.borrow().connects, 1);
    let said = pc.said.borrow().join("\n");
    assert!(said.contains("The reader starts when you ask."), "{said}");
    assert!(said.contains("sent: 1, never sent: 0, waiting for your answer: not known"));
    assert!(said.ends_with("Next: ccomem start"), "{said}");
}

#[test]
fn status_shows_what_the_overview_shows() {
    let pc = Pc::new();
    pc.set_up_ha();
    pc.at(60, |pc| {
        assert!(pc.command(Command::Status));
        assert_eq!(pc.said("Running: yes."), 1);
    });
    assert!(pc.run(100));
    pc.said.borrow_mut().clear();
    assert!(pc.command(Command::Status));
    for text in [
        "Installed: yes. The reader has no service: Windows asks each time.",
        "Running: no.",
        "Home Assistant: on. Last message: just now, it took the message.",
        "Characters: sent: 1, never sent: 0, waiting for your answer: 0.",
    ] {
        assert_eq!(pc.said(text), 1, "{text}");
    }
}

#[test]
fn status_says_until_when_nothing_is_sent() {
    let pc = Pc::new();
    pc.door().standing["interval"] = json!(3600);
    assert!(pc.run(10));
    assert!(pc.command(Command::Status));
    assert_eq!(pc.said("The site asked to wait."), 0);
    let pc = Pc::new();
    pc.door().standing["interval"] = json!(86_400);
    assert!(pc.run(10));
    assert!(pc.command(Command::Status));
    // The batch went at 06:53 on the last day of 2026.
    let text = "The site asked to wait. Nothing is sent before 2027-01-01 06:53 UTC.";
    assert_eq!(pc.said(text), 1, "{:?}", pc.said.borrow());
}
