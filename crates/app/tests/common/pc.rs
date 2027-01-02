//! A linked PC for the tests of the run loop and of the commands around it.
//! The test plays the reader, the person, the other programs and the
//! person's Home Assistant. The requests to the site, the files and the key
//! are real; the clock runs only when the program waits.

use super::{agreed_to, random_text, set, Door, NoWindow, Server, NOW};
use ccomem_app::address::{site_address, upload_address, Page};
use ccomem_app::commands::{self, Command};
use ccomem_app::door::SignedDoor;
use ccomem_app::outside::{
    Browser, Clock, Console, Heard, KeyStore, Outside, PcKey, Stop, WindowsKeys, WindowsRandom,
};
use ccomem_app::ports::HaKeyFile;
use ccomem_app::programs::{Programs, Setup};
use ccomem_app::proto::b64u_encode;
use ccomem_app::reader::{Book, Character, Counts, GameClient, Info, Reader, ReaderError, Readers};
use ccomem_app::run::{run_held, Over};
use ccomem_app::send::Sender;
use ccomem_app::shown::Facts;
use ccomem_app::state::{App, Home, Link};
use ccomem_app::web::WinHttp;
use ccomem_ports::{KeyFile, WebFailure};
use ccomem_win_user::{sha256, Error, PipeError, ServiceState, SetupStep, SignIn};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs::File;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How a Home Assistant answers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HaDoes {
    Take,
    /// No connection can be made.
    Fail,
    /// It never answers. The request goes on until it is given up.
    Hang,
}

/// The person's Home Assistant. It is asked from another thread.
pub struct FakeHa {
    pub does: Mutex<HaDoes>,
    /// The second and the body of each message.
    pub messages: Mutex<Vec<(u64, Value)>>,
    /// The milliseconds that the clock of the test has run.
    clock: Arc<AtomicU64>,
}

impl ccomem_ports::Web for FakeHa {
    fn post_json(&self, _: &str, _: &[u8], _: u32) -> Result<(u16, Vec<u8>), WebFailure> {
        panic!("the program gives a message no way to be given up");
    }

    fn post_json_unless(
        &self,
        address: &str,
        body: &[u8],
        _: u32,
        stop: &dyn Fn() -> bool,
    ) -> Result<(u16, Vec<u8>), WebFailure> {
        assert!(address.starts_with(HA));
        let second = self.clock.load(Ordering::SeqCst) / 1000;
        let message = serde_json::from_slice(body).unwrap();
        self.messages.lock().unwrap().push((second, message));
        let does = *self.does.lock().unwrap();
        match does {
            HaDoes::Take => {
                let taken = br#"{"ok": true, "integration": "cco", "format": 1}"#;
                Ok((200, taken.to_vec()))
            }
            HaDoes::Fail => Err(WebFailure::NoConnection),
            HaDoes::Hang => {
                let started = Instant::now();
                while !stop() && started.elapsed() < Duration::from_secs(3) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(WebFailure::TimedOut)
            }
        }
    }
}

/// The address of that Home Assistant.
const HA: &str = "http://127.0.0.1:8123";

/// The other programs, as the test plays them, and what was started.
pub struct Plays {
    pub service: ServiceState,
    pub file: bool,
    /// Whether the person lets Windows start the reader.
    pub allows: bool,
    /// Whether the app begins when it is started.
    pub begins: bool,
    pub service_starts: usize,
    pub asked: usize,
    pub app_starts: usize,
    /// What becomes of a step of setup, and which steps it was asked for.
    pub setup: Setup,
    pub steps: Vec<SetupStep>,
    /// What Windows has for the sign-in, and whether it lets a program change that.
    pub sign_in: SignIn,
    pub sign_in_kept: bool,
    /// The lock of the app that was started.
    pub app: Option<File>,
}

pub const ALPHA: u64 = 1_000_001;
pub const BRAVO: u64 = 1_000_002;
pub const CHARLIE: u64 = 1_000_003;

pub const AWAY: ReaderError = ReaderError::Pipe(PipeError::Away);

