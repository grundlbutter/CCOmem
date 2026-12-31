//! Sending from end to end: the run loop, the batches and the commands that
//! show them. The test plays the reader, the person and the site's door. The
//! requests, the files and the key are real; the clock runs only when the
//! program waits, so hours take no time.

mod common;

use ccomem_app::address::{site_address, upload_address, Page};
use ccomem_app::commands::{self, Command};
use ccomem_app::door::SignedDoor;
use ccomem_app::outside::{
    Browser, Clock, Console, Heard, KeyStore, Outside, PcKey, Stop, WindowsKeys, WindowsRandom,
};
use ccomem_app::proto::b64u_encode;
use ccomem_app::reader::{Book, Character, GameClient, Info, Reader, ReaderError, Readers};
use ccomem_app::send::{End, Sender};
use ccomem_app::state::{Choice, Home, Link};
use ccomem_app::web::WinHttp;
use ccomem_win_user::{sha256, Error, PipeError};
use common::{agreed_to, random_text, set, NoHa, NoWindow, Server, NOW};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const ALPHA: u64 = 1_000_001;
const BRAVO: u64 = 1_000_002;
const CHARLIE: u64 = 1_000_003;

const AWAY: ReaderError = ReaderError::Pipe(PipeError::Away);

/// What the reader has, and what was asked of it.
struct Has {
    /// Why it gives no answer, if it gives none.
    error: Option<ReaderError>,
    book: Book,
    connects: usize,
    books: usize,
    /// The ids after `skip` and `unskip`.
    skipped: Vec<u64>,
    unskipped: Vec<u64>,
}

struct FakeReader(Rc<RefCell<Has>>);

impl FakeReader {
    fn or_error<T>(&self, answer: T) -> Result<T, ReaderError> {
        self.0.borrow().error.map_or(Ok(answer), Err)
    }
}

impl Reader for FakeReader {
    fn info(&mut self) -> Result<Info, ReaderError> {
        let rev = self.0.borrow().book.rev;
        self.or_error(Info { serial: 1, rev })
    }

    fn clients(&mut self) -> Result<Vec<GameClient>, ReaderError> {
        let client = |known, character| GameClient { known, character };
        self.or_error(vec![client(true, Some(ALPHA)), client(false, None)])
    }

    fn book(&mut self) -> Result<Book, ReaderError> {
        self.0.borrow_mut().books += 1;
        let book = self.0.borrow().book.clone();
        self.or_error(book)
    }

    fn skip(&mut self, uid: u64) -> Result<(), ReaderError> {
        self.or_error(())?;
        let mut has = self.0.borrow_mut();
        has.skipped.push(uid);
        has.book.characters.retain(|one| one.uid != uid);
        has.book.rev += 1;
        Ok(())
    }

    fn unskip(&mut self, uid: u64) -> Result<(), ReaderError> {
        self.or_error(())?;
        self.0.borrow_mut().unskipped.push(uid);
        Ok(())
    }
}

/// Something that happens at a moment of the run.
type Event<'a> = (u64, Box<dyn Fn(&Pc) + 'a>);

/// A linked PC with the person in front of it.
struct Pc {
    server: Option<Server>,
    folder: PathBuf,
    key_name: String,
    running: Cell<Duration>,
    /// The second at which the person presses Ctrl+C.
    until: Cell<u64>,
    said: RefCell<Vec<String>>,
    typed: RefCell<VecDeque<&'static str>>,
    shown: RefCell<Vec<u8>>,
    has: Rc<RefCell<Has>>,
    events: RefCell<Vec<Event<'static>>>,
}

fn silver(amount: u64) -> Value {
    json!({"ts": NOW, "amount": amount})
}

fn character(uid: u64, name: &str, amount: u64) -> Character {
    let bag = json!({"ts": NOW, "items": []});
    let sections = [("silver", silver(amount)), ("bag", bag)];
    Character {
        uid,
        name: name.to_owned(),
        level: 70,
        seen: NOW,
        sections: sections.map(|(name, of)| (name.to_owned(), of)).into(),
    }
}

