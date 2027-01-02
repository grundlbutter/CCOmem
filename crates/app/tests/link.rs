//! Linking and unlinking from end to end. The test plays everything around
//! the program: a site with its upload door on 127.0.0.1, which checks each
//! request as PROTOCOL 4 says, the person at the console, and their browser.
//! The requests, the listener, the files and the keys are real.

mod common;

use ccomem_app::address::{site_address, Address, Page, Site};
use ccomem_app::commands::{self, Command};
use ccomem_app::gate::Shut;
use ccomem_app::kept::Last;
use ccomem_app::link::{link, link_with, unlink, unlink_held, NotLinked, Person};
use ccomem_app::outside::{
    Browser, Clock, Console, CtrlC, Heard, KeyStore, Outside, PcKey, Stop, WindowsKeys,
    WindowsRandom,
};
use ccomem_app::programs::{Programs, Setup};
use ccomem_app::proto::{check_code, check_text, Refusal};
use ccomem_app::reader::{Book, Character, GameClient, Info, Reader, ReaderError, Readers};
use ccomem_app::state::{App, Home, Trouble};
use ccomem_app::web::{Step, Web, WebError, WinHttp};
use ccomem_ports::Store;
use ccomem_win_user::{sha256, Error, ServiceState, SetupStep};
use common::{agreed_to, random_text, set, Door, NoHa, NoPrograms, NoWindow, Server, CODE, NOW};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const QUESTION: &str = "Start? (yes/no)";

/// The file that keeps the name of a key while its link is being made.
const NEW_KEY: &str = "new-key.json";

// ---- The PC: its clock, its key store, the person and their browser ----

/// What the browser does when the program opens the page of the link.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Plays {
    /// The person approves, and the browser goes to the listener.
    HandOver,
    /// The person approves, and the browser does not reach the listener.
    ApproveOnly,
    /// Nothing happens on the page.
    Nothing,
    /// No browser opens for the first page. The person opens the address
    /// the program shows.
    NoBrowser,
}

/// The PC with the person in front of it. The clock runs only when the
/// program waits, so minutes take no time.
struct Pc {
    server: Option<Server>,
    door: Arc<Mutex<Door>>,
    folder: PathBuf,
    running: Cell<Duration>,
    plays: Plays,
    /// Whether the browser is signed in to the account that approved.
    signed_in: bool,
    said: RefCell<Vec<String>>,
    typed: RefCell<VecDeque<String>>,
    /// What the person types when the program says something with this text in it.
    replies: Vec<(&'static str, &'static str)>,
    /// The addresses that the browser was opened at.
    opened: RefCell<Vec<String>>,
    /// The browser at the listener. It gives back what the listener answered.
    browser: RefCell<Option<JoinHandle<String>>>,
    /// What the listener answered to the browser.
    landed: RefCell<String>,
    keys: RefCell<Vec<String>>,
    /// What happens once when the program says something with this text in it.
    meanwhile: RefCell<Option<(&'static str, Happens)>>,
}

type Happens = fn(&Pc);

impl Pc {
    fn new(plays: Plays, replies: &[(&'static str, &'static str)]) -> Pc {
        let folder = std::env::temp_dir().join(format!("ccomem-test-{}", random_text()));
        let server = Server::start(folder.join("link.json"));
        Pc {
            door: Arc::clone(&server.door),
            server: Some(server),
            folder,
            running: Cell::new(Duration::ZERO),
            plays,
            signed_in: true,
            said: RefCell::default(),
            typed: RefCell::default(),
            replies: replies.to_vec(),
            opened: RefCell::default(),
            browser: RefCell::default(),
            landed: RefCell::default(),
            keys: RefCell::default(),
            meanwhile: RefCell::default(),
        }
    }

    fn home(&self) -> Home {
        Home::new(self.folder.clone())
    }

    fn site(&self) -> Site {
        let port = self.door.lock().unwrap().port;
        site_address(&format!("http://127.0.0.1:{port}")).unwrap()
    }

    fn outside(&self) -> Outside<'_> {
        Outside {
            web: &WinHttp,
            ha_web: &NoHa,
            programs: &NoPrograms(false),
            clock: self,
            console: self,
            keys: self,
            browser: self,
            random: &WindowsRandom,
            readers: &Shut,
            window: &NoWindow,
            stop: &CtrlC,
        }
    }

    /// The person agreed to the notice for the site of this test.
    fn agree(&self) {
        set(&self.home(), "consent", agreed_to(self.site().host()));
    }

    fn link(&self) -> Result<(), NotLinked> {
        let done = link(&self.outside(), &self.home(), &self.site(), "My PC");
        self.browser_is_done();
        done
    }

    /// Waits until the browser has its answer from the listener.
    fn browser_is_done(&self) {
        if let Some(browser) = self.browser.borrow_mut().take() {
            *self.landed.borrow_mut() = browser.join().unwrap();
        }
    }

    fn said(&self, text: &str) -> bool {
        self.said.borrow().iter().any(|said| said.contains(text))
    }

    /// The paths of the requests to the door. Nothing was wrong with any.
    fn paths(&self) -> Vec<String> {
        let door = self.door.lock().unwrap();
        assert_eq!(door.problems, [""; 0]);
        door.paths.clone()
    }

    /// Whether any key that the program made is still in the key store.
    fn has_key(&self) -> bool {
        let keys = self.keys.borrow();
        keys.iter()
            .any(|name| WindowsKeys.open(name).unwrap().is_some())
    }

    /// That nothing of an attempt is left on this PC.
    fn check_nothing_left(&self) {
        assert!(!self.has_key());
        assert_eq!(self.home().link(), Ok(None));
        assert!(!self.said("is linked"));
    }

    /// That no link, no key and no sign of a running app is left.
    fn check_nothing_left_of_the_app(&self) {
        assert!(!self.has_key());
        assert_eq!(self.home().link(), Ok(None));
        assert!(!self.home().end_asked());
        assert!(!self.folder.join("run.lock").exists());
    }

    /// The name that a key of the program has in the key store of the tests.
    fn test_name(name: &str) -> String {
        name.replace("ccomem-device-", "ccomem-test-")
    }

    /// The person approves on the page at this address, and the browser may
    /// go on to the listener with the code.
    fn approve(&self, address: &str, goes_on: bool) {
        let (site, values) = address.split_once("/link#").unwrap();
        assert_eq!(site, self.site().to_string());
        let values: Vec<(&str, &str)> = values
            .split('&')
            .map(|value| value.split_once('=').unwrap())
            .collect();
        let names: Vec<&str> = values.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["v", "key", "state", "port", "path", "name"]);
        let value = |at: usize| values[at].1.to_owned();
        assert_eq!((value(0).as_str(), value(5).as_str()), ("1", "My%20PC"));
        // The page works the check code out for itself.
        let check = sha256(check_text(&value(1), &value(2)).as_bytes()).unwrap();
        assert!(self.said(&format!("Check code: {}", check_code(&check))));
        self.door.lock().unwrap().approved = Some(value(1));
        if !goes_on {
            return;
        }
        let (state, port, path) = (value(2), value(3), value(4));
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        let limit = Some(Duration::from_secs(30));
        stream.set_read_timeout(limit).unwrap();
        let request = format!(
            "GET /cb/{path}?code={CODE}&state={state} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
             Sec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).unwrap();
        let (door, signed_in) = (Arc::clone(&self.door), self.signed_in);
        let browser = std::thread::spawn(move || {
            let mut answer = Vec::new();
            if stream.read_to_end(&mut answer).is_err() {
                // The program stopped listening at that moment: the person gave the link up.
                return String::new();
            }
            let answer = String::from_utf8(answer).unwrap();
            let to = answer
                .split("\r\n")
                .find_map(|line| line.strip_prefix("Location: "));
            if let Some(to) = to {
                door.lock().unwrap().way_back(to, signed_in);
            }
            answer
        });
        *self.browser.borrow_mut() = Some(browser);
    }
}

