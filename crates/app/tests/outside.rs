//! The real things behind the traits of `ccomem-ports`, each held to what
//! its stand-in does: the settings file, the file of the key, the web, the
//! console and the clock. Files lie in a folder of the test, and the one
//! server is the test's own on 127.0.0.1.

mod common;

use ccomem_app::outside::{Clock, Console, Heard, PcClock};
use ccomem_app::ports::{Asking, HaKeyFile, Seconds};
use ccomem_app::state::{Home, Trouble};
use ccomem_app::web::HaWeb;
use ccomem_ports::testkit::{FakeKeyFile, FakeStore};
use ccomem_ports::{KeyFile, Store, StoreError, Web, WebFailure};
use common::random_text;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A folder of one test, removed when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        Folder(std::env::temp_dir().join(format!("ccomem-test-{}", random_text())))
    }

    fn home(&self) -> Home {
        Home::new(self.0.clone())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _may_not_be_there = std::fs::remove_dir_all(&self.0);
    }
}

fn a_store_keeps_its_promises(store: &mut dyn Store) {
    assert_eq!(store.get("one"), None);
    assert_eq!(store.set("one", None), Ok(()));
    store.set("one", Some(json!({"a": [1, null]}))).unwrap();
    store.set("two", Some(json!("b"))).unwrap();
    assert_eq!(store.get("one"), Some(json!({"a": [1, null]})));
    store.set("one", Some(json!(2))).unwrap();
    assert_eq!(store.get("one"), Some(json!(2)));
    store.set("one", None).unwrap();
    assert_eq!(
        (store.get("one"), store.get("two")),
        (None, Some(json!("b")))
    );
}

#[test]
fn the_settings_file_is_a_store() {
    a_store_keeps_its_promises(&mut FakeStore::new());
    let folder = Folder::new();
    a_store_keeps_its_promises(&mut folder.home().store().unwrap());
    let text = std::fs::read(folder.0.join("settings.json")).unwrap();
    let kept: Value = serde_json::from_slice(&text).unwrap();
    assert_eq!(kept, json!({"two": "b"}));
    std::fs::write(folder.0.join("settings.json"), "[]").unwrap();
    let error = folder.home().store().unwrap_err();
    assert_eq!(error.trouble, Trouble::Broken);
    assert!(error.to_string().starts_with("settings.json is broken"));
}

fn a_key_file_keeps_its_promises(file: &mut dyn KeyFile) {
    assert_eq!(file.load(), Ok(None));
    assert_eq!(file.remove(), Ok(()));
    for secret in [&b"made up"[..], b"another", b"", &[0xff, 0, 7]] {
        file.save(secret).unwrap();
        assert_eq!(file.load(), Ok(Some(secret.to_vec())));
    }
    file.remove().unwrap();
    assert_eq!(file.load(), Ok(None));
}

#[test]
fn the_key_lies_protected_in_its_file() {
    a_key_file_keeps_its_promises(&mut FakeKeyFile::new());
    let folder = Folder::new();
    let home = folder.home();
    let mut file = HaKeyFile(&home);
    a_key_file_keeps_its_promises(&mut file);
    let place = folder.0.join("ha.bin");
    assert!(!place.exists());
    let secret = b"made-up-secret";
    file.save(secret).unwrap();
    let blob = std::fs::read(&place).unwrap();
    let holds = |part: &[u8]| blob.windows(part.len()).any(|window| window == part);
    assert!(!holds(secret) && !holds(&secret[..7]));
    // Nothing else is left beside it.
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1);
    // A damaged file is an error and no key.
    let half = &blob[..blob.len() / 2];
    for damaged in [&b""[..], b"made-up-secret", half] {
        std::fs::write(&place, damaged).unwrap();
        assert_eq!(file.load(), Err(StoreError::CouldNotRead));
    }
    file.remove().unwrap();
    assert!(!place.exists());
}