impl Pc {
    /// A PC that is linked, whose person agreed to the notice and allowed
    /// Alpha. The reader knows Alpha, and Alpha is in the game.
    fn new() -> Pc {
        let folder = std::env::temp_dir().join(format!("ccomem-test-{}", random_text()));
        let hex = &random_text()[..8];
        let server = Server::start(folder.join("link.json"));
        let mut pc = Pc {
            server: None,
            folder,
            key_name: format!("ccomem-device-{hex}"),
            running: Cell::default(),
            until: Cell::new(3000),
            said: RefCell::default(),
            typed: RefCell::default(),
            shown: RefCell::default(),
            has: Rc::new(RefCell::new(Has {
                error: None,
                book: Book {
                    rev: 1,
                    serial: 1,
                    online: vec![ALPHA],
                    characters: vec![character(ALPHA, "Alpha", 5)],
                },
                connects: 0,
                books: 0,
                skipped: vec![],
                unskipped: vec![],
            })),
            events: RefCell::default(),
        };
        let key = pc.create(&pc.key_name).unwrap();
        let key_id = b64u_encode(&sha256(&key.public()).unwrap());
        let mut door = server.door.lock().unwrap();
        door.public = Some(key.public());
        door.approved = Some(key_id.clone());
        door.linked = true;
        let site = site_address(&format!("http://127.0.0.1:{}", door.port)).unwrap();
        drop(door);
        pc.server = Some(server);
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
            other: Default::default(),
        };
        pc.home().save_link(&link).unwrap();
        pc.answer_notice(agreed_to(site.host()));
        pc
    }

    fn answer_notice(&self, answer: Value) {
        set(&self.home(), "consent", answer);
    }

    fn home(&self) -> Home {
        Home::new(self.folder.clone())
    }

    fn link(&self) -> Link {
        self.home().link().unwrap().unwrap()
    }

    /// Changes the kept link as another command would.
    fn change(&self, change: impl FnOnce(&mut Link)) {
        let id = self.link().key_id;
        self.home().change_link(&id, change).unwrap().unwrap();
    }

    fn outside(&self) -> Outside<'_> {
        Outside {
            web: &WinHttp,
            ha_web: &NoHa,
            clock: self,
            console: self,
            keys: self,
            browser: self,
            random: &WindowsRandom,
            readers: self,
            window: &NoWindow,
            stop: self,
        }
    }

    fn door(&self) -> std::sync::MutexGuard<'_, common::Door> {
        self.server.as_ref().unwrap().door.lock().unwrap()
    }

    /// What the door answers to the next batch, instead of the good answer.
    fn instead(&self, status: u16, answer: Value) {
        let one = ("/v1/batch", status, answer);
        self.door().instead.push_back(one);
    }

    fn at(&self, second: u64, event: impl Fn(&Pc) + 'static) {
        self.events.borrow_mut().push((second, Box::new(event)));
    }

    fn command(&self, command: Command) -> bool {
        commands::run(command, &self.outside(), &self.home())
    }

    /// Runs `ccomem run` until this second.
    fn run(&self, until: u64) -> bool {
        self.until.set(until);
        self.command(Command::Run)
    }

    fn has_key(&self) -> bool {
        let key = WindowsKeys.open(&test_name(&self.key_name));
        key.unwrap().is_some()
    }

    /// Gives a sender to a test that calls it by hand.
    fn with_sender(&self, test: impl FnOnce(&mut Sender)) {
        let (outside, home, link) = (self.outside(), self.home(), self.link());
        let key = KeyStore::open(self, &link.key_name).unwrap().unwrap();
        let signed = SignedDoor::new(outside.web, outside.clock, &link.upload, &*key).unwrap();
        test(&mut Sender::new(&outside, &home, signed));
    }

    fn book(&self) -> Book {
        self.has.borrow().book.clone()
    }

    fn set_silver(&self, amount: u64) {
        let book = &mut self.has.borrow_mut().book;
        let sections = &mut book.characters[0].sections;
        sections.insert(String::from("silver"), silver(amount));
        book.rev += 1;
    }

    /// The bodies the door got. Nothing was wrong with any request.
    fn bodies(&self) -> Vec<Value> {
        let door = self.door();
        assert_eq!(door.problems, [""; 0]);
        let bodies = door.batches.iter();
        bodies
            .map(|(.., body)| serde_json::from_slice(body).unwrap())
            .collect()
    }

    /// The second of each request with a batch, counted from the start.
    fn times(&self) -> Vec<u64> {
        let door = self.door();
        assert_eq!(door.problems, [""; 0]);
        door.batches.iter().map(|(time, ..)| time - NOW).collect()
    }

    fn said(&self, text: &str) -> usize {
        let said = self.said.borrow();
        said.iter().filter(|said| said.contains(text)).count()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.folder.join("app.log")).unwrap_or_default()
    }

    fn wait_seconds(&self, seconds: u64) {
        self.wait(Duration::from_secs(seconds));
    }
}

impl Drop for Pc {
    fn drop(&mut self) {
        self.server.take();
        let _may_be_gone = WindowsKeys.delete(&test_name(&self.key_name));
        let _may_not_be_there = std::fs::remove_dir_all(&self.folder);
    }
}

/// The name that a key of the program has in the key store of the tests.
fn test_name(name: &str) -> String {
    name.replace("ccomem-device-", "ccomem-test-")
}

impl KeyStore for Pc {
    fn create(&self, name: &str) -> Result<Box<dyn PcKey>, Error> {
        WindowsKeys.create(&test_name(name))
    }

    fn open(&self, name: &str) -> Result<Option<Box<dyn PcKey>>, Error> {
        WindowsKeys.open(&test_name(name))
    }

    fn delete(&self, _name: &str) -> Result<bool, Error> {
        panic!("sending never deletes a key");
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
        let now = self.running.get().as_secs();
        let (due, later) = self
            .events
            .take()
            .into_iter()
            .partition(|(at, _)| *at <= now);
        *self.events.borrow_mut() = later;
        let due: Vec<Event> = due;
        due.iter().for_each(|(_, event)| event(self));
    }
}

impl Stop for Pc {
    fn asked(&self) -> bool {
        self.running.get().as_secs() >= self.until.get()
    }
}

impl Console for Pc {
    fn say(&self, text: &str) {
        self.said.borrow_mut().push(text.to_owned());
    }

    fn show(&self, bytes: &[u8]) {
        self.shown.borrow_mut().extend_from_slice(bytes);
    }