impl Drop for Pc {
    fn drop(&mut self) {
        self.server.take();
        for name in self.keys.borrow().iter() {
            let _may_be_gone = WindowsKeys.delete(name);
        }
        let _may_not_be_there = std::fs::remove_dir_all(&self.folder);
        let _may_not_be_a_folder = std::fs::remove_file(&self.folder);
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
        // The other threads of the test need a moment of real time, and more of it while a
        // browser waits for the listener: a slow PC must not take that for silence.
        let real = if self.browser.borrow().is_some() {
            10
        } else {
            1
        };
        std::thread::sleep(Duration::from_millis(real));
    }
}

impl Console for Pc {
    fn say(&self, text: &str) {
        self.said.borrow_mut().push(text.to_owned());
        if text.contains(QUESTION) {
            self.browser_is_done();
        }
        if self.plays == Plays::NoBrowser && text.contains("/link#") {
            self.approve(text, true);
        }
        let due = self
            .meanwhile
            .borrow_mut()
            .take_if(|(trigger, _)| text.contains(*trigger));
        if let Some((_, happens)) = due {
            happens(self);
        }
        for (trigger, reply) in &self.replies {
            if text.contains(trigger) {
                self.typed.borrow_mut().push_back((*reply).to_owned());
            }
        }
    }

    fn show(&self, _bytes: &[u8]) {
        panic!("linking shows no batch");
    }

    fn hear(&self, most: Duration) -> Heard {
        if let Some(line) = self.typed.borrow_mut().pop_front() {
            return Heard::Line(line);
        }
        self.wait(most);
        Heard::Nothing
    }

    fn hear_secret(&self, _most: Duration) -> Heard {
        panic!("no secret is asked for here");
    }

    fn attended(&self) -> bool {
        false
    }
}

impl Browser for Pc {
    fn open(&self, page: &Page) -> Result<(), Error> {
        let address = page.address().to_owned();
        self.opened.borrow_mut().push(address.clone());
        if address.contains("/link/back#") {
            self.door.lock().unwrap().way_back(&address, self.signed_in);
            return Ok(());
        }
        match self.plays {
            Plays::HandOver => self.approve(&address, true),
            Plays::ApproveOnly => self.approve(&address, false),
            Plays::Nothing => {}
            Plays::NoBrowser => return Err(Error::Input { call: "open" }),
        }
        Ok(())
    }
}

impl KeyStore for Pc {
    fn create(&self, name: &str) -> Result<Box<dyn PcKey>, Error> {
        assert_eq!(name.len(), "ccomem-device-".len() + 8);
        let name = Pc::test_name(name);
        self.keys.borrow_mut().push(name.clone());
        WindowsKeys.create(&name)
    }

    fn open(&self, name: &str) -> Result<Option<Box<dyn PcKey>>, Error> {
        WindowsKeys.open(&Pc::test_name(name))
    }

    fn delete(&self, name: &str) -> Result<bool, Error> {
        WindowsKeys.delete(&Pc::test_name(name))
    }
}

// ---- The tests ----

const LINK_THEN_YES: [&str; 2] = ["/v1/link", "/v1/link/confirm"];

#[test]
fn a_pc_is_linked_and_unlinked() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    assert_eq!(pc.link(), Ok(()));
    assert_eq!(pc.paths(), LINK_THEN_YES);
    let site = pc.site().to_string();
    assert!(pc.said(&format!("Site: Example ({site})")));
    assert!(pc.said(&format!("goes to: {site}")));
    let question = "This PC will send your characters to the account alpha at Example. \
                    Start? (yes/no)";
    assert!(pc.said.borrow().iter().any(|said| said == question));
    assert_eq!(pc.said.borrow().last().unwrap(), "This PC is linked.");
    // The browser was opened once, was sent on by the listener, and neither
    // its address nor the way back was shown.
    assert_eq!(pc.opened.borrow().len(), 1);
    assert!(pc.landed.borrow().starts_with("HTTP/1.1 302 "));
    assert!(!pc.said("/link#") && !pc.said("back=") && !pc.said("paste"));

    let kept = pc.home().link().unwrap().unwrap();
    assert_eq!(
        (kept.site.to_string(), kept.upload.to_string()),
        (site.clone(), site)
    );
    assert_eq!(
        (kept.account.as_str(), kept.site_name.as_str()),
        ("alpha", "Example")
    );
    // The moment is kept, and each character is asked about.
    assert_eq!(kept.linked_at.map(|time| time >= NOW), Some(true));
    assert!(!kept.send_new);
    // The door's answer named a character to skip, but was sent none.
    assert_eq!(kept.resend, "r-1");
    assert_eq!(kept.skip, [0u64; 0]);
    assert_eq!(
        Some(&kept.key_id),
        pc.door.lock().unwrap().approved.as_ref()
    );
    assert_eq!(Pc::test_name(&kept.key_name), pc.keys.borrow()[0]);
    assert!(kept.number >= pc.door.lock().unwrap().last_numbers[&kept.key_id]);
    assert!(pc.has_key());

    // A second link is refused before anything is asked or made.
    assert_eq!(pc.link(), Err(NotLinked::Already));
    assert!(pc.said("Unlink it first"));
    assert_eq!((pc.keys.borrow().len(), pc.paths().len()), (1, 2));

    std::fs::create_dir(pc.home().sent()).unwrap();
    std::fs::write(pc.home().sent().join("1.json"), "{}").unwrap();
    assert!(unlink(&pc.outside(), &pc.home()));
    assert_eq!(pc.paths()[2..], ["/v1/unlink"]);
    assert!(pc.said("The site has forgotten this PC."));
    assert!(pc.said("What was sent stays in the account alpha at Example until you delete it"));
    assert!(!pc.has_key() && !pc.home().sent().exists());
    assert_eq!(pc.home().link(), Ok(None));
    assert!(unlink(&pc.outside(), &pc.home()));
    assert!(pc.said("This PC is not linked."));
}

#[test]
fn unlinking_works_while_the_door_is_down() {
    let mut pc = Pc::new(Plays::HandOver, &[(QUESTION, "y")]);
    assert_eq!(pc.link(), Ok(()));
    std::fs::create_dir(pc.home().sent()).unwrap();
    std::fs::write(pc.home().sent().join("1.json"), "{}").unwrap();
    pc.server.take();
    assert!(unlink(&pc.outside(), &pc.home()));
    assert!(pc.said("The site could not be told."));
    assert!(!pc.has_key() && !pc.home().sent().exists());
    assert_eq!(pc.home().link(), Ok(None));
}

