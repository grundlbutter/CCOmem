//! Attacks on the app as a whole: hostile answers of a site, a person who
//! changes their mind at a bad moment, two runs at once, files that are in
//! use, and a flood at the listener. The web, the clock, the person and the
//! key are played by the test; the files are real.

mod common;

use ccomem_app::address::{site_address, upload_address, Address, Page};
use ccomem_app::commands::{self, Command};
use ccomem_app::door::SignedDoor;
use ccomem_app::listener::{Answer, Limits, Listener};
use ccomem_app::outside::{
    Browser, Clock, Console, Heard, KeyStore, Outside, PcKey, Stop, WindowsRandom,
};
use ccomem_app::proto::b64u_encode;
use ccomem_app::reader::{Book, Character, GameClient, Info, Reader, ReaderError, Readers};
use ccomem_app::send::Sender;
use ccomem_app::state::{Home, Link};
use ccomem_app::web::{Web, WebError};
use ccomem_win_user::{sha256, Error};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::Duration;

const NOW: u64 = 1_798_700_000;
const ALPHA: u64 = 1_000_001;
const BRAVO: u64 = 1_000_002;
const CODE: &str = "0123456789ABCDEF";
const SITE: &str = "https://example.com";

type Reply = Result<(u16, Vec<u8>), WebError>;
type Site = Box<dyn Fn(&Pc, &str, &[u8]) -> Reply>;

/// One request as it left the program.
struct Sent {
    second: u64,
    path: String,
    number: u64,
    signature: String,
    body: Vec<u8>,
}

/// A PC, the person in front of it, and the site as the test plays it.
struct Pc {
    folder: PathBuf,
    site: Site,
    running: Cell<Duration>,
    until: Cell<u64>,
    sent: RefCell<Vec<Sent>>,
    said: RefCell<Vec<String>>,
    opened: RefCell<Vec<String>>,
    typed: RefCell<VecDeque<&'static str>>,
    deleted: Cell<usize>,
    amount: Cell<u64>,
    changing: Cell<bool>,
    held: RefCell<Option<std::fs::File>>,
}

struct FakeKey;

impl PcKey for FakeKey {
    fn public(&self) -> [u8; 65] {
        [4; 65]
    }
    fn sign(&self, digest: &[u8; 32]) -> Result<[u8; 64], Error> {
        let mut signature = [9; 64];
        signature[..32].copy_from_slice(digest);
        Ok(signature)
    }
}

struct FakeReader(Book);

impl Reader for FakeReader {
    fn info(&mut self) -> Result<Info, ReaderError> {
        let rev = self.0.rev;
        Ok(Info { serial: 1, rev })
    }
    fn clients(&mut self) -> Result<Vec<GameClient>, ReaderError> {
        Ok(vec![])
    }
    fn book(&mut self) -> Result<Book, ReaderError> {
        Ok(self.0.clone())
    }
    fn skip(&mut self, _uid: u64) -> Result<(), ReaderError> {
        Ok(())
    }
    fn unskip(&mut self, _uid: u64) -> Result<(), ReaderError> {
        Ok(())
    }
}

fn ok(body: Value) -> Reply {
    Ok((200, body.to_string().into_bytes()))
}

fn good() -> Value {
    json!({"ok": true, "linked": true, "interval": 60, "skip": [], "players": false,
        "resend": "r-1", "program": {"min": "0.1.0", "latest": "0.1.0"}, "builds": {"serial": 1}})
}

fn good_but(key: &str, value: Value) -> Value {
    let mut answer = good();
    answer[key] = value;
    answer
}

impl Pc {
    fn new(site: impl Fn(&Pc, &str, &[u8]) -> Reply + 'static) -> Pc {
        let random = ccomem_win_user::random(8).unwrap();
        let random: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        Pc {
            folder: std::env::temp_dir().join(format!("ccomem-test-{random}")),
            site: Box::new(site),
            running: Cell::default(),
            until: Cell::new(u64::MAX),
            sent: RefCell::default(),
            said: RefCell::default(),
            opened: RefCell::default(),
            typed: RefCell::default(),
            deleted: Cell::new(0),
            amount: Cell::new(1),
            changing: Cell::new(false),
            held: RefCell::default(),
        }
    }

