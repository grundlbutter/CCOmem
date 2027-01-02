//! The gate: before the person agreed to the notice, no pipe is opened and
//! no request is sent, whatever the program was started with. Everything
//! around the program is a stand-in here that counts how often it is used.

mod common;

use ccomem_app::address::{site_address, upload_address, Address, Page, Site};
use ccomem_app::commands::{parse, run, Command};
use ccomem_app::gate::{agreed, is_open, READ_FIRST};
use ccomem_app::outside::{
    Browser, Clock, Console, Heard, KeyStore, Outside, PcKey, Stop, Window, WindowsRandom,
};
use ccomem_app::proto::b64u_encode;
use ccomem_app::reader::{Reader, ReaderError, Readers};
use ccomem_app::run::{run_held, Over};
use ccomem_app::send::End;
use ccomem_app::state::{App, Home, Link};
use ccomem_app::web::{Web, WebError};
use ccomem_notice::{Answer, Notice};
use ccomem_ports::{Store, WebFailure};
use ccomem_win_user::{sha256, Error, PipeError};
use common::{agreed_to, random_text, set, NoPrograms, NOW};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const SITE: &str = "https://example.com";

/// Every command of the program that needs the notice, and every other one.
const GATED: [&[&str]; 8] = [
    &["run"],
    &["start"],
    &["link"],
    &["link", "--site", SITE],
    &["characters"],
    &["preview"],
    &["ha", "setup"],
    &["ha", "test"],
];
const OPEN: [&[&str]; 13] = [
    &[],
    &["version"],
    &["help"],
    &["status"],
    &["consent"],
    &["ha", "off"],
    &["stop"],
    &["sent"],
    &["sent", "1"],
    &["install"],
    &["uninstall"],
    &["raw", "on"],
    &["unlink"],
];

const YES: Answer = Answer {
    agreed: true,
    share: false,
};

struct Pc {
    folder: PathBuf,
    attended: bool,
    /// What the person answers in the window. `None`: no window can be shown.
    answers: RefCell<VecDeque<Option<Answer>>>,
    /// Each notice that was shown: its site's name is in it, whether the box
    /// was ticked, and whether the person had agreed before.
    shown: RefCell<Vec<(String, bool, bool)>>,
    typed: RefCell<VecDeque<&'static str>>,
    said: RefCell<Vec<String>>,
    running: Cell<Duration>,
    connects: Cell<usize>,
    requests: Cell<usize>,
    messages: Messages,
}

/// How many messages Home Assistant got.
#[derive(Default)]
struct Messages(AtomicUsize);

impl Pc {
    fn new(attended: bool, answers: &[Option<Answer>]) -> Pc {
        Pc {
            folder: std::env::temp_dir().join(format!("ccomem-test-{}", random_text())),
            attended,
            answers: RefCell::new(answers.iter().copied().collect()),
            shown: RefCell::default(),
            typed: RefCell::default(),
            said: RefCell::default(),
            running: Cell::default(),
            connects: Cell::default(),
            requests: Cell::default(),
            messages: Messages::default(),
        }
    }

    /// A PC that is linked with the site of this test and has a Home
    /// Assistant set up.
    fn linked(attended: bool, answers: &[Option<Answer>]) -> Pc {
        let pc = Pc::new(attended, answers);
        let link = Link {
            upload: upload_address(SITE, &site()).unwrap(),
            site: site(),
            site_name: String::from("Example"),
            key_name: String::from("ccomem-device-01234567"),
            key_id: b64u_encode(&sha256(&FakeKey.public()).unwrap()),
            account: String::from("alpha"),
            number: 7,
            resend: String::from("r-1"),
            skip: vec![],
            allowed: vec![1_000_001],
            refused: vec![],
            sightings: false,
            linked_at: None,
            send_new: false,
            met: Vec::new(),
            met_all: true,
            other: Default::default(),
        };
        pc.home().save_link(&link).unwrap();
        pc
    }

    fn home(&self) -> Home {
        Home::new(self.folder.clone())
    }

    fn command(&self, words: &[&str]) -> bool {
        self.does(parse(words).unwrap())
    }

    fn does(&self, command: Command) -> bool {
        self.with_outside(|outside| run(command, outside, &self.home()))
    }