#[test]
fn unlinking_works_whatever_the_door_says() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    assert_eq!(pc.link(), Ok(()));
    let odd = (
        "/v1/unlink",
        503,
        json!({"ok": false, "error": "try-later"}),
    );
    pc.door.lock().unwrap().instead.push_back(odd);
    assert!(unlink(&pc.outside(), &pc.home()));
    assert!(pc.said("The site could not be told."));
    assert!(!pc.has_key());
    assert_eq!(pc.home().link(), Ok(None));
}

#[test]
fn a_broken_link_file_stops_both_ways() {
    let pc = Pc::new(Plays::HandOver, &[]);
    std::fs::create_dir(&pc.folder).unwrap();
    std::fs::write(pc.folder.join("link.json"), "{").unwrap();
    assert!(matches!(pc.link(), Err(NotLinked::State(error)) if error.trouble == Trouble::Broken));
    assert!(!unlink(&pc.outside(), &pc.home()));
    assert!(pc.said("link.json is broken"));
    assert_eq!(std::fs::read(pc.folder.join("link.json")).unwrap(), b"{");
    assert!(pc.keys.borrow().is_empty() && pc.paths().is_empty());
}

#[test]
fn a_late_way_back_is_waited_for() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "YES ")]);
    for _ in 0..3 {
        let late = (
            "/v1/link/confirm",
            403,
            json!({"ok": false, "error": "not-seen"}),
        );
        pc.door.lock().unwrap().instead.push_back(late);
    }
    assert_eq!(pc.link(), Ok(()));
    let paths = pc.paths();
    assert_eq!(paths[0], "/v1/link");
    assert_eq!(paths[1..], ["/v1/link/confirm"; 4]);
    assert!(pc.running() >= Duration::from_secs(6));
}

#[test]
fn a_way_back_never_seen_undoes_the_link() {
    let mut pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    pc.signed_in = false;
    assert_eq!(pc.link(), Err(NotLinked::NotSeen));
    let paths = pc.paths();
    // Every 2 s for 2 minutes, the first one at once.
    let confirms = paths.iter().filter(|path| *path == "/v1/link/confirm");
    assert_eq!(confirms.count(), 61);
    assert_eq!(paths.last().unwrap(), "/v1/link/undo");
    assert_eq!(
        pc.said.borrow().last().unwrap(),
        "This PC was NOT linked: the browser did not come back signed in to the account that \
         approved it."
    );
    pc.check_nothing_left();
}

/// Another account was open in the browser that came back, and the site ended the attempt. It does
/// not say so, and no new request can help.
#[test]
fn an_attempt_that_the_site_ended_is_over() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    let over = json!({"ok": false, "error": "unknown-key"});
    let answer = ("/v1/link/confirm", 401, over);
    pc.door.lock().unwrap().instead.push_back(answer);
    assert_eq!(pc.link(), Err(NotLinked::EndedThere));
    let paths = ["/v1/link", "/v1/link/confirm", "/v1/link/undo"];
    assert_eq!(pc.paths(), paths);
    assert!(pc.said("This PC was NOT linked: the site ended this attempt. Most often the browser"));
    pc.check_nothing_left();
}

#[test]
fn a_no_undoes_the_link() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "maybe"), ("yes or no", "no")]);
    assert_eq!(pc.link(), Err(NotLinked::No));
    assert_eq!(pc.paths(), ["/v1/link", "/v1/link/undo"]);
    assert!(pc.said("This PC was NOT linked: you said no."));
    pc.check_nothing_left();
}

#[test]
fn no_answer_in_ten_minutes_is_a_no() {
    let pc = Pc::new(Plays::HandOver, &[]);
    assert_eq!(pc.link(), Err(NotLinked::NoAnswer));
    assert_eq!(pc.paths(), ["/v1/link", "/v1/link/undo"]);
    assert!(pc.running() >= Duration::from_secs(600));
    pc.check_nothing_left();
}

#[test]
fn a_yes_typed_too_early_does_not_count() {
    let pc = Pc::new(Plays::HandOver, &[("Check code", "yes")]);
    assert_eq!(pc.link(), Err(NotLinked::NoAnswer));
    pc.check_nothing_left();
}

#[test]
fn a_code_can_be_pasted_after_a_minute() {
    let replies = [
        ("paste the code", "0123"),
        ("That is not a code", " 0123-4567-89ab-cdef "),
        (QUESTION, "yes"),
    ];
    let pc = Pc::new(Plays::ApproveOnly, &replies);
    assert_eq!(pc.link(), Ok(()));
    assert!(pc.running() >= Duration::from_secs(60));
    assert_eq!(pc.paths(), LINK_THEN_YES);
    let opened = pc.opened.borrow();
    assert_eq!(opened.len(), 2);
    let start = format!("{}/link/back#v=1&key=", pc.site());
    assert!(opened[1].starts_with(&start));
    assert!(!pc.said("back="));
}

#[test]
fn without_a_browser_the_address_is_shown() {
    let pc = Pc::new(Plays::NoBrowser, &[(QUESTION, "yes")]);
    assert_eq!(pc.link(), Ok(()));
    assert!(pc.said("The browser could not be opened."));
    let first = pc.opened.borrow()[0].clone();
    assert!(pc.said.borrow().contains(&first));
    assert!(!pc.said("back="));
}

#[test]
fn no_approval_in_five_minutes_ends_it() {
    let pc = Pc::new(Plays::Nothing, &[]);
    assert_eq!(pc.link(), Err(NotLinked::NoCode));
    assert!(pc.paths().is_empty());
    assert!(pc.said("paste the code"));
    pc.check_nothing_left();
}

#[test]
fn a_code_that_is_refused_ends_the_attempt() {
    for (status, body) in [
        (
            400,
            json!({"ok": false, "error": "bad-request", "field": "code"}),
        ),
        (401, json!({"ok": false, "error": "unknown-key"})),
        (500, json!("no")),
        (
            200,
            json!({"ok": true, "state": "linked", "account": "alpha"}),
        ),
        (200, json!({"ok": true, "state": "waiting"})),
    ] {
        let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
        let refusal = ("/v1/link", status, body.clone());
        pc.door.lock().unwrap().instead.push_back(refusal);
        let why = pc.link().unwrap_err();
        let fits = matches!(why, NotLinked::Refused(_) | NotLinked::NotUnderstood);
        assert!(fits, "{body}: {why:?}");
        assert_eq!(pc.paths(), ["/v1/link"]);
        let landed = pc.landed.borrow().clone();
        assert!(landed.contains("Linking did not work. Look at the program."));
        assert!(!landed.contains("Location"));
        assert!(!pc.said(QUESTION));
        pc.check_nothing_left();
    }
}

#[test]
fn a_yes_that_is_refused_undoes_the_link() {
    for (status, body) in [
        (401, json!({"ok": false, "error": "unknown-key"})),
        (200, json!({"ok": true})),
        (302, json!("elsewhere")),
    ] {
        let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
        let refusal = ("/v1/link/confirm", status, body);
        pc.door.lock().unwrap().instead.push_back(refusal);
        assert!(pc.link().is_err());
        assert_eq!(
            pc.paths(),
            ["/v1/link", "/v1/link/confirm", "/v1/link/undo"]
        );
        pc.check_nothing_left();
    }
}