    fn hear(&self, _most: Duration) -> Heard {
        let typed = self.typed.borrow_mut().pop_front();
        typed.map_or(Heard::Closed, |line| Heard::Line(line.to_owned()))
    }

    fn hear_secret(&self, _most: Duration) -> Heard {
        panic!("no secret is asked for here");
    }

    fn attended(&self) -> bool {
        false
    }
}

impl Browser for Pc {
    fn open(&self, _page: &Page) -> Result<(), Error> {
        panic!("sending opens no browser");
    }
}

impl Readers for Pc {
    fn connect(&self) -> Result<Box<dyn Reader>, ReaderError> {
        self.has.borrow_mut().connects += 1;
        let reader = FakeReader(Rc::clone(&self.has));
        reader.or_error(())?;
        Ok(Box::new(reader))
    }
}

fn no(error: &str) -> Value {
    json!({"ok": false, "error": error})
}

// ---- The run loop ----

#[test]
fn at_most_one_batch_a_minute_goes() {
    let pc = Pc::new();
    for second in (5..600).step_by(5) {
        pc.at(second, move |pc| pc.set_silver(second));
    }
    assert!(pc.run(600));
    assert_eq!(pc.times(), (0..600).step_by(60).collect::<Vec<u64>>());
    let bodies = pc.bodies();
    assert_eq!(bodies[0]["full"], json!(true));
    for body in &bodies[1..] {
        assert_eq!(body["full"], json!(false));
        let sections = body["characters"][0]["sections"].as_object().unwrap();
        assert_eq!(sections.keys().collect::<Vec<_>>(), ["silver"]);
    }
    assert_eq!(pc.said.borrow().last().unwrap(), "Ended.");
    // The last ten are kept, and the lock is gone.
    assert_eq!(pc.home().sent_numbers().len(), 10);
    assert!(!pc.folder.join("link.lock").exists());
}

#[test]
fn a_start_sends_once_even_without_news() {
    let pc = Pc::new();
    assert!(pc.run(600));
    assert_eq!(pc.times(), [0]);
    assert_eq!(pc.has.borrow().books, 1);
    // Started again: one batch with nothing in it.
    assert!(pc.run(1200));
    let bodies = pc.bodies();
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[1]["characters"], json!([]));
    // Started again at once, it still keeps to one batch a minute.
    pc.set_silver(6);
    assert!(pc.run(1210));
    pc.set_silver(7);
    assert!(pc.run(1300));
    assert_eq!(pc.times(), [0, 600, 1200, 1260]);
}

#[test]
fn without_a_yes_no_pipe_is_opened() {
    let pc = Pc::new();
    let mut no = agreed_to("127.0.0.1");
    no["agreed"] = json!(false);
    for answer in [json!(null), no, agreed_to("example.com")] {
        pc.answer_notice(answer);
        assert!(!pc.run(600));
    }
    assert_eq!(pc.said("Read the notice first: ccomem consent"), 3);
    assert_eq!(pc.has.borrow().connects, 0);
    assert!(pc.times().is_empty());
    assert_eq!(pc.running.get(), Duration::ZERO);
}

#[test]
fn a_yes_that_is_taken_back_ends_the_run() {
    let pc = Pc::new();
    pc.at(30, |pc| {
        pc.answer_notice(json!({"agreed": false}));
        pc.set_silver(6);
    });
    assert!(!pc.run(600));
    assert_eq!(pc.times(), [0]);
    assert_eq!(pc.said("do not agree to the notice any more"), 1);
}

#[test]
fn a_run_needs_a_link_and_its_key() {
    let pc = Pc::new();
    pc.home()
        .save_link(&{
            let mut link = pc.link();
            link.key_id = b64u_encode(&[7; 32]);
            link
        })
        .unwrap();
    assert!(!pc.run(600));
    WindowsKeys.delete(&test_name(&pc.key_name)).unwrap();
    assert!(!pc.run(600));
    assert_eq!(pc.said("The key of this link is not on this PC"), 2);
    let site = pc.link().site;
    pc.home().remove_link().unwrap();
    pc.home().save_site(&site).unwrap();
    assert!(!pc.run(600));
    assert_eq!(pc.said("This PC is not linked"), 1);
    assert_eq!(pc.has.borrow().connects, 0);
}

#[test]
fn the_reader_goes_away_and_comes_back() {
    let pc = Pc::new();
    pc.has.borrow_mut().error = Some(AWAY);
    pc.at(100, |pc| pc.has.borrow_mut().error = None);
    pc.at(200, |pc| {
        pc.has.borrow_mut().error = Some(ReaderError::Pipe(PipeError::Closed));
    });
    // The new reader counts from the beginning, and may stand at the same number.
    pc.at(300, |pc| {
        pc.set_silver(9);
        let mut has = pc.has.borrow_mut();
        has.book.rev = 1;
        has.error = None;
    });
    assert!(pc.run(500));
    // Looked for every 15 s, and said once each time it went.
    assert_eq!(pc.times(), [105, 310]);
    assert_eq!(pc.said("Waiting for the reader"), 2);
    assert_eq!(pc.said("the reader does not run"), 1);
    assert_eq!(pc.said("The reader is there."), 2);
    assert!(pc.log().contains(" reader away 0\n"));
}