    fn with_outside<T>(&self, work: impl FnOnce(&Outside) -> T) -> T {
        work(&Outside {
            web: self,
            ha_web: &self.messages,
            programs: &NoPrograms(self.attended),
            clock: self,
            console: self,
            keys: self,
            browser: self,
            random: &WindowsRandom,
            readers: self,
            window: self,
            stop: self,
        })
    }

    /// Pipe connections, requests to a site and messages to Home Assistant.
    fn used(&self) -> (usize, usize, usize) {
        (
            self.connects.get(),
            self.requests.get(),
            self.messages.0.load(Ordering::SeqCst),
        )
    }

    fn said(&self) -> Vec<String> {
        self.said.borrow().clone()
    }

    fn settings(&self) -> Value {
        let text = std::fs::read(self.folder.join("settings.json")).unwrap();
        serde_json::from_slice(&text).unwrap()
    }
}

impl Drop for Pc {
    fn drop(&mut self) {
        let _may_not_be_there = std::fs::remove_dir_all(&self.folder);
    }
}

fn site() -> Site {
    site_address(SITE).unwrap()
}

struct FakeKey;

impl PcKey for FakeKey {
    fn public(&self) -> [u8; 65] {
        [4; 65]
    }

    fn sign(&self, _: &[u8; 32]) -> Result<[u8; 64], Error> {
        Ok([7; 64])
    }
}

impl KeyStore for Pc {
    fn create(&self, _: &str) -> Result<Box<dyn PcKey>, Error> {
        Ok(Box::new(FakeKey))
    }

    fn open(&self, _: &str) -> Result<Option<Box<dyn PcKey>>, Error> {
        Ok(Some(Box::new(FakeKey)))
    }

    fn delete(&self, _: &str) -> Result<bool, Error> {
        Ok(true)
    }
}

impl Web for Pc {
    fn send(
        &self,
        _: &str,
        _: &Address,
        _: &[(&str, &str)],
        _: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        self.requests.set(self.requests.get() + 1);
        Err(WebError::NotSent)
    }
}

impl ccomem_ports::Web for Messages {
    fn post_json(&self, _: &str, _: &[u8], _: u32) -> Result<(u16, Vec<u8>), WebFailure> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let taken = br#"{"ok": true, "integration": "cco", "format": 1}"#;
        Ok((200, taken.to_vec()))
    }
}

impl Readers for Pc {
    fn connect(&self) -> Result<Box<dyn Reader>, ReaderError> {
        self.connects.set(self.connects.get() + 1);
        Err(ReaderError::Pipe(PipeError::Away))
    }
}

impl Browser for Pc {
    fn open(&self, _: &Page) -> Result<(), Error> {
        panic!("no site answers here, so no page is opened");
    }
}

impl Clock for Pc {
    fn unix_ms(&self) -> u64 {
        NOW * 1000 + self.running.get().as_millis() as u64
    }

    fn running(&self) -> Duration {
        self.running.get()
    }

    fn wait(&self, time: Duration) {
        self.running.set(self.running.get() + time);
    }
}

/// The person presses Ctrl+C after a minute.
impl Stop for Pc {
    fn asked(&self) -> bool {
        self.running.get() >= Duration::from_secs(60)
    }
}

impl Window for Pc {
    fn show(&self, notice: &Notice, share_now: bool, again: bool) -> Option<Answer> {
        let answer = self.answers.borrow_mut().pop_front();
        let answer = answer.expect("a notice was shown that the test has no answer for")?;
        let text = notice.sends.clone();
        self.shown.borrow_mut().push((text, share_now, again));
        Some(answer)
    }
}

impl Console for Pc {
    fn say(&self, text: &str) {
        self.said.borrow_mut().push(text.to_owned());
    }

    fn show(&self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes).into_owned();
        self.said.borrow_mut().push(text);
    }

    fn hear(&self, most: Duration) -> Heard {
        self.wait(most);
        match self.typed.borrow_mut().pop_front() {
            Some(line) => Heard::Line(line.to_owned()),
            None => Heard::Closed,
        }
    }

    fn hear_secret(&self, most: Duration) -> Heard {
        self.hear(most)
    }

    fn attended(&self) -> bool {
        self.attended
    }
}