#[test]
fn a_link_that_cannot_be_kept_is_ended() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    // Another program holds the lock of link.json all the time.
    std::fs::create_dir_all(&pc.folder).unwrap();
    let _held = std::fs::File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(pc.folder.join("link.lock"))
        .unwrap();
    assert!(matches!(pc.link(), Err(NotLinked::State(error)) if error.trouble == Trouble::Write));
    assert_eq!(pc.paths(), ["/v1/link", "/v1/link/confirm", "/v1/unlink"]);
    pc.check_nothing_left();
    assert!(!pc.folder.join(NEW_KEY).exists());
}

#[test]
fn without_a_place_for_its_name_no_key() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    // The name of the program's folder is taken by a file.
    std::fs::write(&pc.folder, "").unwrap();
    assert!(matches!(pc.link(), Err(NotLinked::State(error)) if error.name == NEW_KEY));
    assert!(pc.paths().is_empty() && pc.keys.borrow().is_empty());
}

/// A web that loses the answers to the first yeses after they were given.
struct Loses {
    left: Cell<usize>,
}

impl Web for Loses {
    fn send(
        &self,
        method: &str,
        to: &Address,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        let answer = WinHttp.send(method, to, headers, body);
        if to.path() == "/v1/link/confirm" && self.left.get() > 0 {
            self.left.set(self.left.get() - 1);
            let (step, code) = (Step::Receive, 12030);
            return Err(WebError::Failed { step, code });
        }
        answer
    }
}

#[test]
fn a_lost_answer_is_asked_for_again() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    let web = Loses { left: Cell::new(2) };
    let mut outside = pc.outside();
    outside.web = &web;
    assert_eq!(link(&outside, &pc.home(), &pc.site(), "My PC"), Ok(()));
    pc.browser_is_done();
    assert_eq!(pc.paths()[1..], ["/v1/link/confirm"; 3]);
    assert!(!pc.folder.join(NEW_KEY).exists());
    assert!(unlink(&pc.outside(), &pc.home()));
}

#[test]
fn without_any_answer_the_link_is_undone() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    let left = Cell::new(usize::MAX);
    let web = Loses { left };
    // The site knows the link by then, and does not take an undo for it.
    let refusal = (
        "/v1/link/undo",
        403,
        json!({"ok": false, "error": "not-confirmed"}),
    );
    pc.door.lock().unwrap().instead.push_back(refusal);
    let mut outside = pc.outside();
    outside.web = &web;
    let done = link(&outside, &pc.home(), &pc.site(), "My PC");
    pc.browser_is_done();
    assert!(matches!(done, Err(NotLinked::Door(_))), "{done:?}");
    let waited = pc.running();
    assert!((Duration::from_secs(120)..Duration::from_secs(130)).contains(&waited));
    let paths = pc.paths();
    assert!(paths.len() > 50 && paths.ends_with(&["/v1/unlink".to_owned()]));
    assert!(!pc.door.lock().unwrap().linked);
    pc.check_nothing_left();
}

/// Leaves a key behind, as a program does that is ended while it links.
fn break_off(pc: &Pc, name: &str) {
    drop(pc.create(name).unwrap());
    std::fs::create_dir_all(&pc.folder).unwrap();
    let kept = json!({"key_name": name}).to_string();
    std::fs::write(pc.folder.join(NEW_KEY), kept).unwrap();
}

#[test]
fn the_key_of_a_broken_link_goes_later() {
    let name = format!("ccomem-device-{}", &random_text()[..8]);
    for command in [Command::Run, Command::Unlink, Command::Link { site: None }] {
        let mut pc = Pc::new(Plays::Nothing, &[]);
        pc.home().save_site(&pc.site()).unwrap();
        pc.agree();
        pc.server.take();
        break_off(&pc, &name);
        // While another attempt or an app may need the key, it stays.
        if command != (Command::Link { site: None }) {
            let held = pc.home().only_app().unwrap();
            commands::run(command.clone(), &pc.outside(), &pc.home());
            assert!(pc.has_key());
            drop(held);
        }
        commands::run(command.clone(), &pc.outside(), &pc.home());
        assert!(!pc.has_key(), "{command:?}");
        assert!(!pc.folder.join(NEW_KEY).exists());
    }
}

#[test]
fn the_key_of_the_link_itself_stays() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    assert_eq!(pc.link(), Ok(()));
    assert!(!pc.folder.join(NEW_KEY).exists());
    let kept = json!({"key_name": pc.home().link().unwrap().unwrap().key_name});
    std::fs::write(pc.folder.join(NEW_KEY), kept.to_string()).unwrap();
    pc.agree();
    let mut stopped = pc.outside();
    stopped.stop = &Stopped;
    assert!(commands::run(Command::Run, &stopped, &pc.home()));
    assert!(pc.has_key() && !pc.folder.join(NEW_KEY).exists());
}

/// A person who pressed Ctrl+C at once.
struct Stopped;

impl Stop for Stopped {
    fn asked(&self) -> bool {
        true
    }
}

#[test]
fn a_wrong_clock_is_put_right_once() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    pc.door.lock().unwrap().ahead = 7200;
    assert_eq!(pc.link(), Ok(()));
    // Only the first request had to be sent again.
    assert_eq!(pc.paths(), ["/v1/link", "/v1/link", "/v1/link/confirm"]);
}

#[test]
fn a_refused_number_is_tried_once_more() {
    let number = || ("/v1/link", 409, json!({"ok": false, "error": "number"}));
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    pc.door.lock().unwrap().instead.push_back(number());
    assert_eq!(pc.link(), Ok(()));
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    pc.door.lock().unwrap().instead.extend([number(), number()]);
    assert!(matches!(pc.link(), Err(NotLinked::Refused(_))));
    assert_eq!(pc.paths(), ["/v1/link"; 2]);
    pc.check_nothing_left();
}

#[test]
fn names_from_outside_are_shown_clean() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    let odd = "\u{1b}[2J\u{202e}al\npha\0".to_owned() + &"x".repeat(500);
    pc.door.lock().unwrap().account = odd;
    let upload = pc.site().to_string();
    let named = json!({"format": 1, "name": "Exa\r\u{7}mple", "upload": upload});
    pc.door.lock().unwrap().discovery = Some((200, named.to_string().into_bytes()));
    assert_eq!(pc.link(), Ok(()));
    let account = "[2Jal pha".to_owned() + &"x".repeat(55);
    assert_eq!(account.len(), 64);
    let question = format!(
        "This PC will send your characters to the account {account} at Exa mple. {QUESTION}"
    );
    assert!(pc.said.borrow().contains(&question));
    let clean = |text: &String| !text.contains(char::is_control);
    assert!(pc.said.borrow().iter().all(clean));
    assert_eq!(pc.home().link().unwrap().unwrap().account, account);
}