#[test]
fn a_stranger_in_the_readers_place() {
    let pc = Pc::new();
    pc.has.borrow_mut().error = Some(ReaderError::Pipe(PipeError::Stranger));
    assert!(pc.run(100));
    assert_eq!(pc.said("another program answered in the reader's place"), 1);
    assert!(pc.times().is_empty());
}

#[test]
fn a_silent_door_is_asked_less_and_less() {
    let pc = Pc::new();
    for _ in 0..7 {
        pc.instead(503, no("try-later"));
    }
    assert!(pc.run(3500));
    let times = pc.times();
    let waits: Vec<u64> = times.windows(2).map(|two| two[1] - two[0]).collect();
    let minutes = [1, 2, 4, 8, 15, 15].map(|minutes| minutes * 60);
    assert_eq!(waits, minutes);
    assert_eq!(pc.said("It is tried again"), 1);
}

#[test]
fn nothing_is_kept_of_a_try_without_a_door() {
    let mut pc = Pc::new();
    pc.server.take();
    assert!(pc.run(100));
    assert_eq!(pc.said("Nothing could be sent"), 1);
    assert!(pc.home().sent_numbers().is_empty());
    // The number was used up all the same.
    assert!(pc.link().number >= NOW * 1000);
}

#[test]
fn new_characters_wait_for_an_answer() {
    let pc = Pc::new();
    let bravo = character(BRAVO, "Bravo", 1);
    pc.has.borrow_mut().book.characters.push(bravo);
    pc.at(100, |pc| pc.change(|link| link.choose(BRAVO, true)));
    assert!(pc.run(300));
    assert_eq!(pc.said("1 character waits for your answer"), 1);
    let bodies = pc.bodies();
    assert_eq!(bodies.len(), 2);
    assert!(!bodies[0].to_string().contains("Bravo"));
    let names = |body: &Value| body["characters"][0]["name"].clone();
    assert_eq!(
        (names(&bodies[0]), names(&bodies[1])),
        (json!("Alpha"), json!("Bravo"))
    );
    // The run kept what the other command had written.
    assert_eq!(pc.link().allowed, [ALPHA, BRAVO]);
}

#[test]
fn a_run_ends_when_the_link_is_gone() {
    let pc = Pc::new();
    pc.at(70, |pc| {
        pc.home().remove_link().unwrap();
        pc.set_silver(6);
    });
    assert!(!pc.run(600));
    assert_eq!(pc.times(), [0]);
    assert_eq!(pc.home().link(), Ok(None));
}

#[test]
fn a_skipped_character_is_dropped() {
    let pc = Pc::new();
    let bravo = character(BRAVO, "Bravo", 1);
    pc.has.borrow_mut().book.characters.push(bravo.clone());
    pc.change(|link| link.choose(BRAVO, true));
    pc.door().standing["skip"] = json!([BRAVO]);
    // The reader forgets that it should skip it, and so has it again.
    pc.at(200, move |pc| {
        let book = &mut pc.has.borrow_mut().book;
        book.characters.push(bravo.clone());
        book.rev += 1;
    });
    pc.at(210, |pc| pc.set_silver(6));
    assert!(pc.run(600));
    assert_eq!(pc.link().choice(BRAVO), Choice::Skipped);
    assert_eq!(pc.has.borrow().skipped[..2], [BRAVO, BRAVO]);
    let bodies = pc.bodies();
    assert!(bodies[0].to_string().contains("Bravo"));
    assert!(!bodies[1].to_string().contains("Bravo"));
    let last = pc.home().last(&pc.link().key_id).unwrap();
    assert!(last.accepted.contains_key(&ALPHA) && !last.accepted.contains_key(&BRAVO));
}

// ---- The answers of the door ----