// ---- Every command at the closed gate ----

#[test]
fn a_closed_gate_ends_the_command() {
    for words in GATED {
        for pc in [Pc::new(false, &[]), Pc::linked(false, &[])] {
            assert!(!pc.command(words), "{words:?}");
            assert_eq!(pc.said(), [READ_FIRST], "{words:?}");
            assert_eq!(pc.used(), (0, 0, 0), "{words:?}");
            assert_eq!(pc.running.get(), Duration::ZERO);
        }
    }
}

/// The loop of the program that stays asks nobody and says nothing.
#[test]
fn without_a_window_nobody_is_asked() {
    for pc in [Pc::new(true, &[]), Pc::linked(true, &[])] {
        let home = pc.home();
        let held = home.hold(App::Background).unwrap().unwrap();
        let tell = |_| panic!("there is nothing to tell");
        let over = pc.with_outside(|outside| run_held(outside, &home, &held, &tell));
        assert_eq!(over, Over::Ended(End::NotAgreed));
        assert_eq!((pc.said().len(), pc.used()), (0, (0, 0, 0)));
    }
}

#[test]
fn a_person_sees_the_notice_first() {
    for words in GATED {
        for pc in [
            Pc::new(true, &[Some(Answer::CANCELLED)]),
            Pc::linked(true, &[Some(Answer::CANCELLED)]),
        ] {
            assert!(!pc.command(words), "{words:?}");
            assert_eq!(pc.shown.borrow().len(), 1);
            let said = pc.said();
            assert_eq!(said, ["Nothing was linked and nothing is sent."]);
            assert_eq!(pc.used(), (0, 0, 0), "{words:?}");
            assert!(!pc.folder.join("settings.json").exists());
        }
    }
}

#[test]
fn after_a_yes_the_command_goes_on() {
    // Where each command gets to: the reader, the site or Home Assistant.
    let key = ["http://127.0.0.1:8123", "made-up-secret-key"];
    for (words, on, used) in [
        (&["run"][..], true, (1, 0, 0)),
        (&["link", "--site", SITE], false, (0, 1, 0)),
        (&["characters"], true, (1, 0, 0)),
        (&["preview"], true, (1, 0, 0)),
        (&["ha", "setup"], false, (0, 0, 1)),
    ] {
        let pc = match on {
            true => Pc::linked(true, &[Some(YES)]),
            false => Pc::new(true, &[Some(YES)]),
        };
        pc.typed.borrow_mut().extend(key);
        pc.command(words);
        assert_eq!(pc.shown.borrow().len(), 1, "{words:?}");
        assert_eq!(pc.used(), used, "{words:?}: {:?}", pc.said());
        // The next time nothing is asked.
        pc.running.set(Duration::ZERO);
        pc.typed.borrow_mut().extend(key);
        pc.command(words);
        assert_eq!(pc.shown.borrow().len(), 1);
        assert!(pc.used() > used);
    }
}

#[test]
fn the_other_commands_reach_nothing() {
    for words in OPEN {
        for attended in [true, false] {
            let answers = match words {
                ["consent"] => vec![Some(Answer::CANCELLED)],
                _ => vec![],
            };
            let pc = Pc::linked(attended, &answers);
            pc.command(words);
            assert_eq!(pc.used(), (0, 0, 0), "{words:?}");
            let said = pc.said();
            assert!(!said.is_empty() && !said.contains(&READ_FIRST.to_owned()));
        }
    }
    let pc = Pc::linked(false, &[]);
    assert!(pc.command(&["status"]));
    let said = pc.said().join("\n");
    assert!(said.contains("Notice: not agreed yet. Read it: ccomem consent"));
    assert!(said.contains("Reader: it is not asked before you agreed to the notice."));
    // Unlinking is whole on this PC, and says that the site was not told.
    assert!(pc.command(&["unlink"]));
    assert_eq!(pc.home().link(), Ok(None));
    assert!(pc.said().join("\n").contains("The site could not be told."));
    assert_eq!(pc.used(), (0, 0, 0));
}

#[test]
fn past_the_gate_unlinking_tells_the_site() {
    let pc = Pc::linked(false, &[]);
    set(&pc.home(), "consent", agreed_to("example.com"));
    assert!(pc.command(&["unlink"]));
    assert_eq!(pc.used(), (0, 1, 0));
}