/// What the reader has, and what was asked of it.
pub struct Has {
    /// Why it gives no answer, if it gives none.
    pub error: Option<ReaderError>,
    pub book: Book,
    /// What it counts, if it says so.
    pub counts: Option<Counts>,
    /// What it answers instead when it is asked for them and for the clients.
    pub counts_error: Option<ReaderError>,
    pub connects: usize,
    pub books: usize,
    /// The ids after `skip` and `unskip`.
    pub skipped: Vec<u64>,
    pub unskipped: Vec<u64>,
}

pub struct FakeReader(Rc<RefCell<Has>>);

impl FakeReader {
    pub fn or_error<T>(&self, answer: T) -> Result<T, ReaderError> {
        self.0.borrow().error.map_or(Ok(answer), Err)
    }

    fn for_the_window(&self) -> Result<(), ReaderError> {
        self.0.borrow().counts_error.map_or(Ok(()), Err)
    }
}

impl Reader for FakeReader {
    fn info(&mut self) -> Result<Info, ReaderError> {
        let rev = self.0.borrow().book.rev;
        self.or_error(Info { serial: 1, rev })
    }

    fn counts(&mut self) -> Result<Option<Counts>, ReaderError> {
        self.for_the_window()?;
        self.or_error(self.0.borrow().counts)
    }