/// A status with its answers one after the other, whether the run goes on,
/// the seconds of all tries, and what is said.
type Row = (u16, Vec<Value>, bool, Vec<u64>, &'static str);

#[test]
fn every_refusal_does_what_the_table_says() {
    let now = json!({"ok": false, "error": "clock", "now": NOW});
    let field = json!({"ok": false, "error": "bad-request", "field": "bag"});
    let slow = json!({"ok": false, "error": "slow-down", "retry_after": 300});
    let table: [Row; 12] = [
        (
            400,
            vec![field],
            true,
            vec![0],
            "could not take a batch (\"bag\")",
        ),
        (400, vec![no("time")], true, vec![0, 60], "clock is ahead"),
        (
            401,
            vec![now.clone()],
            true,
            vec![0, 0],
            "characters in it: 1",
        ),
        (
            401,
            vec![now.clone(), now],
            true,
            vec![0, 0, 60],
            "do not agree",
        ),
        (
            401,
            vec![no("signature")],
            false,
            vec![0],
            "no longer linked",
        ),
        (
            401,
            vec![no("unknown-key")],
            false,
            vec![0],
            "no longer linked",
        ),
        (
            403,
            vec![no("not-confirmed")],
            false,
            vec![0],
            "never finished",
        ),
        (
            409,
            vec![no("number")],
            true,
            vec![0, 0],
            "characters in it: 1",
        ),
        (
            409,
            vec![no("number"), no("number")],
            false,
            vec![0, 0],
            "out of step",
        ),
        (413, vec![no("too-large")], true, vec![0], "too large"),
        (429, vec![slow], true, vec![0, 300], "fewer batches"),
        (503, vec![no("try-later")], true, vec![0, 60], "tried again"),
    ];
    for (status, answers, goes_on, times, text) in table {
        let pc = Pc::new();
        for answer in answers {
            pc.instead(status, answer);
        }
        assert_eq!(pc.run(600), goes_on, "{text}");
        assert_eq!(pc.times(), times, "{text}");
        assert_eq!(pc.said(text), 1, "{text}");
        // The numbers rose, and the key and the link are still there.
        assert!(pc.has_key());
        assert_eq!(pc.link().allowed, [ALPHA]);
        if !goes_on {
            // What ended the sending still holds when the program starts again.
            pc.set_silver(6);
            assert!(!pc.run(1200));
            assert_eq!(pc.times(), times, "{text}");
            assert_eq!(pc.said(text), 2, "{text}");
        }
    }
}

#[test]
fn a_refused_batch_goes_when_it_changes() {
    let pc = Pc::new();
    let field = "\u{1b}[31m";
    pc.instead(
        400,
        json!({"ok": false, "error": "bad-request", "field": field}),
    );
    pc.at(200, |pc| pc.set_silver(6));
    assert!(pc.run(600));
    let bodies = pc.bodies();
    assert_eq!(pc.times(), [0, 200]);
    let sections = json!({"silver": silver(6)});
    assert_eq!(bodies[1]["characters"][0]["sections"], sections);
    // Only the program's own words reach the log.
    assert!(pc.log().contains(" bad-request (another field) 0\n"));
    assert!(!pc.log().contains('\u{1b}') && pc.said(field) == 0);

    let pc = Pc::new();
    let known = json!({"ok": false, "error": "bad-request", "field": "max_dura"});
    pc.instead(400, known);
    assert!(pc.run(60));
    assert!(pc.log().contains(" bad-request max_dura 0\n"));
}

#[test]
fn a_wrong_clock_is_corrected() {
    let pc = Pc::new();
    pc.door().ahead = 5000;
    pc.at(60, |pc| pc.set_silver(6));
    assert!(pc.run(100));
    let bodies = pc.bodies();
    let made: Vec<u64> = bodies
        .iter()
        .map(|body| body["made"].as_u64().unwrap() - NOW)
        .collect();
    // The difference is kept, so the next batch is right at once.
    assert_eq!(made, [0, 5000, 5060]);
    assert_eq!(pc.times(), made);
    for body in &bodies[..2] {
        let alpha = &body["characters"][0];
        assert_eq!(alpha["seen"], json!(NOW));
        assert_eq!(alpha["sections"]["silver"]["ts"], json!(NOW));
    }
    // The numbers come from this PC's own clock.
    assert!(pc.link().number < (NOW + 100) * 1000);
}

#[test]
fn an_answer_beyond_its_sizes_is_void() {
    let pc = Pc::new();
    let good = pc.door().standing.clone();
    let with = |key: &str, value: Value| {
        let mut answer = good.clone();
        answer[key] = value;
        answer
    };
    let ids: Vec<u64> = (ALPHA..ALPHA + 65).collect();
    for odd in [
        with("more", json!("x".repeat(70 * 1024))),
        with("skip", json!(ids)),
        with("resend", json!("r".repeat(65))),
        with("interval", json!("60")),
        json!([]),
        no("no-such-word"),
    ] {
        let pc = Pc::new();
        let before = pc.link();
        pc.instead(200, odd);
        assert!(pc.run(30));
        let mut after = pc.link();
        assert!(after.number > before.number);
        after.number = before.number;
        assert_eq!(after, before);
        let last = pc.home().last(&before.key_id).unwrap();
        assert!(last.accepted.is_empty());
        assert!(pc.has.borrow().skipped.is_empty());
        assert_eq!(pc.times(), [0]);
        // It counts as "try later": the same batch goes again after a minute.
        assert!(pc.run(90));
        assert_eq!(pc.times(), [0, 60]);
    }
}

#[test]
fn no_answer_makes_the_program_send_more() {
    let pc = Pc::new();
    let before = pc.link();
    let has = &pc.has;
    has.borrow_mut().book.characters.extend([
        character(BRAVO, "Bravo", 1),
        character(CHARLIE, "Charlie", 2),
    ]);
    pc.change(|link| {
        link.choose(BRAVO, false);
        link.remember_skip(&[CHARLIE]);
    });
    // Everything that a false answer could try.
    let mut wild = pc.door().standing.clone();
    for (key, value) in [
        ("interval", json!(0)),
        ("players", json!(true)),
        ("allowed", json!([BRAVO, CHARLIE])),
        ("unskip", json!([CHARLIE])),
        ("number", json!(9_000_000_000_000_000u64)),
        ("now", json!(NOW + 1_000_000)),
        ("upload", json!("https://example.com")),
        ("site", json!("https://example.com")),
        ("delete", json!(true)),
    ] {
        wild[key] = value;
    }
    pc.door().standing = wild;
    let slow = json!({"ok": false, "error": "slow-down", "retry_after": 0});
    pc.instead(429, slow);
    for second in (5..300).step_by(5) {
        pc.at(second, move |pc| pc.set_silver(second));
    }
    assert!(pc.run(300));
    // Not faster, nobody else, and nothing of other players.
    assert_eq!(pc.times(), [0, 60, 120, 180, 240]);
    for body in pc.bodies() {
        let text = body.to_string();
        assert!(!text.contains("Bravo") && !text.contains("Charlie"));
        assert!(!text.contains("sightings"));
    }
    let after = pc.link();
    assert!(after.number < (NOW + 300) * 1000);
    assert_eq!((after.site, after.upload), (before.site, before.upload));
    assert_eq!((after.allowed, after.refused), (vec![ALPHA], vec![BRAVO]));
    assert_eq!(after.skip, [CHARLIE]);
    assert!(!after.sightings);
    assert!(pc.has_key());
}

#[test]
fn the_door_can_end_the_sending() {
    let pc = Pc::new();
    pc.door().standing["linked"] = json!(false);
    assert!(!pc.run(600));
    assert_eq!(pc.said("no longer linked"), 1);
    assert_eq!(pc.times(), [0]);
    assert!(pc.has_key());

    let pc = Pc::new();
    pc.door().standing["program"]["min"] = json!("99.0");
    assert!(!pc.run(600));
    assert_eq!(pc.said("does not take data from this version"), 1);
    assert_eq!(pc.times(), [0]);
}

#[test]
fn a_new_token_makes_the_next_batch_full() {
    let pc = Pc::new();
    pc.at(30, |pc| {
        pc.door().standing["resend"] = json!("r-2");
        pc.set_silver(6);
    });
    assert!(pc.run(600));
    let full = |body: &Value| body["full"].clone();
    let bodies = pc.bodies();
    let fulls: Vec<Value> = bodies.iter().map(full).collect();
    // The first tells everything, the second what changed, the third all of it again.
    assert_eq!(fulls, [json!(true), json!(false), json!(true)]);
    assert_eq!(pc.link().resend, "r-2");
}

#[test]
fn a_longer_interval_is_kept_to() {
    let pc = Pc::new();
    pc.door().standing["interval"] = json!(200);
    for second in (5..600).step_by(5) {
        pc.at(second, move |pc| pc.set_silver(second));
    }
    assert!(pc.run(600));
    assert_eq!(pc.times(), [0, 200, 400]);
}

#[test]
fn notices_are_shown_once() {
    let pc = Pc::new();
    pc.door().standing["program"]["latest"] = json!("99.0");
    pc.door().standing["builds"]["serial"] = json!(2);
    pc.at(60, |pc| pc.set_silver(6));
    assert!(pc.run(200));
    assert_eq!(pc.times().len(), 2);
    assert_eq!(
        pc.said("There is a newer version of this program: 99.0."),
        1
    );
    assert_eq!(pc.said("needed for the newest build of the game"), 1);

    let pc = Pc::new();
    pc.door().standing["program"]["latest"] = json!(format!("99.{}", "0".repeat(500)));
    assert!(pc.run(60));
    assert_eq!(pc.said("There is a newer version of this program."), 1);
    assert_eq!(pc.said("000000"), 0);
}

#[test]
fn a_batch_that_is_too_large_goes_in_parts() {
    let pc = Pc::new();
    let item = json!({"uid": 5, "type": 480_001, "plus": 1, "dura": 2, "max_dura": 3,
        "socket1": 0, "socket2": 0, "enchant": 0, "legendary": 0, "slot": 1});
    let many = json!({"ts": NOW, "npc": null, "capacity": null, "listed": NOW,
        "items": vec![item; 200]});
    for map in 0..10 {
        let sections = &mut pc.has.borrow_mut().book.characters[0].sections;
        sections.insert(format!("warehouse:{map}"), many.clone());
    }
    pc.instead(413, no("too-large"));
    assert!(pc.run(600));
    let sizes: Vec<usize> = pc.door().batches.iter().map(|one| one.2.len()).collect();
    assert!(sizes.len() > 2);
    assert!(sizes[1..].iter().all(|&size| size <= sizes[0] / 2));
    let count = |body: &Value| {
        let sections = body["characters"][0]["sections"].as_object();
        sections.map_or(0, |sections| sections.len())
    };
    let bodies = pc.bodies();
    assert_eq!(bodies[1..].iter().map(count).sum::<usize>(), 12);
    let times = pc.times();
    assert!(times.windows(2).all(|two| two[1] - two[0] >= 60));
}

#[test]
fn a_book_that_breaks_a_limit_is_not_sent() {
    let pc = Pc::new();
    pc.has.borrow_mut().book.characters[0].name = "x".repeat(33);
    assert!(pc.run(600));
    assert!(pc.times().is_empty());
    assert!(pc.log().contains(" book-not-sent name 0\n"));
    assert_eq!(pc.said("Nothing is sent"), 1);
}

#[test]
fn a_sender_stops_with_a_link_made_anew() {
    let pc = Pc::new();
    pc.with_sender(|sender| {
        let mut other = pc.link();
        other.key_id = b64u_encode(&[7; 32]);
        pc.home().save_link(&other).unwrap();
        assert_eq!(sender.send(&pc.book()), Err(End::LinkGone));
        // The other link's file was not touched.
        assert_eq!(pc.link(), other);
    });
    assert!(pc.times().is_empty());
}

/// The lock of `link.json`, held by another program.
fn hold_the_lock(pc: &Pc) -> std::fs::File {
    let mut lock = std::fs::File::options();
    lock.write(true).create(true).truncate(false).share_mode(0);
    lock.open(pc.folder.join("link.lock")).unwrap()
}

#[test]
fn a_skip_that_waits_outlives_the_program() {
    let pc = Pc::new();
    pc.door().standing["skip"] = json!([ALPHA]);
    let link = pc.link();
    pc.with_sender(|sender| {
        sender.send(&pc.book()).unwrap();
    });
    // As if the file had been held when the answer came.
    pc.home().save_link(&link).unwrap();
    let mut last = pc.home().last(&link.key_id).unwrap();
    last.skip = vec![ALPHA];
    pc.home().save_last(&last).unwrap();
    pc.wait_seconds(120);
    pc.set_silver(6);
    let held = hold_the_lock(&pc);
    pc.with_sender(|sender| assert_eq!(sender.send(&pc.book()), Ok(vec![])));
    assert_eq!(pc.link().choice(ALPHA), Choice::Send);
    drop(held);
    pc.with_sender(|sender| assert_eq!(sender.send(&pc.book()), Ok(vec![])));
    assert_eq!(pc.link().choice(ALPHA), Choice::Skipped);
    assert_eq!(pc.times(), [0]);
    // It is put there once, and a later yes of the person holds.
    pc.change(|link| link.choose(ALPHA, true));
    pc.with_sender(|sender| assert_eq!(sender.send(&pc.book()), Ok(vec![ALPHA])));
    assert_eq!(pc.times(), [0, 120]);
}

#[test]
fn a_second_run_is_refused() {
    let pc = Pc::new();
    pc.at(100, |pc| {
        pc.set_silver(6);
        assert!(!pc.command(Command::Run));
    });
    assert!(pc.run(300));
    assert_eq!(pc.said("CCOmem is running already"), 1);
    assert_eq!(pc.times(), [0, 100]);
    assert!(!pc.folder.join("run.lock").exists());
}

#[test]
fn broken_settings_are_said_once() {
    let pc = Pc::new();
    let whole = std::fs::read(pc.folder.join("settings.json")).unwrap();
    pc.at(50, |pc| {
        std::fs::write(pc.folder.join("settings.json"), "{").unwrap();
        pc.set_silver(6);
    });
    pc.at(200, move |pc| {
        std::fs::write(pc.folder.join("settings.json"), &whole).unwrap();
    });
    assert!(pc.run(300));
    assert_eq!(pc.said("Nothing is sent: settings.json is broken"), 1);
    assert!(pc.log().contains(" file-trouble settings.json 0\n"));
    assert_eq!(pc.times(), [0, 200]);
}

/// What the site said last may have ended the link. So a file that does not
/// tell keeps everything here.
#[test]
fn a_broken_last_json_stops_the_sending() {
    let pc = Pc::new();
    let file = pc.folder.join("last.json");
    std::fs::write(&file, "{").unwrap();
    let there = file.clone();
    pc.at(200, move |_| std::fs::remove_file(&there).unwrap());
    assert!(pc.run(100));
    assert!(pc.times().is_empty());
    let text = "Nothing is sent: last.json is broken";
    assert_eq!(pc.said(text), 1);
    assert!(pc.log().contains(" file-trouble last.json 0\n"));
    assert_eq!(std::fs::read(&file).unwrap(), b"{");
    assert!(!pc.command(Command::Preview) && !pc.command(Command::Status));
    assert_eq!(pc.said(text), 3);
    assert!(pc.shown.borrow().is_empty());
    assert!(pc.run(300));
    assert_eq!(pc.times(), [200]);
}

/// The person may share what is seen of other players and the site may ask
/// for it: this version of the program has nothing of the kind in a batch.
#[test]
fn nothing_of_other_players_is_ever_sent() {
    let pc = Pc::new();
    let mut shares = agreed_to("127.0.0.1");
    shares["share"] = json!(true);
    pc.answer_notice(shares);
    pc.change(|link| link.sightings = true);
    pc.door().standing["players"] = json!(true);
    pc.at(30, |pc| pc.set_silver(6));
    assert!(pc.run(180));
    assert_eq!(pc.bodies().len(), 2);
    for (_, _, body) in &pc.door().batches {
        assert!(!String::from_utf8_lossy(body).contains("sightings"));
    }
    // A book in which a character carries such a section is not sent at all.
    let mut has = pc.has.borrow_mut();
    let sections = &mut has.book.characters[0].sections;
    sections.insert(String::from("sightings"), json!([{"name": "Charlie"}]));
    has.book.rev += 1;
    drop(has);
    assert!(pc.run(400));
    assert_eq!(pc.bodies().len(), 2);
}

/// While nobody knows whether the person agrees, the reader is not asked.
#[test]
fn without_the_yes_the_pipe_is_left_alone() {
    let pc = Pc::new();
    pc.has.borrow_mut().error = Some(AWAY);
    pc.at(30, |pc| pc.answer_notice(json!(null)));
    assert!(!pc.run(600));
    // At the start, and after 15 seconds. The third look finds no yes.
    assert_eq!(pc.has.borrow().connects, 2);
    assert_eq!(pc.said("do not agree to the notice any more"), 1);
}

// ---- The commands ----

#[test]
fn preview_shows_exactly_what_is_sent_next() {
    let pc = Pc::new();
    for step in 0..2 {
        let before = pc.link();
        pc.shown.borrow_mut().clear();
        assert!(pc.command(Command::Preview));
        // The number was not used up and nothing was sent or kept.
        assert_eq!(pc.link(), before);
        assert_eq!(pc.times().len(), step);
        assert_eq!(pc.home().sent_numbers().len(), step);
        let shown = pc.shown.borrow().clone();
        pc.with_sender(|sender| {
            assert_eq!(sender.send(&pc.book()), Ok(vec![]));
        });
        assert_eq!(pc.door().batches[step].2, shown);
        assert_eq!(pc.home().sent_body(pc.link().number), Ok(shown));
        pc.wait_seconds(60);
        pc.set_silver(6);
    }
    assert!(pc
        .said
        .borrow()
        .iter()
        .all(|said| said.starts_with("Sent: ")));
}

#[test]
fn sent_bodies_are_listed_and_shown() {
    let pc = Pc::new();
    assert!(pc.command(Command::Sent { which: None }));
    assert_eq!(pc.said("Nothing was sent yet."), 1);
    pc.at(60, |pc| pc.set_silver(6));
    assert!(pc.run(180));
    assert!(pc.command(Command::Sent { which: None }));
    assert_eq!(pc.said("1: 2 minutes ago"), 1);
    assert_eq!(pc.said("2: 3 minutes ago"), 1);
    assert!(pc.command(Command::Sent { which: Some(1) }));
    assert_eq!(*pc.shown.borrow(), pc.door().batches[1].2);
    for which in [0, 3] {
        assert!(!pc.command(Command::Sent { which: Some(which) }));
    }
}

#[test]
fn characters_are_asked_about_and_changed() {
    let pc = Pc::new();
    pc.has.borrow_mut().book.characters.extend([
        character(BRAVO, "Bra\u{1b}vo", 1),
        character(CHARLIE, "Charlie", 2),
    ]);
    // Bravo: never. Charlie: a slip, then yes. Then Alpha is changed to never.
    let typed = ["never", "maybe", "yes", "9", "1", "never", ""];
    pc.typed.borrow_mut().extend(typed);
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.said("Send Bravo to the account alpha? (yes/never)"), 1);
    assert_eq!(pc.said("Please type yes or never"), 1);
    assert_eq!(pc.said("There is no such number."), 1);
    assert_eq!(pc.said("1: Alpha: never"), 1);
    let link = pc.link();
    assert_eq!(
        (link.allowed, link.refused),
        (vec![CHARLIE], vec![BRAVO, ALPHA])
    );
    assert_eq!(pc.said("\u{1b}"), 0);
}