#[test]
fn a_site_that_answers_wrongly_is_refused() {
    let named = |upload: &str| {
        let answer = json!({"format": 1, "name": "Example", "upload": upload});
        answer.to_string().into_bytes()
    };
    let without = |key: &str| {
        let mut answer = json!({"format": 1, "name": "Example", "upload": "https://127.0.0.1"});
        answer.as_object_mut().unwrap().remove(key);
        answer.to_string().into_bytes()
    };
    let not_a_site = [
        (404, named("https://127.0.0.1")),
        (301, named("https://127.0.0.1")),
        (200, b"<html>".to_vec()),
        (200, without("format")),
        (200, without("name")),
        (200, without("upload")),
        (200, vec![b' '; 2 * 1024 * 1024]),
    ];
    let pc = Pc::new(Plays::HandOver, &[]);
    for (status, body) in not_a_site {
        let shown = String::from_utf8_lossy(&body[..body.len().min(80)]).into_owned();
        pc.door.lock().unwrap().discovery = Some((status, body));
        assert_eq!(pc.link(), Err(NotLinked::NotASite), "{status} {shown}");
    }
    for upload in [
        "http://example.com",
        "https://example.com",
        "https://127.0.0.1/v1",
        "https://127.0.0.1?a",
        "https://alpha@127.0.0.1",
        "https://up.127.0.0.1",
        "https://127.0.0.1.",
        "",
    ] {
        pc.door.lock().unwrap().discovery = Some((200, named(upload)));
        let why = pc.link();
        assert!(
            matches!(why, Err(NotLinked::Upload(_))),
            "{upload}: {why:?}"
        );
    }
    // Nothing was made and nothing was opened for any of them.
    assert!(pc.keys.borrow().is_empty() && pc.opened.borrow().is_empty());
    assert!(pc.paths().is_empty());
}

#[test]
fn a_site_that_is_down_is_said() {
    let mut pc = Pc::new(Plays::HandOver, &[]);
    pc.server.take();
    assert!(matches!(pc.link(), Err(NotLinked::NoSite(_))));
    assert!(pc.said("This PC was NOT linked: the site could not be reached."));
    assert!(pc.keys.borrow().is_empty());
}

#[test]
fn a_busy_site_is_asked_again() {
    let later = || {
        let answer = json!({"ok": false, "error": "try-later"});
        ("/v1/link/confirm", 503, answer)
    };
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    pc.door.lock().unwrap().instead.push_back(later());
    assert_eq!(pc.link(), Ok(()));
    assert_eq!(pc.paths()[1..], ["/v1/link/confirm"; 2]);
    assert!(pc.running() >= Duration::from_secs(60));

    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    pc.door
        .lock()
        .unwrap()
        .instead
        .extend([later(), later(), later()]);
    let refused = Err(NotLinked::Refused(Refusal::TryLater));
    assert_eq!(pc.link(), refused);
    assert_eq!(pc.paths().last().unwrap(), "/v1/link/undo");
    pc.check_nothing_left();
}

#[test]
fn unlinking_ends_a_running_app_first() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    assert_eq!(pc.link(), Ok(()));
    let app = pc.home();
    let running = app.only_app().unwrap().unwrap();
    let app = std::thread::spawn(move || {
        while !app.end_asked() {
            std::thread::sleep(Duration::from_millis(5));
        }
        // The link is still there while the app runs.
        let linked = app.link().unwrap().is_some();
        drop(running);
        linked
    });
    pc.agree();
    assert!(commands::run(Command::Unlink, &pc.outside(), &pc.home()));
    assert!(app.join().unwrap());
    assert!(pc.said("It is ended first.") && pc.said("It has ended."));
    pc.check_nothing_left_of_the_app();
}

/// The other programs of a PC whose app can be started without a window.
struct Restarts {
    home: Home,
    starts: Cell<usize>,
    app: RefCell<Option<File>>,
}

impl Programs for Restarts {
    fn reader_there(&self) -> bool {
        true
    }

    fn service(&self) -> ServiceState {
        ServiceState::NotInstalled
    }

    fn with_windows(&self) -> Option<bool> {
        None
    }

    fn start_service(&self) -> Result<(), Error> {
        panic!("a service was started");
    }

    fn ask_for_reader(&self) -> Result<bool, Error> {
        panic!("Windows was made to ask the person");
    }

    fn start_app(&self) -> Result<(), Error> {
        self.starts.set(self.starts.get() + 1);
        *self.app.borrow_mut() = self.home.only_app().unwrap();
        Ok(())
    }

    fn setup(&self, _: SetupStep) -> Result<Setup, Error> {
        panic!("setup was started");
    }
}

/// An app that runs until it is asked to end.
fn runs_until_asked(home: Home, background: bool) -> JoinHandle<()> {
    let how = if background {
        App::Background
    } else {
        App::Console
    };
    let held = home.run_as(how).unwrap().unwrap();
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        while !home.end_asked() && started.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(held);
    })
}

#[test]
fn only_a_link_starts_the_app_again() {
    for (ran, chosen, answer, starts) in [
        (Some(true), None, "yes", 1),
        // Whatever came of it: who ended a program in the background starts it again.
        (Some(true), None, "no", 1),
        (Some(false), None, "yes", 0),
        (None, None, "yes", 0),
        // What the person chose in setup counts where none ran: after the first link CCOmem does
        // not wait for the next start of Windows.
        (None, Some("windows"), "yes", 1),
        (None, Some("windows"), "no", 0),
        (None, Some("ask"), "yes", 0),
        (Some(false), Some("windows"), "yes", 0),
    ] {
        let pc = Pc::new(Plays::HandOver, &[(QUESTION, answer)]);
        pc.agree();
        if let Some(chosen) = chosen {
            let mut store = pc.home().store().unwrap();
            store.set("start", Some(json!(chosen))).unwrap();
        }
        let programs = Restarts {
            home: pc.home(),
            starts: Cell::new(0),
            app: RefCell::default(),
        };
        let mut outside = pc.outside();
        outside.programs = &programs;
        let app = ran.map(|background| runs_until_asked(pc.home(), background));
        let link = Command::Link {
            site: Some(pc.site()),
        };
        let linked = commands::run(link, &outside, &pc.home());
        pc.browser_is_done();
        assert_eq!(linked, answer == "yes");
        let case = format!("{ran:?} {chosen:?} {answer}");
        assert_eq!(programs.starts.get(), starts, "{case}");
        assert_eq!(pc.said("It has ended."), ran.is_some());
        assert_eq!(pc.said("CCOmem is running in the background."), starts == 1);
        let to_begin = pc.said("To begin sending: ccomem start");
        assert_eq!(to_begin, linked && starts == 0, "{case}");
        app.map(JoinHandle::join);
        // The site that the person agreed to is theirs, linked or not.
        assert_eq!(pc.home().settings().unwrap().site(), &pc.site());
        if !linked {
            continue;
        }
        // Unlinking ends it too, and starts it again.
        drop(programs.app.take());
        let app = runs_until_asked(pc.home(), true);
        assert!(commands::run(Command::Unlink, &outside, &pc.home()));
        app.join().unwrap();
        assert_eq!(programs.starts.get(), starts + 1);
    }
}

