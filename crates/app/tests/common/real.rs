//! The whole app as a person has it, for the tests that start the built programs `ccomem` and
//! `ccomemw` of a development build. The test plays everything around them: the reader's pipe,
//! the site with its upload door, and Home Assistant, the last two on 127.0.0.1. The programs'
//! files lie in a folder of the test.

use super::{agreed_to, random_text, serve_with, set, Server, NOW};
use ccomem_app::address::{site_address, upload_address};
use ccomem_app::ports::HaKeyFile;
use ccomem_app::proto::b64u_encode;
use ccomem_app::state::{Home, Link};
use ccomem_ports::KeyFile;
use ccomem_win_user::{sha256, Key, StandInPipe};
use serde_json::{json, Value};
use std::fs::File;
use std::io::ErrorKind;
use std::net::TcpListener;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

pub const CCOMEM: &str = env!("CARGO_BIN_EXE_ccomem");
pub const CCOMEMW: &str = env!("CARGO_BIN_EXE_ccomemw");

pub const ALPHA: u64 = 1_000_001;
pub const BRAVO: u64 = 1_000_002;

/// How long a program has for what a test waits for.
pub const LONG: Duration = Duration::from_secs(30);

/// Tells Windows to give a started program no console window of its own.
const NO_WINDOW: u32 = 0x0800_0000;

pub fn unix_now() -> u64 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.unwrap().as_secs()
}

pub fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < LONG, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// ---- What is around the program ----

/// The reader's answers, with a book of Alpha and Bravo. Alpha stays in it
/// also when the reader was told to skip it, so that only the app can leave
/// it out. While `slow` is set, each answer comes just in time.
fn reader(asked: Arc<Mutex<Vec<String>>>, slow: Arc<AtomicBool>) -> StandInPipe {
    let seen = unix_now();
    let character = |uid: u64, name: &str| {
        json!({"uid": uid, "name": name, "level": 70, "seen": seen, "sections":
            {"silver": {"ts": seen, "amount": 5}, "bag": {"ts": seen, "items": []}}})
    };
    let characters = json!([character(ALPHA, "Alpha"), character(BRAVO, "Bravo")]);
    let name = format!("ccomem-test-{}", random_text());
    let answers = move |request: &str| {
        asked.lock().unwrap().push(request.to_owned());
        if slow.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(4500));
        }
        let answer = match request {
            "info" => json!({"ok": true, "api": 1, "program": "0.1.0", "builds": {"serial": 1},
                "raw": false, "rev": 1}),
            "clients" => json!({"ok": true, "clients": [
                {"pid": 4, "build": "1108", "known": true, "image": null,
                "character": ALPHA}]}),
            "book" => json!({"ok": true, "rev": 1, "builds": {"serial": 1},
                "online": [ALPHA, BRAVO], "characters": characters}),
            _ if request.starts_with("skip ") => json!({"ok": true}),
            _ => json!({"ok": false, "err": "unknown-op"}),
        };
        answer.to_string()
    };
    StandInPipe::start(&name, answers).unwrap()
}

/// A Home Assistant on 127.0.0.1 that takes every message.
pub struct HomeAssistant {
    port: u16,
    connections: Arc<AtomicUsize>,
    /// The path and the body of each message.
    messages: Arc<Mutex<Vec<(String, Value)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl HomeAssistant {
    fn start() -> HomeAssistant {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let connections = Arc::new(AtomicUsize::new(0));
        let messages = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let theirs = (
            Arc::clone(&connections),
            Arc::clone(&messages),
            Arc::clone(&stop),
        );
        let thread = std::thread::spawn(move || {
            let (connections, messages, stop) = theirs;
            while !stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        connections.fetch_add(1, Ordering::SeqCst);
                        serve_with(stream, |got| {
                            let body = serde_json::from_slice(&got.body).unwrap();
                            messages.lock().unwrap().push((got.path.clone(), body));
                            let taken = json!({"ok": true, "integration": "cco", "format": 1});
                            (200, taken.to_string().into_bytes())
                        });
                    }
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("accept failed: {error}"),
                }
            }
        });
        HomeAssistant {
            port,
            connections,
            messages,
            stop,
            thread: Some(thread),
        }
    }

    pub fn messages(&self) -> Vec<(String, Value)> {
        self.messages.lock().unwrap().clone()
    }
}