#[test]
fn a_key_that_cannot_be_kept_is_an_error() {
    let folder = Folder::new();
    // The name of the program's folder is taken by a file.
    std::fs::create_dir_all(&folder.0).unwrap();
    std::fs::write(folder.0.join("taken"), "").unwrap();
    let home = Home::new(folder.0.join("taken"));
    let saved = HaKeyFile(&home).save(b"made up");
    assert_eq!(saved, Err(StoreError::CouldNotWrite));
}

// ---- The console and the clock ----

/// A console that notes how each line was asked for.
struct Typed {
    lines: RefCell<Vec<Heard>>,
    record: RefCell<Vec<String>>,
}

impl Typed {
    fn next(&self, how: &str) -> Heard {
        self.record.borrow_mut().push(how.to_owned());
        self.lines.borrow_mut().pop().unwrap_or(Heard::Closed)
    }
}

impl Console for Typed {
    fn say(&self, text: &str) {
        self.record.borrow_mut().push(format!("say {text}"));
    }

    fn show(&self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        self.record.borrow_mut().push(format!("show {text}"));
    }

    fn hear(&self, _most: Duration) -> Heard {
        self.next("line")
    }

    fn hear_secret(&self, _most: Duration) -> Heard {
        self.next("secret")
    }

    fn attended(&self) -> bool {
        true
    }
}

#[test]
fn questions_go_to_the_console() {
    use ccomem_ports::Console as _;
    let line = |text: &str| Heard::Line(text.to_owned());
    let console = Typed {
        lines: RefCell::new(vec![Heard::Nothing, line("two"), line("one")]),
        record: RefCell::default(),
    };
    let mut asking = Asking(&console);
    asking.say("Hello.");
    assert_eq!(asking.ask("First:").as_deref(), Some("one"));
    assert_eq!(asking.ask_secret("Second:").as_deref(), Some("two"));
    // Nobody answers, and then nobody can.
    assert_eq!(asking.ask("Third:"), None);
    assert_eq!(asking.ask_secret("Fourth:"), None);
    let expected = [
        "say Hello.",
        "show First: ",
        "line",
        "show Second: ",
        "secret",
        "show Third: ",
        "line",
        "show Fourth: ",
        "secret",
    ];
    assert_eq!(*console.record.borrow(), expected);
}

#[test]
fn the_clock_tells_seconds() {
    use ccomem_ports::Clock as _;
    let clock = PcClock::start();
    let before = clock.unix_ms() / 1000;
    let now = Seconds(&clock).now();
    assert!((before..=before + 5).contains(&now));
}

// ---- The web ----

/// A server on 127.0.0.1 that gives every request the same answer, or none.
/// It notes what came. Dropping it ends its thread and closes the port.
struct Server {
    port: u16,
    came: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn start(answer: Option<Vec<u8>>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let came = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (its_came, its_stop) = (Arc::clone(&came), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            let mut open: Vec<TcpStream> = Vec::new();
            while !its_stop.load(Ordering::Relaxed) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                let limit = Some(Duration::from_secs(5));
                stream.set_read_timeout(limit).unwrap();
                let request = read_request(&mut stream);
                its_came.lock().unwrap().push(request);
                match &answer {
                    // The client may want no more of a long answer.
                    Some(answer) => drop(stream.write_all(answer)),
                    None => open.push(stream),
                }
            }
        });
        Server {
            port,
            came,
            stop,
            thread: Some(thread),
        }
    }

    fn post(&self, body: &[u8], limit_ms: u32) -> Result<(u16, Vec<u8>), WebFailure> {
        let address = format!("http://127.0.0.1:{}/api/webhook/made-up", self.port);
        HaWeb.post_json(&address, body, limit_ms)
    }

    fn came(&self) -> Vec<String> {
        self.came.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _a_failed_server_fails_its_test_anyway = thread.join();
        }
    }
}