#[test]
fn an_app_that_goes_on_stops_linking() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    let running = pc.home().only_app().unwrap();
    let site = pc.site();
    pc.agree();
    let link = Command::Link { site: Some(site) };
    assert!(!commands::run(link, &pc.outside(), &pc.home()));
    assert!(pc.said("It did not end in time."));
    assert!(pc.paths().is_empty() && pc.keys.borrow().is_empty());
    assert_eq!(pc.link(), Ok(()));
    assert!(commands::run(Command::Unlink, &pc.outside(), &pc.home()));
    assert!(!pc.has_key());
    drop(running);
    pc.check_nothing_left_of_the_app();
}

/// Keeps this as what came of the last batch.
fn last_result(pc: &Pc, word: &str) {
    let id = pc.home().link().unwrap().unwrap().key_id;
    let last = Last {
        key_id: id,
        time: NOW,
        result: word.to_owned(),
        ..Last::default()
    };
    pc.home().save_last(&last).unwrap();
}

#[test]
fn a_link_that_the_site_ended_is_made_anew() {
    const CLEARED: &str = "The site has ended the old link of this PC.";
    for (word, ended) in [
        ("unlinked", true),
        ("unknown-key", true),
        ("signature", true),
        ("not-confirmed", true),
        ("number", false),
        ("accepted", false),
    ] {
        let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
        pc.agree();
        assert_eq!(pc.link(), Ok(()));
        pc.home().save_site(&pc.site()).unwrap();
        std::fs::create_dir(pc.home().sent()).unwrap();
        std::fs::write(pc.home().sent().join("1.json"), "{}").unwrap();
        last_result(&pc, word);
        if word == "not-confirmed" {
            pc.door.lock().unwrap().linked = false;
        }
        let old = pc.home().link().unwrap().unwrap();
        // The new key starts at a number that is not above the old key's last one. A number
        // has to rise for its own key only.
        pc.running.set(Duration::ZERO);
        // With and without the site's address.
        let site = [None, Some(pc.site())][usize::from(word == "signature")].clone();
        let done = commands::run(Command::Link { site }, &pc.outside(), &pc.home());
        pc.browser_is_done();
        assert_eq!(done, ended, "{word}");
        let now = pc.home().link().unwrap().unwrap();
        assert_eq!(now.key_id != old.key_id, ended, "{word}");
        let old_key = WindowsKeys.open(&Pc::test_name(&old.key_name)).unwrap();
        assert_eq!(old_key.is_some(), !ended, "{word}");
        assert_eq!(pc.home().sent().exists(), !ended, "{word}");
        assert_eq!(pc.said(CLEARED), ended, "{word}");
        assert_eq!(pc.said("Unlink it first"), !ended, "{word}");
        // Of a link that was never finished the site may still hold the key, so it is told.
        let undone = pc.paths().contains(&String::from("/v1/link/undo"));
        assert_eq!(undone, word == "not-confirmed", "{word}");
        // The site is not told what it said itself.
        assert!(!pc.paths().contains(&String::from("/v1/unlink")));
    }
}

#[test]
fn an_ended_link_stays_without_a_yes() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    assert_eq!(pc.link(), Ok(()));
    last_result(&pc, "unlinked");
    let other = site_address("https://example.com").unwrap();
    // The notice for the new site was never agreed to, and nobody is there to do it.
    pc.agree();
    let link = Command::Link { site: Some(other) };
    assert!(!commands::run(link, &pc.outside(), &pc.home()));
    assert!(pc.said("Read the notice first"));
    assert!(pc.home().link().unwrap().is_some() && pc.has_key());
}

/// A reader that knows Alpha.
struct KnowsAlpha;

impl Readers for KnowsAlpha {
    fn connect(&self) -> Result<Box<dyn Reader>, ReaderError> {
        Ok(Box::new(KnowsAlpha))
    }
}

impl Reader for KnowsAlpha {
    fn info(&mut self) -> Result<Info, ReaderError> {
        Ok(Info { serial: 1, rev: 1 })
    }

    fn clients(&mut self) -> Result<Vec<GameClient>, ReaderError> {
        Ok(vec![])
    }

    fn book(&mut self) -> Result<Book, ReaderError> {
        let alpha = Character {
            uid: 1_000_001,
            name: String::from("Alpha"),
            level: 70,
            seen: NOW,
            sections: [(String::from("silver"), json!({"ts": NOW, "amount": 5}))].into(),
        };
        Ok(Book {
            rev: 1,
            serial: 1,
            online: vec![alpha.uid],
            characters: vec![alpha],
        })
    }

    fn skip(&mut self, _: u64) -> Result<(), ReaderError> {
        Ok(())
    }

    fn unskip(&mut self, _: u64) -> Result<(), ReaderError> {
        Ok(())
    }
}

#[test]
fn unlinking_beside_a_link_that_still_asks() {
    let replies = [(QUESTION, "yes"), ("Send Alpha to the account", "yes")];
    let pc = Pc::new(Plays::HandOver, &replies);
    pc.agree();
    pc.home().save_site(&pc.site()).unwrap();
    *pc.meanwhile.borrow_mut() = Some(("Send Alpha to the account", |pc| {
        // Another window, while the question stands in this one.
        assert!(commands::run(Command::Unlink, &pc.outside(), &pc.home()));
        assert!(pc.said("This PC is unlinked"));
    }));
    let mut outside = pc.outside();
    outside.readers = &KnowsAlpha;
    let link = Command::Link { site: None };
    commands::run(link, &outside, &pc.home());
    pc.browser_is_done();
    assert!(!pc.said("Another ccomem command is at work"));
    assert!(!pc.said("To choose later"));
    pc.check_nothing_left_of_the_app();
    // Nothing goes to the site for that link any more.
    assert!(!commands::run(Command::Run, &outside, &pc.home()));
    let paths = ["/v1/link", "/v1/link/confirm", "/v1/unlink"];
    assert_eq!(pc.paths(), paths);
}

/// `--no-browser` of a development build: nothing is opened, and the address
/// of the page is shown to be opened by hand.
#[cfg(feature = "stand-in")]
#[test]
fn no_browser_shows_the_address_alone() {
    use ccomem_app::stand_in::NoBrowser;
    let pc = Pc::new(Plays::NoBrowser, &[(QUESTION, "yes")]);
    let mut outside = pc.outside();
    outside.browser = &NoBrowser;
    let done = link(&outside, &pc.home(), &pc.site(), "My PC");
    pc.browser_is_done();
    assert_eq!(done, Ok(()));
    assert!(pc.opened.borrow().is_empty());
    assert!(pc.said(&format!("{}/link#v=1&key=", pc.site())));
    assert!(!pc.said("back="));

    // With a code that was typed in, only a browser could take the value of
    // the way back. It is not shown, so the link ends there.
    let replies = [("paste the code", CODE), (QUESTION, "yes")];
    let pc = Pc::new(Plays::ApproveOnly, &replies);
    let mut outside = pc.outside();
    outside.browser = &NoBrowser;
    let done = link(&outside, &pc.home(), &pc.site(), "My PC");
    assert!(done.is_err());
    assert!(pc.opened.borrow().is_empty() && !pc.said("back="));
    pc.check_nothing_left();
}

// ---- Linking through a window: another person, one flag, no console ----