impl Drop for HomeAssistant {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _a_failed_server_fails_its_test_anyway = thread.join();
        }
    }
}

/// A PC with a link whose person agreed to the notice, allowed Alpha and was
/// not asked about Bravo. Dropping it ends its programs and removes its key
/// and its files.
pub struct Pc {
    pub folder: PathBuf,
    pub key_name: String,
    pub server: Server,
    pub ha: HomeAssistant,
    pipe: StandInPipe,
    pub asked: Arc<Mutex<Vec<String>>>,
    /// Whether the reader takes almost as long for an answer as the program waits for it.
    pub slow: Arc<AtomicBool>,
    /// Each program, and the name of the files with what it says.
    running: Vec<(Child, String)>,
}

impl Pc {
    pub fn new() -> Pc {
        let folder = std::env::temp_dir().join(format!("ccomem-test-{}", random_text()));
        let asked = Arc::default();
        let slow = Arc::default();
        // Whatever fails after this line, the key and the files are removed.
        let pc = Pc {
            key_name: format!("ccomem-test-{}", &random_text()[..8]),
            server: Server::start(folder.join("link.json")),
            ha: HomeAssistant::start(),
            pipe: reader(Arc::clone(&asked), Arc::clone(&slow)),
            asked,
            slow,
            running: vec![],
            folder,
        };
        let key = Key::create(&pc.key_name).unwrap();
        let key_id = b64u_encode(&sha256(&key.public()).unwrap());
        let mut door = pc.server.door.lock().unwrap();
        door.public = Some(key.public());
        door.approved = Some(key_id.clone());
        door.linked = true;
        // The door lives at a fixed time, and the built program does not.
        door.ahead = unix_now() - NOW - 60;
        let site = site_address(&format!("http://127.0.0.1:{}", door.port)).unwrap();
        drop(door);
        let link = Link {
            upload: upload_address(&site.to_string(), &site).unwrap(),
            site: site.clone(),
            site_name: String::from("Example"),
            key_name: pc.key_name.clone(),
            key_id,
            account: String::from("alpha"),
            number: 7,
            resend: String::from("r-1"),
            skip: vec![],
            allowed: vec![ALPHA],
            refused: vec![],
            sightings: false,
            linked_at: None,
            send_new: false,
            met: Vec::new(),
            other: Default::default(),
        };
        pc.home().save_link(&link).unwrap();
        pc.home().save_site(&site).unwrap();
        set(&pc.home(), "consent", agreed_to(site.host()));
        pc
    }

    pub fn home(&self) -> Home {
        Home::new(self.folder.clone())
    }

    /// Sets up Home Assistant with a made-up key, as the app keeps it.
    pub fn set_up_ha(&self) -> String {
        let key = "made-up-".repeat(3);
        HaKeyFile(&self.home()).save(key.as_bytes()).unwrap();
        let address = format!("http://127.0.0.1:{}", self.ha.port);
        set(&self.home(), "ha", json!({"address": address, "on": true}));
        format!("/api/webhook/{key}")
    }

    /// Starts one of the two programs with these words, and with nobody to
    /// type. What it says goes to a file: a development build that starts the
    /// app in the background hands its output on to it, and a pipe would stay
    /// open as long as that one runs.
    pub fn program(&mut self, program: &str, words: &[&str]) {
        let said = random_text();
        let file = |end: &str| File::create(self.folder.join(format!("{said}.{end}"))).unwrap();
        let mut command = Command::new(program);
        command
            .args(["--stand-in", self.pipe.name()])
            .arg(std::env::current_exe().unwrap())
            .arg("--home")
            .arg(&self.folder)
            // No window opens on the PC that runs the tests, and no icon is put beside its clock.
            .args(["--no-browser", "--no-window"])
            .args(words)
            .stdin(Stdio::null())
            .stdout(file("out"))
            .stderr(file("err"))
            .creation_flags(NO_WINDOW);
        let child = command.spawn().unwrap();
        self.running.push((child, said));
    }