fn read_request(stream: &mut TcpStream) -> String {
    let (mut bytes, mut piece) = (Vec::new(), [0u8; 4096]);
    loop {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head.lines().find_map(|line| {
                let (name, value) = line.split_once(": ")?;
                name.eq_ignore_ascii_case("Content-Length")
                    .then(|| value.parse::<usize>().ok())?
            });
            if body.len() >= length.unwrap_or(0) {
                return text;
            }
        }
        match stream.read(&mut piece) {
            Ok(count @ 1..) => bytes.extend_from_slice(&piece[..count]),
            _ => return text,
        }
    }
}

fn answer(head: &str, body: &[u8]) -> Option<Vec<u8>> {
    let length = body.len();
    let mut bytes = format!("HTTP/1.1 {head}\r\nContent-Length: {length}\r\n\r\n").into_bytes();
    bytes.extend_from_slice(body);
    Some(bytes)
}

const LONG: u32 = 20_000;

#[test]
fn a_message_goes_to_this_pc_as_it_is() {
    let server = Server::start(answer("200 OK", br#"{"ok": true}"#));
    let answered = server.post(br#"{"format":1}"#, LONG);
    assert_eq!(answered, Ok((200, br#"{"ok": true}"#.to_vec())));
    let came = server.came();
    assert_eq!(came.len(), 1);
    let (head, body) = came[0].split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /api/webhook/made-up HTTP/1.1\r\n"));
    assert_eq!(body, r#"{"format":1}"#);
    let agent = format!("User-Agent: CCOmem/{}", ccomem_app::version());
    for line in ["Content-Type: application/json", &agent] {
        assert_eq!(head.lines().filter(|one| *one == line).count(), 1);
    }
    assert!(!head.to_ascii_lowercase().contains("mozilla"));
}

#[test]
fn a_redirect_is_not_followed() {
    let second = Server::start(answer("200 OK", b""));
    for status in [301, 302, 303, 307, 308] {
        let head = format!(
            "{status} X\r\nLocation: http://127.0.0.1:{}/elsewhere",
            second.port
        );
        let first = Server::start(answer(&head, b"moved"));
        assert_eq!(first.post(b"{}", LONG), Ok((status, b"moved".to_vec())));
        assert_eq!(first.came().len(), 1);
    }
    assert_eq!(second.came().len(), 0);
}

#[test]
fn at_most_64_kib_of_an_answer_are_taken() {
    let server = Server::start(answer("200 OK", &[b'a'; 64 * 1024]));
    assert_eq!(server.post(b"{}", LONG).unwrap().1.len(), 64 * 1024);
    let server = Server::start(answer("200 OK", &[b'a'; 70 * 1024]));
    assert_eq!(server.post(b"{}", LONG), Err(WebFailure::TooLarge));
}

#[test]
fn the_time_limit_is_the_callers() {
    let server = Server::start(None);
    let started = Instant::now();
    assert_eq!(server.post(b"{}", 700), Err(WebFailure::TimedOut));
    let took = started.elapsed();
    let around = Duration::from_millis(700)..Duration::from_secs(4);
    assert!(around.contains(&took), "{took:?}");
}

#[test]
fn nobody_there_is_no_connection() {
    // The port was free a moment ago.
    let port = Server::start(None).port;
    let address = format!("http://127.0.0.1:{port}/a");
    let failure = HaWeb.post_json(&address, b"{}", LONG);
    assert_eq!(failure, Err(WebFailure::NoConnection));
}

#[test]
fn plain_http_to_a_far_host_is_refused() {
    let far = ["example", "com"].join(".");
    let started = Instant::now();
    for address in [
        format!("http://{far}/api/webhook/made-up"),
        format!("http://{far}:8123/a"),
        format!("http://127.0.0.1@{far}/a"),
        format!("ftp://{far}/a"),
        String::from("http://"),
        String::new(),
    ] {
        let refused = HaWeb.post_json(&address, b"{}", LONG);
        assert_eq!(refused, Err(WebFailure::Other), "{address}");
    }
    // Finding a host or connecting to one would have taken a while.
    assert!(started.elapsed() < Duration::from_secs(1));
}