    /// The same, linked and agreed to the notice, with Alpha allowed and
    /// Bravo not asked about.
    fn linked(site: impl Fn(&Pc, &str, &[u8]) -> Reply + 'static) -> Pc {
        let pc = Pc::new(site);
        let site = site_address(SITE).unwrap();
        let link = Link {
            upload: upload_address(SITE, &site).unwrap(),
            site,
            site_name: String::from("Example"),
            key_name: String::from("ccomem-device-01234567"),
            key_id: b64u_encode(&sha256(&FakeKey.public()).unwrap()),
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
            met_all: true,
            other: Default::default(),
        };
        pc.home().save_link(&link).unwrap();
        pc.agree();
        pc
    }

    fn agree(&self) {
        let site = site_address(SITE).unwrap();
        common::set(&self.home(), "consent", common::agreed_to(site.host()));
    }

    fn home(&self) -> Home {
        Home::new(self.folder.clone())
    }

    fn outside(&self) -> Outside<'_> {
        Outside {
            web: self,
            ha_web: &common::NoHa,
            programs: &common::NoPrograms(false),
            clock: self,
            console: self,
            keys: self,
            browser: self,
            random: &WindowsRandom,
            readers: self,
            window: &common::NoWindow,
            stop: self,
        }
    }

    fn seconds(&self) -> u64 {
        self.running.get().as_secs()
    }

    fn book(&self) -> Book {
        let one = |uid, name: &str| Character {
            uid,
            name: name.to_owned(),
            level: 70,
            seen: NOW,
            sections: [(
                String::from("silver"),
                json!({"ts": NOW, "amount": self.amount.get()}),
            )]
            .into(),
        };
        Book {
            rev: 1,
            serial: 1,
            online: vec![ALPHA, BRAVO],
            characters: vec![one(ALPHA, "Alpha"), one(BRAVO, "Bravo")],
        }
    }

    fn command(&self, command: Command) -> bool {
        commands::run(command, &self.outside(), &self.home())
    }

    fn run(&self, until: u64) -> bool {
        self.until.set(until);
        self.command(Command::Run)
    }

    /// A sender of its own, as each run of the program has one.
    fn with_sender(&self, test: impl FnOnce(&mut Sender)) {
        let (outside, home) = (self.outside(), self.home());
        let link = home.link().unwrap().unwrap();
        let signed = SignedDoor::new(outside.web, outside.clock, &link.upload, &FakeKey).unwrap();
        test(&mut Sender::new(&outside, &home, signed));
    }

    /// The bodies of the batches, each with the second it left at.
    fn batches(&self) -> Vec<(u64, Value)> {
        let sent = self.sent.borrow();
        let batches = sent.iter().filter(|one| one.path == "/v1/batch");
        batches
            .map(|one| (one.second, serde_json::from_slice(&one.body).unwrap()))
            .collect()
    }

    fn choose(&self, uid: u64, send: bool) {
        let id = self.home().link().unwrap().unwrap().key_id;
        let change = |link: &mut Link| link.choose(uid, send);
        self.home().change_link(&id, change).unwrap().unwrap();
    }
}

impl Drop for Pc {
    fn drop(&mut self) {
        let _may_not_be_there = std::fs::remove_dir_all(&self.folder);
    }
}

impl Web for Pc {
    fn send(&self, _: &str, to: &Address, headers: &[(&str, &str)], body: &[u8]) -> Reply {
        assert_eq!(
            (to.secure(), to.host(), to.port()),
            (true, "example.com", 443)
        );
        let header = |name: &str| {
            let found = headers.iter().find(|(written, _)| *written == name);
            found.map_or("", |(_, value)| value).to_owned()
        };
        self.sent.borrow_mut().push(Sent {
            second: self.seconds(),
            path: to.path().to_owned(),
            number: header("X-CCOmem-Number").parse().unwrap_or(0),
            signature: header("X-CCOmem-Sig"),
            body: body.to_vec(),
        });
        (self.site)(self, to.path(), body)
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
        if self.changing.get() {
            self.amount.set(self.seconds() + 1);
        }
    }
}