/// The person in front of the window, and the web as it is for them: what runs is broken off
/// when they give the link up. At the step `at` they cancel, or the whole program is to end.
struct Try<'a> {
    pc: &'a Pc,
    at: &'static str,
    /// Whether it is the program that ends there.
    ends: bool,
    /// What they type for the code, one after the other.
    codes: RefCell<VecDeque<&'static str>>,
    answer: Option<bool>,
    given_up: Cell<bool>,
    said_yes: Cell<bool>,
    /// When they gave it up, by the PC's own clock.
    when: Cell<Duration>,
    steps: RefCell<Vec<String>>,
}

impl<'a> Try<'a> {
    fn new(pc: &'a Pc, at: &'static str) -> Try<'a> {
        Try {
            pc,
            at,
            ends: false,
            codes: RefCell::default(),
            answer: Some(true),
            given_up: Cell::new(false),
            said_yes: Cell::new(false),
            when: Cell::new(Duration::MAX),
            steps: RefCell::default(),
        }
    }

    fn step(&self, step: &str) {
        self.steps.borrow_mut().push(step.to_owned());
        if step == self.at && !self.given_up.replace(true) {
            self.when.set(self.pc.running());
        }
    }

    /// Whether a request is broken off: after their yes only when the program ends.
    fn broken(&self) -> bool {
        self.given_up.get() && (self.ends || !self.said_yes.get())
    }

    fn had(&self, step: &str) -> bool {
        self.steps.borrow().iter().any(|had| had == step)
    }

    fn link(&self) -> Result<(), NotLinked> {
        let held = self.pc.home().keep_apps_out().unwrap().unwrap();
        let mut outside = self.pc.outside();
        (outside.web, outside.stop) = (self, self);
        let (home, site) = (self.pc.home(), self.pc.site());
        let done = link_with(&outside, &home, &held, self, &site, "My PC");
        self.pc.browser_is_done();
        done
    }

    /// That nobody listens for the browser any more.
    fn check_door_is_shut(&self) {
        let opened = self.pc.opened.borrow();
        let Some(page) = opened.first() else {
            return;
        };
        let port = page.split_once("&port=").unwrap().1;
        let port = port.split('&').next().unwrap();
        let address = format!("127.0.0.1:{port}").parse().unwrap();
        let limit = Duration::from_secs(5);
        assert!(TcpStream::connect_timeout(&address, limit).is_err());
    }
}

impl Person for Try<'_> {
    fn found(&self, name: &str, site: &str, goes_to: &str) {
        assert_eq!((name, site), ("Example", goes_to));
        self.step("found");
    }

    fn about_to_open(&self, code: &str) {
        // The browser of this test wants to see it said.
        self.pc.say(&format!("Check code: {code}"));
        self.step("about to open");
    }

    fn check_code(&self, code: &str, goes_to: &str, address: &str, opened: bool) {
        assert!(self.pc.said(code) && self.pc.site().to_string() == goes_to);
        assert!(opened && address.contains("/link#"));
        self.step("opened");
    }

    fn may_type(&self) {
        self.step("may type");
    }

    fn typed(&self) -> Option<String> {
        self.pc.wait(Duration::from_millis(200));
        let code = self.codes.borrow_mut().pop_front()?;
        self.step("typed");
        Some(code.to_owned())
    }

    fn not_a_code(&self) {
        self.step("not a code");
    }

    fn says_yes(&self, account: &str, site: &str) -> Option<bool> {
        assert_eq!((account, site), ("alpha", "Example"));
        self.pc.browser_is_done();
        self.step("question");
        if self.broken() {
            return None;
        }
        self.said_yes.set(self.answer == Some(true));
        self.step("answered");
        self.answer
    }

    fn finishing(&self, waits_for_browser: bool) {
        self.step(if waits_for_browser { "waits" } else { "yes" });
    }

    fn cancelled(&self) -> bool {
        assert!(!self.said_yes.get(), "nobody cancels after the yes");
        self.given_up.get()
    }

    fn taking_back(&self) {
        self.step("taking back");
    }

    fn not_told(&self) {
        self.step("not told");
    }
}

impl Stop for Try<'_> {
    fn asked(&self) -> bool {
        self.ends && self.given_up.get()
    }
}

impl Web for Try<'_> {
    fn send(
        &self,
        method: &str,
        to: &Address,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        self.step(&format!("before {}", to.path()));
        if self.broken() {
            return Err(WebError::Stopped);
        }
        let answer = WinHttp.send(method, to, headers, body);
        self.step(&format!("lost {}", to.path()));
        if self.broken() {
            return Err(WebError::Stopped);
        }
        self.step(&format!("after {}", to.path()));
        answer
    }

    fn send_to_the_end(
        &self,
        method: &str,
        to: &Address,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        WinHttp.send(method, to, headers, body)
    }
}

/// The steps at which a link is given up before the yes, and the requests that the site got.
const GIVEN_UP: [(&str, &[&str]); 12] = [
    ("before /.well-known/ccomem.json", &[]),
    ("lost /.well-known/ccomem.json", &[]),
    ("after /.well-known/ccomem.json", &[]),
    ("found", &[]),
    ("about to open", &[]),
    ("opened", &[]),
    ("may type", &[]),
    ("typed", &[]),
    // A request that was broken off may have reached the site, so it is told.
    ("before /v1/link", &["/v1/link/undo"]),
    ("lost /v1/link", &["/v1/link", "/v1/link/undo"]),
    ("after /v1/link", &["/v1/link", "/v1/link/undo"]),
    ("question", &["/v1/link", "/v1/link/undo"]),
];

#[test]
fn a_link_can_be_given_up_at_every_step() {
    for (at, paths) in GIVEN_UP {
        for (ends, plays) in [
            (false, Plays::HandOver),
            (true, Plays::HandOver),
            (false, Plays::ApproveOnly),
        ] {
            let types = ["may type", "typed"].contains(&at);
            if types && plays == Plays::HandOver {
                continue;
            }
            let case = format!("{at}, by hand: {}, ends: {ends}", plays != Plays::HandOver);
            let pc = Pc::new(plays, &[]);
            let mut person = Try::new(&pc, at);
            person.ends = ends;
            person.codes.borrow_mut().push_back(CODE);
            assert_eq!(person.link(), Err(NotLinked::Cancelled), "{case}");
            // The site never heard of a key that was not sent, and so nothing is wrong with that.
            let problems = std::mem::take(&mut pc.door.lock().unwrap().problems);
            assert!(problems.is_empty(), "{case}: {problems:?}");
            assert_eq!(pc.paths(), paths, "{case}");
            assert_eq!(person.had("taking back"), !paths.is_empty(), "{case}");
            assert!(!person.had("not told"), "{case}");
            assert!(!person.had("answered"), "{case}");
            // It ends at the next look.
            let gone = pc.running() - person.when.get();
            assert!(gone <= Duration::from_millis(400), "{case}: {gone:?}");
            pc.check_nothing_left();
            assert!(!pc.folder.join(NEW_KEY).exists(), "{case}");
            person.check_door_is_shut();
            // The browser is not left waiting, and is not sent to the site.
            let landed = pc.landed.borrow();
            if !landed.is_empty() && at != "question" {
                assert!(!landed.contains("Location"), "{case}");
            }
        }
    }
}