// ---- What counts as a yes ----

#[test]
fn only_a_yes_for_this_site_opens_the_gate() {
    let pc = Pc::linked(false, &[]);
    let home = pc.home();
    let good = agreed_to("example.com");
    let but = |key: &str, value: Value| {
        let mut answer = good.clone();
        answer[key] = value;
        answer
    };
    for (answer, opens) in [
        (good.clone(), true),
        (but("site", json!("EXAMPLE.com")), true),
        (but("agreed", json!(false)), false),
        (but("agreed", json!("true")), false),
        (but("version", json!(0)), false),
        (but("site", json!(null)), false),
        (but("site", json!("other.example.com")), false),
        (but("site", json!("cco.ccoverwatch.com")), false),
        (json!({"agreed": true, "site": "example.com"}), false),
        (json!(true), false),
        (json!(null), false),
    ] {
        set(&home, "consent", answer.clone());
        let store = home.store().unwrap();
        assert_eq!(agreed(&store, &site()), opens, "{answer}");
        assert_eq!(is_open(&home), opens, "{answer}");
    }
    // A file that cannot be read says nothing, and is no yes.
    set(&home, "consent", good);
    std::fs::write(pc.folder.join("link.json"), "{").unwrap();
    assert!(!is_open(&home));
}

#[test]
fn a_yes_for_another_site_does_not_count() {
    let pc = Pc::new(true, &[Some(YES), Some(YES)]);
    assert!(pc.command(&["consent"]));
    pc.command(&["link", "--site", SITE]);
    let shown = pc.shown.borrow();
    assert!(shown[0].0.contains("cco.ccoverwatch.com only"));
    assert!(shown[1].0.contains("example.com only"));
    // To another site the person agrees for the first time.
    assert!(!shown[1].1 && !shown[1].2);
    assert_eq!(pc.used(), (0, 1, 0));
}

#[test]
fn a_no_for_another_site_changes_nothing() {
    let pc = Pc::new(true, &[Some(YES), Some(Answer::CANCELLED)]);
    assert!(pc.command(&["consent"]));
    let before = pc.settings();
    assert!(!pc.command(&["link", "--site", SITE]));
    assert_eq!(pc.shown.borrow().len(), 2);
    assert_eq!(pc.settings()["site"], before["site"]);
    let site = pc.home().site_in_use().unwrap();
    assert_eq!(site.host(), "cco.ccoverwatch.com");
    assert_eq!(pc.home().link(), Ok(None));
    assert_eq!(pc.used(), (0, 0, 0));
}

#[test]
fn a_linked_pc_keeps_its_answer() {
    let pc = Pc::linked(true, &[]);
    set(&pc.home(), "consent", agreed_to("example.com"));
    assert!(!pc.command(&["link", "--site", "https://cco.ccoverwatch.com"]));
    assert!(pc.said().join("\n").contains("This PC is linked already."));
    assert!(is_open(&pc.home()));
    assert_eq!(pc.used(), (0, 0, 0));
}

// ---- ccomem consent, and the settings file ----

#[test]
fn consent_keeps_the_box_as_it_was() {
    let shares = Answer {
        agreed: true,
        share: true,
    };
    let answers = [
        Some(Answer::CANCELLED),
        Some(shares),
        Some(Answer::CANCELLED),
        Some(YES),
    ];
    let pc = Pc::linked(true, &answers);
    assert!(!pc.command(&["consent"]));
    assert!(pc.said()[0].starts_with("Nothing was stored: you did not agree"));

    assert!(pc.command(&["consent"]));
    let kept = pc.settings();
    let mut expected = agreed_to("example.com");
    expected["share"] = json!(true);
    assert_eq!(kept, json!({"consent": expected}));
    // The link only shows the choice.
    assert!(pc.home().link().unwrap().unwrap().sightings);

    assert!(pc.command(&["consent"]));
    assert_eq!(pc.settings(), kept);
    let said = pc.said();
    assert!(said[1].ends_with("other players: yes."), "{said:?}");
    assert!(said[2].contains("your earlier answer for example.com stands"));

    assert!(pc.command(&["consent"]));
    assert_eq!(pc.settings()["consent"]["share"], json!(false));
    assert!(!pc.home().link().unwrap().unwrap().sightings);
    let boxes: Vec<(bool, bool)> = pc.shown.borrow().iter().map(|one| (one.1, one.2)).collect();
    assert_eq!(
        boxes,
        [(false, false), (false, false), (true, true), (true, true)]
    );
    assert_eq!((pc.used(), pc.said().len()), ((0, 0, 0), 4));
}