impl Console for Pc {
    fn say(&self, text: &str) {
        self.said.borrow_mut().push(text.to_owned());
    }
    fn show(&self, _: &[u8]) {}
    fn hear(&self, most: Duration) -> Heard {
        // The code comes when the program asks for it, all else at the question.
        let next = self.typed.borrow().front().copied();
        let wanted = match next {
            Some(CODE) => "paste the code",
            _ => "Start? (yes/no)",
        };
        let asked = self
            .said
            .borrow()
            .last()
            .is_some_and(|said| said.contains(wanted));
        let line = asked.then(|| self.typed.borrow_mut().pop_front());
        match line.flatten() {
            Some(line) => Heard::Line(line.to_owned()),
            None => {
                self.wait(most);
                Heard::Nothing
            }
        }
    }

    fn hear_secret(&self, _most: Duration) -> Heard {
        panic!("no secret is asked for here");
    }

    fn attended(&self) -> bool {
        false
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
        self.deleted.set(self.deleted.get() + 1);
        Ok(true)
    }
}

impl Browser for Pc {
    fn open(&self, page: &Page) -> Result<(), Error> {
        self.opened.borrow_mut().push(page.address().to_owned());
        Ok(())
    }
}

impl Readers for Pc {
    fn connect(&self) -> Result<Box<dyn Reader>, ReaderError> {
        Ok(Box::new(FakeReader(self.book())))
    }
}

impl Stop for Pc {
    fn asked(&self) -> bool {
        self.seconds() >= self.until.get()
    }
}

/// A site that links whoever asks. `confirm` is its answer to the yes.
fn linking(account: String, confirm: Value) -> impl Fn(&Pc, &str, &[u8]) -> Reply {
    move |_, path, _| match path {
        "/.well-known/ccomem.json" => ok(json!({"format": 1, "name": "Example", "upload": SITE})),
        "/v1/link" => ok(json!({"ok": true, "state": "waiting", "account": account})),
        "/v1/link/confirm" => ok(confirm.clone()),
        "/v1/batch" => ok(good()),
        _ => ok(json!({"ok": true})),
    }
}

// ---- The narrowing rule ----