#[test]
fn a_cancel_after_the_yes_comes_too_late() {
    for at in ["answered", "yes", "before /v1/link/confirm"] {
        let pc = Pc::new(Plays::HandOver, &[]);
        assert_eq!(Try::new(&pc, at).link(), Ok(()), "{at}");
        assert_eq!(pc.paths(), LINK_THEN_YES);
        assert!(pc.home().link().unwrap().is_some_and(|link| !link.send_new));
        assert!(!pc.folder.join(NEW_KEY).exists());
    }
}

/// The program ends after the yes. Where the site may have made a link of it, that is ended too.
#[test]
fn the_end_of_the_program_takes_a_yes_back() {
    for (at, seen, paths) in [
        ("yes", true, &["/v1/link", "/v1/link/undo"][..]),
        (
            "before /v1/link/confirm",
            true,
            &["/v1/link", "/v1/link/undo"],
        ),
        (
            "waits",
            false,
            &["/v1/link", "/v1/link/confirm", "/v1/link/undo"],
        ),
        (
            "lost /v1/link/confirm",
            true,
            &[
                "/v1/link",
                "/v1/link/confirm",
                "/v1/link/undo",
                "/v1/unlink",
            ],
        ),
    ] {
        let mut pc = Pc::new(Plays::HandOver, &[]);
        pc.signed_in = seen;
        let linked = at.starts_with("lost");
        if linked {
            // Here the site is one that takes no undo for a link that stands.
            let refusal = json!({"ok": false, "error": "not-confirmed"});
            let refusal = ("/v1/link/undo", 403, refusal);
            pc.door.lock().unwrap().instead.push_back(refusal);
        }
        let mut person = Try::new(&pc, at);
        person.ends = true;
        assert_eq!(person.link(), Err(NotLinked::Cancelled), "{at}");
        assert_eq!(pc.paths(), paths, "{at}");
        assert!(!pc.door.lock().unwrap().linked);
        assert!(pc.running() - person.when.get() <= Duration::from_millis(200));
        pc.check_nothing_left();
        assert!(!pc.folder.join(NEW_KEY).exists());
    }
}

#[test]
fn the_window_hears_of_a_site_not_told() {
    let mut pc = Pc::new(Plays::HandOver, &[]);
    let odd = ("/v1/link/undo", 503, json!({"ok": false}));
    pc.door.lock().unwrap().instead.push_back(odd);
    let mut person = Try::new(&pc, "");
    person.answer = None;
    assert_eq!(person.link(), Err(NotLinked::NoAnswer));
    assert!(person.had("not told"));
    drop(person);
    pc.check_nothing_left();
    pc.server.take();
}

#[test]
fn a_code_is_typed_after_a_quiet_minute() {
    let pc = Pc::new(Plays::ApproveOnly, &[]);
    let person = Try::new(&pc, "");
    let typed = ["  ", "0123", " 0123-4567-89ab-cdef "];
    person.codes.borrow_mut().extend(typed);
    assert_eq!(person.link(), Ok(()));
    let steps = person.steps.borrow();
    let at = |step: &str| steps.iter().position(|had| had == step).unwrap();
    assert!(at("may type") < at("typed") && at("typed") < at("not a code"));
    assert_eq!(steps.iter().filter(|had| *had == "not a code").count(), 1);
    assert!((60..62).contains(&pc.running().as_secs()));
}

/// The key may be taken for a link when the power goes off after the yes, or while a link is
/// being ended. The next start tells the site, and deletes the key.
#[test]
fn a_power_cut_after_the_yes_links_nothing() {
    let pc = Pc::new(Plays::HandOver, &[]);
    assert_eq!(Try::new(&pc, "").link(), Ok(()));
    let link = pc.home().link().unwrap().unwrap();
    let kept = json!({"key_name": link.key_name, "site": link.site.to_string(),
        "upload": link.upload.to_string()});
    std::fs::write(pc.folder.join(NEW_KEY), kept.to_string()).unwrap();
    std::fs::remove_file(pc.folder.join("link.json")).unwrap();
    pc.agree();
    pc.home().save_site(&pc.site()).unwrap();
    let refusal = json!({"ok": false, "error": "not-confirmed"});
    // The PC was off for a while.
    pc.wait(Duration::from_secs(60));
    let refusal = ("/v1/link/undo", 403, refusal);
    pc.door.lock().unwrap().instead.push_back(refusal);
    commands::run(Command::Run, &pc.outside(), &pc.home());
    assert_eq!(pc.paths()[2..], ["/v1/link/undo", "/v1/unlink"]);
    assert!(!pc.door.lock().unwrap().linked && !pc.has_key());
    assert!(!pc.folder.join(NEW_KEY).exists());
}

/// While the site is told, this PC has no link any more, and knows which key has to go.
#[test]
fn unlinking_stops_this_pc_first() {
    struct Looks<'a>(&'a Pc, Cell<bool>);
    impl Web for Looks<'_> {
        fn send(
            &self,
            method: &str,
            to: &Address,
            headers: &[(&str, &str)],
            body: &[u8],
        ) -> Result<(u16, Vec<u8>), WebError> {
            assert_eq!(to.path(), "/v1/unlink");
            assert_eq!(self.0.home().link(), Ok(None));
            assert!(self.0.folder.join(NEW_KEY).exists());
            self.1.set(true);
            WinHttp.send(method, to, headers, body)
        }
    }
    for down in [false, true] {
        let mut pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
        assert_eq!(pc.link(), Ok(()));
        std::fs::create_dir(pc.home().sent()).unwrap();
        std::fs::write(pc.home().sent().join("1.json"), "{}").unwrap();
        if down {
            pc.server.take();
        }
        let held = pc.home().keep_apps_out().unwrap().unwrap();
        let web = Looks(&pc, Cell::new(false));
        let mut outside = pc.outside();
        outside.web = &web;
        let came = unlink_held(&outside, &pc.home(), &held);
        assert_eq!((came.told, came.left), (!down, None));
        assert!(web.1.get() && !pc.has_key() && !pc.home().sent().exists());
        assert!(!pc.folder.join(NEW_KEY).exists());
        // Once more there is nothing to do, and nobody is told.
        let came = unlink_held(&pc.outside(), &pc.home(), &held);
        assert_eq!((came.told, came.left), (true, None));
        assert_eq!(pc.paths().len(), if down { 2 } else { 3 });
    }
}

/// Another program holds `link.json` all the time: the key goes all the same, and what is left
/// is said.
#[test]
fn unlinking_says_what_is_left() {
    let pc = Pc::new(Plays::HandOver, &[(QUESTION, "yes")]);
    assert_eq!(pc.link(), Ok(()));
    let held = pc.home().keep_apps_out().unwrap().unwrap();
    let in_the_way = File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(pc.folder.join("link.lock"))
        .unwrap();
    let came = unlink_held(&pc.outside(), &pc.home(), &held);
    assert!(came.told && came.left.is_some_and(|left| left.name == "link.json"));
    assert!(!pc.has_key());
    drop(in_the_way);
    std::fs::remove_file(pc.folder.join("link.lock")).unwrap();
    std::fs::write(pc.folder.join("link.json"), "{").unwrap();
    let came = unlink_held(&pc.outside(), &pc.home(), &held);
    assert!(
        !came.told
            && came
                .left
                .is_some_and(|left| left.trouble == Trouble::Broken)
    );
}