    fn clients(&mut self) -> Result<Vec<GameClient>, ReaderError> {
        self.for_the_window()?;
        let client = |image, character: Option<u64>| GameClient {
            known: character.is_some(),
            image: Some(image),
            character,
        };
        let known = client((0x1111_2222, 0x33_4444), Some(ALPHA));
        self.or_error(vec![known, client((0x0055_6666, 0x77_8888), None)])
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
pub type Event<'a> = (u64, Box<dyn Fn(&Pc) + 'a>);

/// A linked PC with the person in front of it.
pub struct Pc {
    pub server: Option<Server>,
    pub folder: PathBuf,
    pub key_name: String,
    pub running: Cell<Duration>,
    /// The second at which the person presses Ctrl+C.
    pub until: Cell<u64>,
    pub said: RefCell<Vec<String>>,
    pub typed: RefCell<VecDeque<&'static str>>,
    /// What the person typed before anything was asked.
    pub early: RefCell<VecDeque<&'static str>>,
    pub shown: RefCell<Vec<u8>>,
    pub has: Rc<RefCell<Has>>,
    pub events: RefCell<Vec<Event<'static>>>,
    pub ha: FakeHa,
    clock: Arc<AtomicU64>,
    pub plays: RefCell<Plays>,
    pub attended: Cell<bool>,
}

pub fn silver(amount: u64) -> Value {
    json!({"ts": NOW, "amount": amount})
}

pub fn character(uid: u64, name: &str, amount: u64) -> Character {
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
    pub fn new() -> Pc {
        let folder = std::env::temp_dir().join(format!("ccomem-test-{}", random_text()));
        let hex = &random_text()[..8];
        let server = Server::start(folder.join("link.json"));
        let clock = Arc::new(AtomicU64::new(0));
        let mut pc = Pc {
            server: None,
            folder,
            key_name: format!("ccomem-device-{hex}"),
            running: Cell::default(),
            until: Cell::new(3000),
            said: RefCell::default(),
            typed: RefCell::default(),
            early: RefCell::default(),
            shown: RefCell::default(),
            has: Rc::new(RefCell::new(Has {
                error: None,
                book: Book {
                    rev: 1,
                    serial: 1,
                    online: vec![ALPHA],
                    characters: vec![character(ALPHA, "Alpha", 5)],
                },
                counts: None,
                counts_error: None,
                connects: 0,
                books: 0,
                skipped: vec![],
                unskipped: vec![],
            })),
            events: RefCell::default(),
            ha: FakeHa {
                does: Mutex::new(HaDoes::Take),
                messages: Mutex::default(),
                clock: Arc::clone(&clock),
            },
            clock,
            plays: RefCell::new(Plays {
                service: ServiceState::NotInstalled,
                file: true,
                allows: false,
                begins: true,
                service_starts: 0,
                asked: 0,
                app_starts: 0,
                setup: Setup::NotThere,
                steps: vec![],
                sign_in: SignIn::Off,
                sign_in_kept: true,
                app: None,
            }),
            attended: Cell::new(false),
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
            linked_at: None,
            send_new: false,
            met: Vec::new(),
            met_all: true,
            other: Default::default(),
        };
        pc.home().save_link(&link).unwrap();
        pc.answer_notice(agreed_to(site.host()));
        pc
    }

    pub fn answer_notice(&self, answer: Value) {
        set(&self.home(), "consent", answer);
    }

    /// Sets up Home Assistant, as `ccomem ha setup` does.
    pub fn set_up_ha(&self) {
        let key = "made-up-".repeat(3);
        HaKeyFile(&self.home()).save(key.as_bytes()).unwrap();
        set(&self.home(), "ha", json!({"address": HA, "on": true}));
    }

    /// Takes the link away. The site stays the one of the test.
    pub fn without_link(&self) {
        let site = self.link().site;
        self.home().save_site(&site).unwrap();
        self.home().remove_link().unwrap();
    }

    /// The second of each message to Home Assistant, and whether it says that
    /// the program runs.
    pub fn messages(&self) -> Vec<(u64, bool)> {
        let messages = self.ha.messages.lock().unwrap();
        let one = |(at, body): &(u64, Value)| (*at, body["running"] == true);
        messages.iter().map(one).collect()
    }

    pub fn home(&self) -> Home {
        Home::new(self.folder.clone())
    }

    pub fn link(&self) -> Link {
        self.home().link().unwrap().unwrap()
    }

    /// Changes the kept link as another command would.
    pub fn change(&self, change: impl FnOnce(&mut Link)) {
        let id = self.link().key_id;
        self.home().change_link(&id, change).unwrap().unwrap();
    }

    pub fn outside(&self) -> Outside<'_> {
        Outside {
            web: &WinHttp,
            ha_web: &self.ha,
            programs: self,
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

    pub fn door(&self) -> std::sync::MutexGuard<'_, Door> {
        self.server.as_ref().unwrap().door.lock().unwrap()
    }

    /// What the door answers to the next batch, instead of the good answer.
    pub fn instead(&self, status: u16, answer: Value) {
        let one = ("/v1/batch", status, answer);
        self.door().instead.push_back(one);
    }

    pub fn at(&self, second: u64, event: impl Fn(&Pc) + 'static) {
        self.events.borrow_mut().push((second, Box::new(event)));
    }

    pub fn command(&self, command: Command) -> bool {
        commands::run(command, &self.outside(), &self.home())
    }

    /// Runs `ccomem run` until this second.
    pub fn run(&self, until: u64) -> bool {
        self.until.set(until);
        self.command(Command::Run)
    }

    /// Runs the loop as the program that stays does, until this second.
    pub fn run_held(&self, until: u64) -> Over {
        self.run_and_tell(until, &|_| {})
    }

    /// The same, for a test that wants to know what the loop tells.
    pub fn run_and_tell(&self, until: u64, tell: &dyn Fn(Facts)) -> Over {
        self.until.set(until);
        let home = self.home();
        let held = home.hold(App::Background).unwrap().unwrap();
        run_held(&self.outside(), &home, &held, tell)
    }

    pub fn has_key(&self) -> bool {
        let key = WindowsKeys.open(&test_name(&self.key_name));
        key.unwrap().is_some()
    }

    /// Gives a sender to a test that calls it by hand.
    pub fn with_sender(&self, test: impl FnOnce(&mut Sender)) {
        let (outside, home, link) = (self.outside(), self.home(), self.link());
        let key = KeyStore::open(self, &link.key_name).unwrap().unwrap();
        let signed = SignedDoor::new(outside.web, outside.clock, &link.upload, &*key).unwrap();
        test(&mut Sender::new(&outside, &home, signed));
    }

    pub fn book(&self) -> Book {
        self.has.borrow().book.clone()
    }

    pub fn set_silver(&self, amount: u64) {
        let book = &mut self.has.borrow_mut().book;
        let sections = &mut book.characters[0].sections;
        sections.insert(String::from("silver"), silver(amount));
        book.rev += 1;
    }

    /// The bodies the door got. Nothing was wrong with any request.
    pub fn bodies(&self) -> Vec<Value> {
        let door = self.door();
        assert_eq!(door.problems, [""; 0]);
        let bodies = door.batches.iter();
        bodies
            .map(|(.., body)| serde_json::from_slice(body).unwrap())
            .collect()
    }

    /// The second of each request with a batch, counted from the start.
    pub fn times(&self) -> Vec<u64> {
        let door = self.door();
        assert_eq!(door.problems, [""; 0]);
        door.batches.iter().map(|(time, ..)| time - NOW).collect()
    }

    pub fn said(&self, text: &str) -> usize {
        let said = self.said.borrow();
        said.iter().filter(|said| said.contains(text)).count()
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.folder.join("app.log")).unwrap_or_default()
    }