#[test]
fn the_console_shows_the_notice_too() {
    let pc = Pc::new(true, &[None, None]);
    pc.typed.borrow_mut().extend(["", "agree"]);
    assert!(pc.command(&["consent"]));
    assert!(pc.said().join("\n").contains("YOUR DATA STAYS YOURS"));
    assert_eq!(pc.settings()["consent"]["agreed"], json!(true));
    // Enter alone agrees to nothing.
    let pc = Pc::new(true, &[None]);
    pc.typed.borrow_mut().extend(["", ""]);
    assert!(!pc.command(&["run"]));
    assert_eq!(
        pc.said().last().unwrap(),
        "Nothing was linked and nothing is sent."
    );
    assert!(!pc.folder.join("settings.json").exists());
}

#[test]
fn every_key_outlives_every_writer() {
    let pc = Pc::new(true, &[Some(YES)]);
    let home = pc.home();
    set(&home, "start", json!("windows"));
    set(
        &home,
        "ha",
        json!({"address": "http://127.0.0.1:1", "on": true, "more": 5}),
    );
    home.save_site(&site()).unwrap();
    assert!(pc.command(&["consent"]));
    set(&home, "label", json!("Other PC"));
    let expected = json!({
        "start": "windows",
        "ha": {"address": "http://127.0.0.1:1", "on": true, "more": 5},
        "site": SITE,
        "consent": agreed_to("example.com"),
        "label": "Other PC",
    });
    assert_eq!(pc.settings(), expected);
    let settings = home.settings().unwrap();
    assert_eq!((settings.label(), settings.site()), ("Other PC", &site()));
}

#[test]
fn damaged_settings_are_never_replaced() {
    let others = [&["consent"][..], &["status"], &["ha", "off"]];
    for words in GATED.iter().chain(&others) {
        let pc = Pc::new(true, &[]);
        std::fs::create_dir_all(&pc.folder).unwrap();
        let file = pc.folder.join("settings.json");
        std::fs::write(&file, "{\"consent\": ").unwrap();
        assert!(!pc.command(words), "{words:?}");
        let said = pc.said().join("\n");
        assert!(
            said.contains("settings.json is broken"),
            "{words:?}: {said}"
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"{\"consent\": ");
        assert_eq!(pc.used(), (0, 0, 0));
    }
}

// ---- Home Assistant ----

#[test]
fn home_assistant_is_set_up_and_forgotten() {
    let pc = Pc::new(true, &[Some(YES)]);
    let secret = "made-up-secret-key";
    pc.typed
        .borrow_mut()
        .extend(["http://127.0.0.1:8123", secret]);
    assert!(pc.command(&["ha", "setup"]));
    let expected = json!({"address": "http://127.0.0.1:8123", "on": true});
    assert_eq!(pc.settings()["ha"], expected);
    assert!(pc.folder.join("ha.bin").exists());
    assert!(pc.command(&["ha", "test"]));
    assert_eq!(pc.used(), (0, 0, 2));
    assert!(pc.command(&["ha", "off"]));
    assert!(!pc.folder.join("ha.bin").exists());
    assert_eq!(pc.home().store().unwrap().get("ha"), None);
    assert!(!pc.command(&["ha", "test"]));
    assert_eq!(pc.used(), (0, 0, 2));
    assert!(!pc.said().join("\n").contains(secret));
}

#[test]
fn damaged_settings_do_not_keep_the_key() {
    let pc = Pc::new(true, &[]);
    std::fs::create_dir_all(&pc.folder).unwrap();
    std::fs::write(pc.folder.join("settings.json"), "{").unwrap();
    std::fs::write(pc.folder.join("ha.bin"), "made up").unwrap();
    assert!(!pc.command(&["ha", "off"]));
    assert!(!pc.folder.join("ha.bin").exists());
}