#[test]
fn no_hostile_answer_widens_anything() {
    let texts = [
        "",
        "[]",
        "null",
        "{",
        "{\"ok\":true}",
        "{\"ok\":false}",
        "{\"ok\":false,\"error\":\"clock\",\"now\":9007199254740991}",
        "{\"ok\":false,\"error\":\"clock\",\"now\":0}",
        "{\"ok\":false,\"error\":\"clock\",\"now\":-1}",
        "{\"ok\":false,\"error\":\"clock\",\"now\":1e400}",
        "{\"ok\":false,\"error\":\"number\",\"number\":1}",
        "{\"ok\":false,\"ok\":true,\"error\":\"number\"}",
        "{\"ok\":false,\"error\":\"slow-down\",\"retry_after\":0}",
        "{\"ok\":false,\"error\":\"slow-down\",\"retry_after\":9007199254740991}",
        "{\"ok\":false,\"error\":\"bad-request\",\"field\":\"../../a\"}",
        "{\"ok\":false,\"error\":\"too-large\"}",
        "{\"ok\":false,\"error\":\"time\"}",
        "{\"ok\":false,\"error\":\"try-later\"}",
    ];
    let mut bodies: Vec<Vec<u8>> = texts.iter().map(|text| text.as_bytes().to_vec()).collect();
    for (key, value) in [
        ("allowed", json!([BRAVO])),
        ("characters", json!([BRAVO])),
        ("interval", json!(0)),
        ("interval", json!(9_007_199_254_740_991u64)),
        ("interval", json!(18_446_744_073_709_551_615u64)),
        ("number", json!(9_007_199_254_740_991u64)),
        ("key", json!("")),
        ("upload", json!("https://down.example.com")),
        ("players", json!(true)),
        ("resend", json!("x")),
        ("resend", json!("../../x")),
        ("skip", json!([BRAVO, 0, 9_007_199_254_740_991u64])),
        ("program", json!({"min": "0", "latest": "9.9"})),
        ("builds", json!({"serial": 9_007_199_254_740_991u64})),
    ] {
        bodies.push(good_but(key, value).to_string().into_bytes());
    }
    let repeated = good()
        .to_string()
        .replace("{\"builds\"", "{\"skip\":[1],\"builds\"");
    bodies.push(repeated.into_bytes());
    bodies.push([b"[".repeat(60_000), b"]".repeat(3)].concat());
    for status in [200, 302, 400, 401, 403, 409, 413, 429, 500, 503] {
        for body in &bodies {
            let answer = body.clone();
            let pc = Pc::linked(move |_, _, _| Ok((status, answer.clone())));
            pc.changing.set(true);
            pc.run(400);
            let what = format!(
                "{status} {}",
                String::from_utf8_lossy(&body[..body.len().min(90)])
            );
            let sent = pc.sent.borrow();
            let mut last = (None, 7);
            for one in sent.iter() {
                assert_eq!(one.path, "/v1/batch", "{what}");
                let at = NOW * 1000 + one.second * 1000;
                assert!(one.number > last.1 && one.number < at + 1000, "{what}");
                let again = last
                    .0
                    .is_none_or(|before| one.second == before || one.second >= before + 60);
                assert!(again, "{what}");
                last = (Some(one.second), one.number);
            }
            for second in 0..400 {
                let tries = sent.iter().filter(|one| one.second == second).count();
                assert!(tries <= 3, "{what}");
            }
            for (_, batch) in pc.batches() {
                for one in batch["characters"].as_array().unwrap() {
                    assert_eq!(one["uid"], ALPHA, "{what}");
                }
            }
            assert_eq!(pc.deleted.get(), 0, "{what}");
            let link = pc.home().link().unwrap().unwrap();
            assert!(!link.allowed.contains(&BRAVO), "{what}");
            assert_eq!(link.upload.to_string(), SITE, "{what}");
        }
    }
}

/// PROTOCOL 5: a character is in a batch only if the person allowed it. A
/// site that is slow to answer and then says `clock` gets the batch a second
/// time, also when the person has said "never" in the meantime.
#[test]
fn a_never_between_two_tries_counts() {
    let pc = Pc::linked(|pc, _, _| {
        if pc.sent.borrow().len() > 1 {
            return ok(good());
        }
        pc.choose(ALPHA, false);
        let answer = json!({"ok": false, "error": "clock", "now": NOW + 1000});
        Ok((401, answer.to_string().into_bytes()))
    });
    pc.run(5);
    let batches = pc.batches();
    assert_eq!(batches[0].1["characters"][0]["uid"], ALPHA);
    for (_, batch) in &batches[1..] {
        assert_eq!(batch["characters"], json!([]), "sent after the never");
    }
}

/// PROTOCOL 6: `linked: false` stops the sending until the person links
/// again. A program that is started again, as at each sign-in, must know it.
#[test]
fn an_unlinked_pc_stays_silent_later() {
    let pc = Pc::linked(|_, _, _| ok(good_but("linked", json!(false))));
    assert!(!pc.run(100));
    assert_eq!(pc.batches().len(), 1);
    pc.wait(Duration::from_secs(600));
    pc.amount.set(2);
    pc.run(1200);
    assert_eq!(pc.batches().len(), 1, "a batch went after linked: false");
}