    pub fn wait_seconds(&self, seconds: u64) {
        self.wait(Duration::from_secs(seconds));
    }
}

impl Drop for Pc {
    fn drop(&mut self) {
        self.server.take();
        // An app that a test pretends holds a file open in the folder.
        self.plays.get_mut().app = None;
        let _may_be_gone = WindowsKeys.delete(&test_name(&self.key_name));
        let _may_not_be_there = std::fs::remove_dir_all(&self.folder);
    }
}

/// The name that a key of the program has in the key store of the tests.
pub fn test_name(name: &str) -> String {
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
        let clock = self.running.get().as_millis() as u64;
        self.clock.store(clock, Ordering::SeqCst);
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
        self.running.get().as_secs() >= self.until.get() || self.home().end_asked()
    }
}

impl Console for Pc {
    fn say(&self, text: &str) {
        self.said.borrow_mut().push(text.to_owned());
    }

    fn show(&self, bytes: &[u8]) {
        self.shown.borrow_mut().extend_from_slice(bytes);
    }

    fn hear(&self, most: Duration) -> Heard {
        let early = self.early.borrow_mut().pop_front();
        // So short a look is for what was typed early. Nobody answers a question in that time.
        if early.is_none() && most < Duration::from_secs(1) {
            return Heard::Nothing;
        }
        let typed = early.or_else(|| self.typed.borrow_mut().pop_front());
        typed.map_or(Heard::Closed, |line| Heard::Line(line.to_owned()))
    }

    fn hear_secret(&self, most: Duration) -> Heard {
        assert!(!self.typed.borrow().is_empty(), "no secret is typed here");
        self.hear(most)
    }

    fn attended(&self) -> bool {
        self.attended.get()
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

/// The other programs of a PC, played by the test.
impl Programs for Pc {
    fn sign_in(&self) -> Option<SignIn> {
        Some(self.plays.borrow().sign_in)
    }

    fn set_sign_in(&self, on: bool) -> Result<(), Error> {
        let mut plays = self.plays.borrow_mut();
        if !plays.sign_in_kept {
            return Err(Error::Windows {
                call: "RegSetKeyValueW",
                code: 5,
            });
        }
        plays.sign_in = if on { SignIn::On } else { SignIn::Off };
        Ok(())
    }

    fn reader_there(&self) -> bool {
        self.plays.borrow().file
    }

    fn service(&self) -> ServiceState {
        self.plays.borrow().service
    }

    fn with_windows(&self) -> Option<bool> {
        (self.service() != ServiceState::NotInstalled).then_some(false)
    }

    fn start_service(&self) -> Result<(), Error> {
        let mut plays = self.plays.borrow_mut();
        plays.service_starts += 1;
        plays.service = ServiceState::Running;
        self.has.borrow_mut().error = None;
        Ok(())
    }

    fn ask_for_reader(&self) -> Result<bool, Error> {
        let mut plays = self.plays.borrow_mut();
        plays.asked += 1;
        if plays.allows {
            self.has.borrow_mut().error = None;
        }
        Ok(plays.allows)
    }

    fn start_app(&self) -> Result<(), Error> {
        let mut plays = self.plays.borrow_mut();
        plays.app_starts += 1;
        if plays.begins {
            plays.app = Some(hold_as_app(&self.home()));
        }
        Ok(())
    }

    fn setup(&self, step: SetupStep) -> Result<Setup, Error> {
        let mut plays = self.plays.borrow_mut();
        plays.steps.push(step);
        Ok(plays.setup)
    }
}

/// Holds the lock of the running app, as one without a window does.
pub fn hold_as_app(home: &Home) -> File {
    home.run_as(App::Background).unwrap().unwrap()
}