#[test]
fn nobody_there_changes_no_answer() {
    let pc = Pc::new();
    pc.has
        .borrow_mut()
        .book
        .characters
        .push(character(BRAVO, "Bravo", 1));
    let before = pc.link();
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.link(), before);
    assert_eq!(pc.said("2: Bravo: not asked, so it is not sent"), 1);
}

#[test]
fn a_skip_is_lifted_only_by_a_yes() {
    let pc = Pc::new();
    pc.change(|link| link.remember_skip(&[BRAVO]));
    pc.typed.borrow_mut().extend(["2", "never", ""]);
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.link().choice(BRAVO), Choice::Skipped);
    assert!(pc.has.borrow().unskipped.is_empty());
    assert_eq!(pc.said("The site said to skip"), 1);

    pc.typed.borrow_mut().extend(["2", "yes", ""]);
    assert!(pc.command(Command::Characters));
    assert_eq!(pc.link().choice(BRAVO), Choice::Send);
    assert_eq!(pc.has.borrow().unskipped, [BRAVO]);
}

#[test]
fn status_is_one_screen_of_facts() {
    let pc = Pc::new();
    pc.has
        .borrow_mut()
        .book
        .characters
        .push(character(BRAVO, "Bravo", 1));
    assert!(pc.command(Command::Status));
    for text in [
        "Notice: you agreed to it.",
        "sends to the account alpha at Example",
        "Game clients: 2, with a character in the world: 1.",
        "1 of them are of a game build that this version does not know",
        "Last batch: none yet.",
        "Waiting to be sent: yes.",
        "1 character waits for your answer",
    ] {
        assert_eq!(pc.said(text), 1, "{text}");
    }
    assert!(pc.times().is_empty());
    assert!(pc.run(180));
    pc.has.borrow_mut().error = Some(AWAY);
    assert!(pc.command(Command::Status));
    assert_eq!(pc.said("Last batch: 3 minutes ago, the site has it."), 1);
    assert_eq!(pc.said("Reader: the reader does not run."), 1);
}

#[test]
fn status_says_that_the_sending_has_ended() {
    let pc = Pc::new();
    pc.door().standing["linked"] = json!(false);
    assert!(!pc.run(180));
    pc.set_silver(6);
    pc.said.borrow_mut().clear();
    assert!(pc.command(Command::Status));
    assert_eq!(pc.said("was linked to the account alpha at Example"), 1);
    assert_eq!(
        pc.said("this PC is no longer linked. Nothing more is sent"),
        1
    );
    assert_eq!(
        pc.said("sends to the account") + pc.said("Waiting to be"),
        0
    );
    assert_eq!(pc.said("the site has it"), 0);
}