/// PROTOCOL 6: never send a skipped character again. Another program holds
/// the lock at the moment the site says so, for a little longer than the
/// program waits for it.
#[test]
fn a_skip_outlives_a_locked_file() {
    let pc = Pc::linked(|pc, _, _| {
        if pc.batches().len() > 1 {
            return ok(good());
        }
        let mut lock = std::fs::File::options();
        lock.write(true).create(true).truncate(false).share_mode(0);
        *pc.held.borrow_mut() = Some(lock.open(pc.folder.join("link.lock")).unwrap());
        ok(good_but("skip", json!([ALPHA])))
    });
    pc.with_sender(|sender| {
        let _skipped = sender.send(&pc.book()).unwrap();
        assert!(pc
            .said
            .borrow()
            .iter()
            .any(|said| said.contains("link.json")));
        // The other program lets go of the file again.
        pc.held.borrow_mut().take();
        pc.wait(Duration::from_secs(120));
        let _nothing_more = sender.send(&pc.book());
    });
    assert_eq!(pc.batches().len(), 1, "a skipped character was sent again");
}

/// PROTOCOL 5 and DECISIONS D6: at most one batch a minute, and one running
/// app per Windows account.
#[test]
fn two_runs_share_one_minute() {
    let pc = Pc::linked(|_, _, _| ok(good()));
    pc.with_sender(|one| {
        pc.with_sender(|other| {
            one.send(&pc.book()).unwrap();
            pc.amount.set(2);
            pc.wait(Duration::from_secs(1));
            other.send(&pc.book()).unwrap();
        });
    });
    assert_eq!(pc.batches().len(), 1);
}

/// PROTOCOL 6: `interval` is waited for between batches, however often the
/// program is started.
#[test]
fn a_long_interval_outlives_a_restart() {
    let pc = Pc::linked(|_, _, _| ok(good_but("interval", json!(6 * 3600))));
    pc.run(10);
    pc.wait(Duration::from_secs(3700));
    pc.amount.set(2);
    pc.run(3800);
    assert_eq!(pc.batches().len(), 1);
}

/// PROTOCOL 3.10: unlinking removes what is kept, also while a batch is on
/// its way.
#[test]
fn unlinking_during_a_batch_is_whole() {
    let pc = Pc::linked(|pc, path, _| {
        if path == "/v1/batch" {
            assert!(pc.command(Command::Unlink));
            return ok(good());
        }
        ok(json!({"ok": true}))
    });
    pc.run(5);
    assert!(!pc.folder.join("link.json").exists());
    assert!(!pc.folder.join("sent").exists());
    assert!(!pc.folder.join("last.json").exists(), "last.json came back");
}

#[test]
fn a_killed_program_takes_a_higher_number() {
    let pc = Pc::linked(|pc, _, _| {
        assert!(pc.sent.borrow().len() > 1, "killed here");
        ok(good())
    });
    let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pc.run(5)));
    assert!(killed.is_err());
    // The clock was set back in the meantime: only the file knows the number.
    let first = pc.sent.borrow()[0].number;
    assert_eq!(pc.home().link().unwrap().unwrap().number, first);
    pc.run(5);
    assert!(pc.sent.borrow()[1].number > first);
}

// ---- Linking ----

/// DESIGN 4.1 and DECISIONS D10: the notice comes before the link.
#[test]
fn no_link_before_the_notice() {
    let pc = Pc::new(linking(String::from("alpha"), good()));
    pc.typed.borrow_mut().extend([CODE, "yes"]);
    pc.command(Command::Link {
        site: Some(site_address(SITE).unwrap()),
    });
    let paths: Vec<String> = pc
        .sent
        .borrow()
        .iter()
        .map(|one| one.path.clone())
        .collect();
    assert_eq!(paths, [""; 0]);
}

