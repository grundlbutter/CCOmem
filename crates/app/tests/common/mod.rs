//! What the test programs share: a site with its upload door on 127.0.0.1,
//! which checks each request as PROTOCOL 4 says.

// Each of them uses its own part of this.
#![allow(dead_code)]

pub mod pc;
#[cfg(feature = "stand-in")]
pub mod real;

use ccomem_app::outside::Window;
use ccomem_app::programs::{Programs, Setup};
use ccomem_app::proto::{b64u_decode, b64u_encode, signed_text};
use ccomem_app::state::Home;
use ccomem_notice::{Answer, Notice, NOTICE_VERSION};
use ccomem_ports::{Store, WebFailure};
use ccomem_win_user::{sha256, verify, Error, ServiceState, SetupStep};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// The site's code for the approval, and the moment all tests begin at.
pub const CODE: &str = "0123456789ABCDEF";
pub const NOW: u64 = 1_798_700_000;

pub fn random_text() -> String {
    let random = ccomem_win_user::random(8).unwrap();
    random.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The answer of a person who agreed to the notice for this host, as the
/// notice keeps it.
pub fn agreed_to(host: &str) -> Value {
    json!({"agreed": true, "share": false, "version": NOTICE_VERSION, "at": NOW, "site": host})
}

/// Keeps one setting, as the program does.
pub fn set(home: &Home, key: &str, value: Value) {
    home.store().unwrap().set(key, Some(value)).unwrap();
}

/// A PC where no window can be shown.
pub struct NoWindow;

impl Window for NoWindow {
    fn show(&self, _: &Notice, _: bool, _: bool) -> Option<Answer> {
        None
    }
}

/// A Home Assistant that nothing may be sent to.
pub struct NoHa;

impl ccomem_ports::Web for NoHa {
    fn post_json(&self, _: &str, _: &[u8], _: u32) -> Result<(u16, Vec<u8>), WebFailure> {
        panic!("something was sent to Home Assistant");
    }
}

/// A PC where the reader is there and has no service, and where nothing may
/// be started. The value says whether Windows may ask the person all the same,
/// who then says no.
pub struct NoPrograms(pub bool);

impl Programs for NoPrograms {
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
        assert!(self.0, "Windows was made to ask the person");
        Ok(false)
    }

    fn start_app(&self) -> Result<(), Error> {
        panic!("the app was started");
    }

    fn setup(&self, _: SetupStep) -> Result<Setup, Error> {
        Ok(Setup::NotThere)
    }
}

// ---- The site and its upload door ----

/// What the site knows of the one account that links a PC.
pub struct Door {
    pub port: u16,
    /// How many connections came.
    pub connections: usize,
    /// What `/.well-known/ccomem.json` answers. `None`: as it should.
    pub discovery: Option<(u16, Vec<u8>)>,
    pub account: String,
    /// An answer to give once to a request for this path, instead of the right one.
    pub instead: VecDeque<(&'static str, u16, Value)>,
    /// Seconds that the door's clock is ahead of the PC's.
    pub ahead: u64,
    pub approved: Option<String>,
    pub public: Option<[u8; 65]>,
    pub back_hash: Option<Vec<u8>>,
    pub seen: bool,
    pub linked: bool,
    /// The last number of each key that sent something, by the key's id.
    pub last_numbers: HashMap<String, u64>,
    pub link_file: PathBuf,
    /// The path of each request, in order.
    pub paths: Vec<String>,
    /// The time, the number and the body of each batch, in order.
    pub batches: Vec<(u64, u64, Vec<u8>)>,
    /// The good answer to a batch.
    pub standing: Value,
    /// What was wrong with a request.
    pub problems: Vec<String>,
}

/// One request as it came.
pub struct Got {
    method: String,
    pub path: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Got {
    pub fn header(&self, name: &str) -> &str {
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

pub fn no(status: u16, error: &str) -> (u16, Value) {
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
        let last = self.last_numbers.insert(key_id.clone(), number);
        check(number > last.unwrap_or(0), "a number that did not rise");
        if got.path == "/v1/batch" {
            check(got.body.len() <= 512 * 1024, "the size");
            check(body["format"] == 1, "the format");
            let link = std::fs::read(&self.link_file).unwrap_or_default();
            let link: Value = serde_json::from_slice(&link).unwrap_or_default();
            check(
                link["number"] == number,
                "a number that was not saved first",
            );
            let sent = self.link_file.with_file_name("sent");
            let sent = std::fs::read(sent.join(format!("{number}.json")));
            check(sent.is_ok_and(|sent| sent == got.body), "a body not kept");
            self.batches.push((time, number, got.body.clone()));
        }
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
            "/v1/batch" => {
                check(self.linked, "a batch without a link");
                (200, self.standing.clone())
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
    pub fn way_back(&mut self, address: &str, signed_in: bool) {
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
pub struct Server {
    pub door: Arc<Mutex<Door>>,
    pub stop: Arc<AtomicBool>,
    pub thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(link_file: PathBuf) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let door = Arc::new(Mutex::new(Door {
            port: listener.local_addr().unwrap().port(),
            connections: 0,
            discovery: None,
            account: String::from("alpha"),
            instead: VecDeque::new(),
            ahead: 0,
            approved: None,
            public: None,
            back_hash: None,
            seen: false,
            linked: false,
            last_numbers: HashMap::new(),
            link_file,
            paths: Vec::new(),
            batches: Vec::new(),
            standing: json!({"ok": true, "linked": true, "interval": 60, "skip": [],
                "players": false, "resend": "r-1", "builds": {"serial": 1},
                "program": {"min": "0.1.0", "latest": "0.1.0"}}),
            problems: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (its_door, its_stop) = (Arc::clone(&door), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            while !its_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        its_door.lock().unwrap().connections += 1;
                        serve(stream, &its_door);
                    }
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
pub fn serve(stream: TcpStream, door: &Mutex<Door>) {
    serve_with(stream, |got| door.lock().unwrap().answer(got));
}

/// Reads one request, and answers it with the status and the body of `answer`.
pub fn serve_with(mut stream: TcpStream, answer: impl FnOnce(&Got) -> (u16, Vec<u8>)) {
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
    let (status, body) = answer(&got);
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
pub fn whole(bytes: &[u8]) -> Option<Got> {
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

/// The names of the characters in a batch or a message.
pub fn names(body: &Value) -> Vec<&str> {
    let characters = body["characters"].as_array().unwrap();
    characters
        .iter()
        .map(|one| one["name"].as_str().unwrap())
        .collect()
}
