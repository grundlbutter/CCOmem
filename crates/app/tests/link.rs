//! Linking and unlinking from end to end. The test plays everything around
//! the program: a site with its upload door on 127.0.0.1, which checks each
//! request as PROTOCOL 4 says, the person at the console, and their browser.
//! The requests, the listener, the files and the keys are real.

use ccomem_app::address::{site_address, Page, Site};
use ccomem_app::link::{link, unlink, NotLinked};
use ccomem_app::outside::{
    Browser, Clock, Console, Heard, KeyStore, Outside, PcKey, WindowsKeys, WindowsRandom,
};
use ccomem_app::proto::{b64u_decode, b64u_encode, check_code, check_text, signed_text};
use ccomem_app::state::{Home, Trouble};
use ccomem_app::web::WinHttp;
use ccomem_win_user::{sha256, verify, Error};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// The site's code for the approval, and the moment all tests begin at.
const CODE: &str = "0123456789ABCDEF";
const NOW: u64 = 1_798_700_000;
const QUESTION: &str = "Start? (yes/no)";

fn random_text() -> String {
    let random = ccomem_win_user::random(8).unwrap();
    random.iter().map(|byte| format!("{byte:02x}")).collect()
}

// ---- The site and its upload door ----

/// What the site knows of the one account that links a PC.
struct Door {
    port: u16,
    /// What `/.well-known/ccomem.json` answers. `None`: as it should.
    discovery: Option<(u16, Vec<u8>)>,
    account: String,
    /// An answer to give once to a request for this path, instead of the right one.
    instead: VecDeque<(&'static str, u16, Value)>,
    /// Seconds that the door's clock is ahead of the PC's.
    ahead: u64,
    approved: Option<String>,
    public: Option<[u8; 65]>,
    back_hash: Option<Vec<u8>>,
    seen: bool,
    linked: bool,
    last_number: u64,
    link_file: PathBuf,
    /// The path of each request, in order.
    paths: Vec<String>,
    /// What was wrong with a request.
    problems: Vec<String>,
}

/// One request as it came.
struct Got {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Got {
    fn header(&self, name: &str) -> &str {
        let mut found = self
            .headers
            .iter()
            .filter(|(written, _)| written.eq_ignore_ascii_case(name));
        let value = found.next().map_or("", |(_, value)| value.as_str());
        if found.next().is_some() {
            return "";
        }
        value
    }
}

fn no(status: u16, error: &str) -> (u16, Value) {
    (status, json!({"ok": false, "error": error}))
}

impl Door {
    fn answer(&mut self, got: &Got) -> (u16, Vec<u8>) {
        if got.path != "/.well-known/ccomem.json" {
            let (status, body) = self.signed(got);
            return (status, body.to_string().into_bytes());
        }
        assert_eq!(got.method, "GET");
        let upload = format!("http://127.0.0.1:{}", self.port);
        let usual = json!({"format": 1, "name": "Example", "upload": upload});
        self.discovery
            .clone()
            .unwrap_or((200, usual.to_string().into_bytes()))
    }

    /// The checks of PROTOCOL 4 in their order, then what the path does.
    fn signed(&mut self, got: &Got) -> (u16, Value) {
        self.paths.push(got.path.clone());
        let mut check = |fits: bool, what: &str| {
            if !fits {
                self.problems.push(format!("{}: {what}", got.path));
            }
        };
        check(got.method == "POST", "the method");
        check(got.header("Content-Type") == "application/json", "the type");
        let body: Value = serde_json::from_slice(&got.body).unwrap_or_default();
        if got.path == "/v1/link" {
            let public = b64u_decode(body["public_key"].as_str().unwrap_or(""));
            self.public = public.and_then(|public| public.try_into().ok());
        }
        let Some(public) = self.public else {
            return no(401, "unknown-key");
        };
        let key_id = b64u_encode(&sha256(&public).unwrap());
        check(got.header("X-CCOmem-Key") == key_id, "the key id");
        check(
            self.approved.as_ref() == Some(&key_id),
            "a key that nobody approved",
        );
        let time: u64 = got.header("X-CCOmem-Time").parse().unwrap_or(0);
        let number: u64 = got.header("X-CCOmem-Number").parse().unwrap_or(0);
        let body_hash = b64u_encode(&sha256(&got.body).unwrap());
        check(got.header("X-CCOmem-Body") == body_hash, "the body's hash");
        let host = format!("127.0.0.1:{}", self.port);
        let text = signed_text("POST", &host, &got.path, &key_id, time, number, &body_hash);
        let digest = sha256(text.as_bytes()).unwrap();
        let signature = b64u_decode(got.header("X-CCOmem-Sig")).unwrap_or_default();
        let signature: [u8; 64] = signature.try_into().unwrap_or([0; 64]);
        check(verify(&public, &digest, &signature), "the signature");
        check(number > self.last_number, "a number that did not rise");
        self.last_number = number;
        let (from, to) = (NOW + self.ahead, NOW + self.ahead + 3600);
        if !(from..to).contains(&time) {
            return (401, json!({"ok": false, "error": "clock", "now": from}));
        }
        if let Some((path, ..)) = self.instead.front() {
            if *path == got.path {
                let (_, status, body) = self.instead.pop_front().unwrap();
                return (status, body);
            }
        }
        match got.path.as_str() {
            "/v1/link" => {
                let expected = json!({
                    "format": 1,
                    "code": CODE,
                    "public_key": b64u_encode(&public),
                    "name": "My PC",
                    "program": ccomem_app::version(),
                    "back": body["back"],
                });
                check(body == expected, "the body");
                self.back_hash = body["back"].as_str().and_then(b64u_decode);
                (
                    200,
                    json!({"ok": true, "state": "waiting", "account": self.account}),
                )
            }
            "/v1/link/confirm" if !self.seen => no(403, "not-seen"),
            "/v1/link/confirm" => {
                check(got.body == b"{}", "the body");
                self.linked = true;
                let versions = json!({"min": "0.1.0", "latest": "0.1.0"});
                (
                    200,
                    json!({"ok": true, "linked": true, "interval": 60, "skip": [7], "players": false,
                        "resend": "r-1", "program": versions, "builds": {"serial": 1}}),
                )
            }
            "/v1/link/undo" => {
                check(got.body == b"{}" && !self.linked, "an undo after the yes");
                self.approved = None;
                (200, json!({"ok": true}))
            }
            "/v1/unlink" => {
                check(got.body == b"{}" && self.linked, "no link to end");
                if let Ok(kept) = std::fs::read(&self.link_file) {
                    let kept: Value = serde_json::from_slice(&kept).unwrap_or_default();
                    let ahead = kept["number"].as_u64() >= Some(number);
                    check(ahead, "a number that was not saved first");
                }
                self.linked = false;
                (200, json!({"ok": true}))
            }
            _ => {
                check(false, "an unknown path");
                no(404, "not-found")
            }
        }
    }