/// PROTOCOL 6: a good answer to `confirm` holds standing instructions too.
#[test]
fn a_confirmation_instructs_too() {
    let versions = json!({"min": "99.0.0", "latest": "99.0.0"});
    let pc = Pc::new(linking(
        String::from("alpha"),
        good_but("program", versions),
    ));
    pc.agree();
    pc.typed.borrow_mut().extend([CODE, "yes"]);
    assert!(pc.command(Command::Link {
        site: Some(site_address(SITE).unwrap())
    }));
    pc.choose(ALPHA, true);
    pc.run(pc.seconds() + 5);
    assert_eq!(
        pc.batches().len(),
        0,
        "sent by a version below the least one"
    );
}

#[test]
fn linking_shows_no_secret_and_no_odd_name() {
    let name = format!("al\u{202e}\u{7}\r\n\u{1b}[2Jpha{}", "a".repeat(10_000));
    let pc = Pc::new(linking(name, good()));
    pc.agree();
    let mut backs = Vec::new();
    for _ in 0..2 {
        pc.typed.borrow_mut().extend([CODE, "yes"]);
        assert!(pc.command(Command::Link {
            site: Some(site_address(SITE).unwrap())
        }));
        let opened = pc.opened.borrow_mut().split_off(0);
        assert_eq!(opened.len(), 2);
        let value = |address: &str, key: &str| {
            let (_, rest) = address.split_once(&format!("&{key}=")).unwrap();
            rest.split('&').next().unwrap().to_owned()
        };
        assert!(opened[1].starts_with("https://example.com/link/back#v=1&key="));
        let back = value(&opened[1], "back");
        let mut secrets = vec![back.clone(), value(&opened[0], "state"), CODE.to_owned()];
        secrets.push(value(&opened[0], "path"));
        let signatures = pc.sent.borrow();
        secrets.extend(signatures.iter().map(|one| one.signature.clone()));
        let mut seen = pc.said.borrow().join("\n");
        for entry in std::fs::read_dir(&pc.folder).unwrap() {
            seen += &std::fs::read_to_string(entry.unwrap().path()).unwrap_or_default();
        }
        for secret in secrets.iter().filter(|secret| !secret.is_empty()) {
            assert!(!seen.contains(secret));
        }
        backs.push(back);
        drop(signatures);
        assert!(pc.command(Command::Unlink));
    }
    assert_ne!(backs[0], backs[1]);
    let said = pc.said.borrow();
    let question = said
        .iter()
        .find(|said| said.contains("Start? (yes/no)"))
        .unwrap();
    assert!(
        question.len() < 200 && !question.contains(|c: char| c.is_control() || c == '\u{202e}')
    );
}

/// What a person reads is one plain sentence.
#[test]
fn no_sentence_has_a_hole_in_it() {
    let site = linking(String::from("alpha"), json!({"ok": true}));
    let pc = Pc::new(move |pc, path, body| match path {
        "/v1/link/undo" => Err(WebError::TooLarge),
        _ => site(pc, path, body),
    });
    pc.agree();
    pc.typed.borrow_mut().extend([CODE, "yes"]);
    assert!(!pc.command(Command::Link {
        site: Some(site_address(SITE).unwrap())
    }));
    for said in pc.said.borrow().iter() {
        assert!(!said.contains("  "), "{said:?}");
    }
}

#[test]
fn idle_connections_keep_nobody_out() {
    let listener = Listener::start("path", "state", Limits::default()).unwrap();
    let port = listener.port();
    let idle = || TcpStream::connect(("127.0.0.1", port));
    let mut flood: Vec<_> = (0..150).filter_map(|_| idle().ok()).collect();
    let mut browser = idle().unwrap();
    let request =
        format!("GET /cb/path?code={CODE}&state=state HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    browser.write_all(request.as_bytes()).unwrap();
    flood.extend((0..30).filter_map(|_| idle().ok()));
    let started = std::time::Instant::now();
    while listener.code().is_none() && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(listener.code(), Some(CODE));
    assert!(listener.answer(Answer::Failed));
    let mut answer = String::new();
    browser.read_to_string(&mut answer).unwrap();
    assert!(answer.contains("Linking did not work"));
}