    /// Runs `ccomem` to its end, and gives its status and what it said after
    /// the line that every development build begins with.
    pub fn ccomem(&mut self, words: &[&str]) -> (i32, String) {
        self.program(CCOMEM, words);
        self.ended(words)
    }

    /// Starts one that goes on.
    pub fn start(&mut self, program: &str) {
        self.program(program, &["run"]);
    }

    /// Waits for the end of the program that was started last.
    pub fn ended(&mut self, words: &[&str]) -> (i32, String) {
        let started = Instant::now();
        let (mut child, said) = self.running.pop().unwrap();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if started.elapsed() > LONG {
                self.running.push((child, said));
                panic!("{words:?} did not end");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let read = |end: &str| {
            let file = self.folder.join(format!("{said}.{end}"));
            std::fs::read_to_string(file).unwrap()
        };
        assert_eq!(read("err"), "");
        let text = read("out");
        let rest = match text.split_once('\n') {
            Some((first, rest)) if first.starts_with("DEVELOPMENT BUILD") => rest.to_owned(),
            _ => text,
        };
        (status.code().unwrap(), rest)
    }

    /// Stops the program that was started last, which must end well and soon.
    pub fn stop(&mut self) -> String {
        let started = Instant::now();
        let stopped = self.ccomem(&["stop"]);
        assert_eq!(stopped, (0, String::from("CCOmem has stopped.\n")));
        let (status, said) = self.ended(&["run"]);
        assert!(started.elapsed() < Duration::from_secs(5), "it took long");
        assert_eq!(status, 0, "{said}");
        assert!(!self.folder.join("run.lock").exists());
        assert!(!self.folder.join("run.stop").exists());
        said
    }

    /// The bodies that the door got, each with a good signature.
    pub fn batches(&self) -> Vec<Value> {
        let door = self.server.door.lock().unwrap();
        assert_eq!(door.problems, [""; 0]);
        let bodies = door.batches.iter();
        bodies
            .map(|(.., body)| serde_json::from_slice(body).unwrap())
            .collect()
    }

    /// Connections to the pipe, to the site and to Home Assistant.
    pub fn connections(&self) -> (usize, usize, usize) {
        (
            self.pipe.clients(),
            self.server.door.lock().unwrap().connections,
            self.ha.connections.load(Ordering::SeqCst),
        )
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.folder.join("app.log")).unwrap_or_default()
    }

    /// That nothing of this test is left on the PC.
    pub fn finish(mut self) {
        assert!(self.running.is_empty(), "a program still runs");
        assert_eq!(self.home().running_app(), None);
        let name = self.key_name.clone();
        self.clean_up();
        assert!(Key::open(&name).unwrap().is_none());
        assert!(!self.folder.exists());
    }

    fn clean_up(&mut self) {
        for (mut child, _) in self.running.drain(..) {
            let _it_may_have_ended = child.kill().and_then(|()| child.wait().map(drop));
        }
        // One that `ccomem start` started is no child of this test.
        let home = self.home();
        if home.running_app().is_some() {
            let asked = home.ask_end();
            let started = Instant::now();
            while home.running_app().is_some() && started.elapsed() < LONG {
                std::thread::sleep(Duration::from_millis(20));
            }
            drop(asked);
        }
        let _may_be_gone = Key::delete(&self.key_name);
        let _may_not_be_there = std::fs::remove_dir_all(&self.folder);
    }
}

impl Drop for Pc {
    fn drop(&mut self) {
        self.clean_up();
    }
}

pub fn names(body: &Value) -> Vec<&str> {
    let characters = body["characters"].as_array().unwrap();
    characters
        .iter()
        .map(|one| one["name"].as_str().unwrap())
        .collect()
}

pub fn without_made(mut body: Value) -> Value {
    body.as_object_mut().unwrap().remove("made").unwrap();
    body
}