    /// The page of the way back: the browser presents the value it brought.
    fn way_back(&mut self, address: &str, signed_in: bool) {
        let values = address.split_once("/link/back#").map(|(_, values)| values);
        let back = values.and_then(|values| values.split_once("&back="));
        let fits = back.is_some_and(|(start, back)| {
            let hash = b64u_decode(back).and_then(|back| sha256(&back).ok());
            let key = self.approved.clone().unwrap_or_default();
            start == format!("v=1&key={key}") && hash.map(Vec::from) == self.back_hash
        });
        if !fits {
            self.problems.push(String::from("a wrong way back"));
        }
        self.seen = fits && signed_in;
    }
}

/// The server of site and door. Dropping it ends its thread and closes the port.
struct Server {
    door: Arc<Mutex<Door>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn start(link_file: PathBuf) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let door = Arc::new(Mutex::new(Door {
            port: listener.local_addr().unwrap().port(),
            discovery: None,
            account: String::from("alpha"),
            instead: VecDeque::new(),
            ahead: 0,
            approved: None,
            public: None,
            back_hash: None,
            seen: false,
            linked: false,
            last_number: 0,
            link_file,
            paths: Vec::new(),
            problems: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (its_door, its_stop) = (Arc::clone(&door), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            while !its_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => serve(stream, &its_door),
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    Err(error) => panic!("accept failed: {error}"),
                }
            }
        });
        Server {
            door,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let ended = self.thread.take().map(JoinHandle::join);
        if matches!(ended, Some(Err(_))) && !std::thread::panicking() {
            panic!("the test server failed");
        }
    }
}

/// Reads one request, and answers it as the door says.
fn serve(mut stream: TcpStream, door: &Mutex<Door>) {
    stream.set_nonblocking(false).unwrap();
    let limit = Some(Duration::from_secs(5));
    stream.set_read_timeout(limit).unwrap();
    let mut bytes = Vec::new();
    let mut piece = [0u8; 4096];
    let got = loop {
        if let Some(got) = whole(&bytes) {
            break got;
        }
        match stream.read(&mut piece) {
            Ok(count @ 1..) => bytes.extend_from_slice(&piece[..count]),
            _ => return,
        }
    };
    let (status, body) = door.lock().unwrap().answer(&got);
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    // A client that wants no more of a long answer is no fault here.
    let _client_may_be_gone = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(&body));
}

/// The request in these bytes, once all of it is there.
fn whole(bytes: &[u8]) -> Option<Got> {
    let head = bytes.windows(4).position(|w| w == b"\r\n\r\n")?;
    let text = std::str::from_utf8(&bytes[..head]).unwrap();
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap().split(' ').map(str::to_owned);
    let (method, path) = (first.next().unwrap(), first.next().unwrap());
    let headers = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    let mut got = Got {
        method,
        path,
        headers,
        body: Vec::new(),
    };
    let length: usize = got.header("Content-Length").parse().unwrap_or(0);
    got.body = bytes[head + 4..].to_vec();
    (got.body.len() >= length).then_some(got)
}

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
}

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
            clock: self,
            console: self,
            keys: self,
            browser: self,
            random: &WindowsRandom,
        }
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
            stream.read_to_end(&mut answer).unwrap();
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
        // The other threads of the test need a moment of real time.
        std::thread::sleep(Duration::from_millis(1));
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
        for (trigger, reply) in &self.replies {
            if text.contains(trigger) {
                self.typed.borrow_mut().push_back((*reply).to_owned());
            }
        }
    }

    fn hear(&self, most: Duration) -> Heard {
        if let Some(line) = self.typed.borrow_mut().pop_front() {
            return Heard::Line(line);
        }
        self.wait(most);
        Heard::Nothing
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
    assert_eq!(
        (kept.resend.as_str(), kept.skip.as_slice()),
        ("r-1", &[7][..])
    );
    assert_eq!(
        Some(&kept.key_id),
        pc.door.lock().unwrap().approved.as_ref()
    );
    assert_eq!(Pc::test_name(&kept.key_name), pc.keys.borrow()[0]);
    assert!(kept.number >= pc.door.lock().unwrap().last_number);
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
    // The name of the program's folder is taken by a file.
    std::fs::write(&pc.folder, "").unwrap();
    assert!(matches!(pc.link(), Err(NotLinked::State(error)) if error.trouble == Trouble::Write));
    assert_eq!(pc.paths(), ["/v1/link", "/v1/link/confirm", "/v1/unlink"]);
    assert!(!pc.has_key());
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
