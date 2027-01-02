//! The jobs of the window, with their real threads. The test plays what is around them: the site
//! with its upload door, the browser, the reader, Home Assistant, setup, and the loop.

mod common;

use ccomem_app::address::{site_address, upload_address, Address, Page, Site};
use ccomem_app::jobs::{Around, Done, Job, Jobs, Linking, Loops, Place, Secret};
use ccomem_app::link::NotLinked;
use ccomem_app::outside::{
    Browser, Clock, Console, Heard, KeyStore, Outside, PcKey, Stop, WindowsKeys, WindowsRandom,
};
use ccomem_app::ports::HaKeyFile;
use ccomem_app::programs::{Programs, Setup};
use ccomem_app::proto::b64u_encode;
use ccomem_app::reader::{Book, Info, Reader, ReaderError, Readers};
use ccomem_app::shown::{Character, Shown};
use ccomem_app::state::{Choice, Held, Home, Link, Trouble};
use ccomem_app::web::{Web, WebError, WinHttp};
use ccomem_ha::{OffOutcome, SetupOutcome};
use ccomem_notice::Answer;
use ccomem_ports::{KeyFile, Store, WebFailure};
use ccomem_win_user::{sha256, Error, ServiceState, SetupStep, SignIn};
use common::pc::{character, test_name, ALPHA, BRAVO, CHARLIE};
use common::{agreed_to, random_text, set, Door, NoWindow, Server, CODE, NOW};
use serde_json::json;
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const HA: &str = "http://192.168.1.20:8123";
const CONFIRM: &str = "/v1/link/confirm";
const UNDO: &str = "/v1/link/undo";

fn ha_key() -> String {
    "made-up-".repeat(3)
}

/// What the test sets, and what it finds afterwards.
struct Plays {
    /// Who does not answer for now: the path of a site's door, `reader` or `home assistant`.
    hangs: BTreeSet<&'static str>,
    /// Who is waiting for such an answer.
    waits: BTreeSet<&'static str>,
    /// Whether the person approves on the page, and whether the browser comes back then.
    approves: bool,
    comes_back: bool,
    opens: bool,
    opened: Vec<String>,
    keys: Vec<String>,
    /// How often the reader was asked, and whom it was told to read again.
    connects: usize,
    unskipped: Vec<u64>,
    messages: usize,
    setup: Setup,
    /// Setup's question stays open until nobody waits for it.
    setup_asks: bool,
    steps: Vec<SetupStep>,
    sign_in: Vec<bool>,
    windows_refuses: bool,
    /// How often the loop rested and looked again.
    rests: usize,
    looks: usize,
    shown: Shown,
}

/// The PC, as all threads see it.
struct World {
    folder: PathBuf,
    door: Arc<Mutex<Door>>,
    server: Mutex<Option<Server>>,
    /// The milliseconds that the test's clock has run. It runs only when somebody waits.
    clock: AtomicU64,
    /// `None` at the very end, when the file of this lock goes too.
    held: Option<Held>,
    plays: Mutex<Plays>,
}

/// One PC with its jobs, and the person in front of the window.
struct Room {
    jobs: Jobs,
    world: Arc<World>,
}

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let started = Instant::now();
    while !is() {
        assert!(started.elapsed() < Duration::from_secs(20), "never: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

impl World {
    fn new() -> Arc<World> {
        let folder = std::env::temp_dir().join(format!("ccomem-test-{}", random_text()));
        let server = Server::start(folder.join("link.json"));
        let home = Home::new(folder.clone());
        let world = World {
            door: Arc::clone(&server.door),
            server: Mutex::new(Some(server)),
            clock: AtomicU64::new(0),
            held: home.keep_apps_out().unwrap(),
            folder,
            plays: Mutex::new(Plays {
                hangs: BTreeSet::new(),
                waits: BTreeSet::new(),
                approves: true,
                comes_back: true,
                opens: true,
                opened: vec![],
                keys: vec![],
                connects: 0,
                unskipped: vec![],
                messages: 0,
                setup: Setup::Opened,
                setup_asks: false,
                steps: vec![],
                sign_in: vec![],
                windows_refuses: false,
                rests: 0,
                looks: 0,
                shown: Shown::default(),
            }),
        };
        home.save_site(&world.site()).unwrap();
        set(&home, "consent", agreed_to(world.site().host()));
        Arc::new(world)
    }

    fn home(&self) -> Home {
        Home::new(self.folder.clone())
    }

    fn plays(&self) -> MutexGuard<'_, Plays> {
        self.plays.lock().unwrap()
    }

    fn door(&self) -> MutexGuard<'_, Door> {
        self.door.lock().unwrap()
    }

    fn site(&self) -> Site {
        let port = self.door().port;
        site_address(&format!("http://127.0.0.1:{port}")).unwrap()
    }

    /// Links this PC without anybody clicking, and allows Alpha.
    fn linked(&self) -> Link {
        let name = format!("ccomem-device-{}", &random_text()[..8]);
        let key = self.create(&name).unwrap();
        let key_id = b64u_encode(&sha256(&key.public()).unwrap());
        let site = self.site();
        {
            let mut door = self.door();
            door.public = Some(key.public());
            door.approved = Some(key_id.clone());
            door.linked = true;
        }
        let link = Link {
            upload: upload_address(&site.to_string(), &site).unwrap(),
            site,
            site_name: String::from("Example"),
            key_name: name,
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
        self.home().save_link(&link).unwrap();
        link
    }

    /// The link as it is kept. While its file is being deleted, Windows refuses to open it.
    fn link(&self) -> Option<Link> {
        let mut link = None;
        until("the file can be read", || {
            let read = self.home().link();
            link = read.as_ref().ok().cloned().flatten();
            read.is_ok()
        });
        link
    }

    fn setting(&self, key: &str) -> serde_json::Value {
        let store = self.home().store().unwrap();
        store.get(key).unwrap_or_default()
    }

    fn hang(&self, who: &'static str) {
        self.plays().hangs.insert(who);
    }

    fn answer(&self, who: &'static str) {
        self.plays().hangs.remove(who);
    }

    fn waits_for(&self, who: &'static str) {
        until(who, || self.plays().waits.contains(who));
    }

    /// Lets this one wait while the test wants that, and nobody gives it up.
    fn maybe_hang(&self, who: &str, given_up: &dyn Fn() -> bool) {
        loop {
            {
                let mut plays = self.plays();
                let Some(who) = plays.hangs.get(who).copied() else {
                    plays.waits.retain(|waits| *waits != who);
                    return;
                };
                plays.waits.insert(who);
            }
            if given_up() {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The paths of the requests to the door. Nothing was wrong with any.
    fn paths(&self) -> Vec<String> {
        let door = self.door();
        assert_eq!(door.problems, [""; 0]);
        door.paths.clone()
    }

    fn has_key(&self) -> bool {
        let keys = self.plays().keys.clone();
        keys.iter()
            .any(|name| WindowsKeys.open(name).unwrap().is_some())
    }

    /// That nothing of a link is left on this PC, and no half one either.
    fn check_nothing_left(&self) {
        assert!(!self.has_key());
        assert_eq!(self.link(), None);
        assert!(!self.folder.join("new-key.json").exists());
        assert!(!self.home().sent().exists());
    }

    /// The person approves on the page, and their browser comes back to the program.
    fn approve(self: &Arc<World>, page: &str) {
        let values: Vec<String> = page
            .split_once("/link#")
            .unwrap()
            .1
            .split('&')
            .map(|value| value.split_once('=').unwrap().1.to_owned())
            .collect();
        let [_, key, state, port, path, _] = values.as_slice() else {
            panic!("another page");
        };
        self.door().approved = Some(key.clone());
        if !self.plays().comes_back {
            return;
        }
        let request = format!(
            "GET /cb/{path}?code={CODE}&state={state} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
             Sec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\n\r\n"
        );
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let door = Arc::clone(&self.door);
        std::thread::spawn(move || {
            let mut answer = String::new();
            // The program may have given the link up at that moment.
            if stream.read_to_string(&mut answer).is_ok() {
                let to = answer
                    .split("\r\n")
                    .find_map(|line| line.strip_prefix("Location: "));
                if let Some(to) = to {
                    door.lock().unwrap().way_back(to, true);
                }
            }
        });
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.server.get_mut().unwrap().take();
        for name in &self.plays.get_mut().unwrap().keys {
            let _may_be_gone = WindowsKeys.delete(name);
        }
        self.held = None;
        let _may_not_be_there = std::fs::remove_dir_all(&self.folder);
    }
}

impl KeyStore for World {
    fn create(&self, name: &str) -> Result<Box<dyn PcKey>, Error> {
        let name = test_name(name);
        self.plays().keys.push(name.clone());
        WindowsKeys.create(&name)
    }

    fn open(&self, name: &str) -> Result<Option<Box<dyn PcKey>>, Error> {
        WindowsKeys.open(&test_name(name))
    }

    fn delete(&self, name: &str) -> Result<bool, Error> {
        WindowsKeys.delete(&test_name(name))
    }
}

/// What one thread of the jobs has around it.
struct Mine<'a> {
    world: &'a Arc<World>,
    stop: &'a dyn Stop,
}

impl Clock for Mine<'_> {
    fn unix_ms(&self) -> u64 {
        NOW * 1000 + self.world.clock.load(Ordering::SeqCst)
    }

    fn running(&self) -> Duration {
        Duration::from_millis(self.world.clock.load(Ordering::SeqCst))
    }

    fn wait(&self, time: Duration) {
        let time = time.as_millis() as u64;
        self.world.clock.fetch_add(time, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(3));
    }
}

impl Console for Mine<'_> {
    fn say(&self, _: &str) {}

    fn show(&self, _: &[u8]) {}

    fn hear(&self, _: Duration) -> Heard {
        Heard::Closed
    }

    fn hear_secret(&self, _: Duration) -> Heard {
        Heard::Closed
    }

    fn attended(&self) -> bool {
        false
    }
}

impl Web for Mine<'_> {
    fn send(
        &self,
        method: &str,
        to: &Address,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        self.world.maybe_hang(to.path(), &|| self.stop.asked());
        match self.stop.asked() {
            true => Err(WebError::Stopped),
            false => WinHttp.send(method, to, headers, body),
        }
    }

    fn send_to_the_end(
        &self,
        method: &str,
        to: &Address,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        self.world.maybe_hang(to.path(), &|| false);
        WinHttp.send(method, to, headers, body)
    }
}

/// The person's Home Assistant.
struct FakeHa(Arc<World>);

impl ccomem_ports::Web for FakeHa {
    fn post_json(&self, _: &str, _: &[u8], _: u32) -> Result<(u16, Vec<u8>), WebFailure> {
        panic!("the program gives a message no way to be given up");
    }

    fn post_json_unless(
        &self,
        address: &str,
        _: &[u8],
        _: u32,
        stop: &dyn Fn() -> bool,
    ) -> Result<(u16, Vec<u8>), WebFailure> {
        assert!(address.starts_with(HA));
        self.0.plays().messages += 1;
        self.0.maybe_hang("home assistant", stop);
        let taken = br#"{"ok": true, "integration": "cco", "format": 1}"#;
        Ok((200, taken.to_vec()))
    }
}

impl Browser for Mine<'_> {
    fn open(&self, page: &Page) -> Result<(), Error> {
        let address = page.address().to_owned();
        let (opens, approves) = {
            let mut plays = self.world.plays();
            plays.opened.push(address.clone());
            (plays.opens, plays.approves)
        };
        if !opens {
            return Err(Error::Input { call: "open" });
        }
        if address.contains("/link/back#") {
            self.world.door().way_back(&address, true);
        } else if address.contains("/link#") && approves {
            self.world.approve(&address);
        }
        Ok(())
    }
}

/// The reader knows Alpha and Bravo.
struct FakeReader(Arc<World>);

impl Readers for Mine<'_> {
    fn connect(&self) -> Result<Box<dyn Reader>, ReaderError> {
        self.world.plays().connects += 1;
        self.world.maybe_hang("reader", &|| false);
        Ok(Box::new(FakeReader(Arc::clone(self.world))))
    }
}

impl Reader for FakeReader {
    fn info(&mut self) -> Result<Info, ReaderError> {
        Ok(Info { serial: 1, rev: 1 })
    }

    fn counts(&mut self) -> Result<Option<ccomem_app::reader::Counts>, ReaderError> {
        Ok(None)
    }

    fn clients(&mut self) -> Result<Vec<ccomem_app::reader::GameClient>, ReaderError> {
        Ok(vec![])
    }

    fn book(&mut self) -> Result<Book, ReaderError> {
        Ok(Book {
            rev: 1,
            serial: 1,
            online: vec![ALPHA],
            characters: vec![character(ALPHA, "Alpha", 5), character(BRAVO, "Bravo", 9)],
        })
    }

    fn skip(&mut self, _: u64) -> Result<(), ReaderError> {
        panic!("no job has somebody kept away");
    }

    fn unskip(&mut self, uid: u64) -> Result<(), ReaderError> {
        self.0.plays().unskipped.push(uid);
        Ok(())
    }
}

impl Programs for Mine<'_> {
    fn reader_there(&self) -> bool {
        true
    }

    fn service(&self) -> ServiceState {
        ServiceState::Running
    }

    fn with_windows(&self) -> Option<bool> {
        Some(true)
    }

    fn start_service(&self) -> Result<(), Error> {
        panic!("a service was started");
    }

    fn ask_for_reader(&self) -> Result<bool, Error> {
        panic!("Windows was made to ask the person");
    }

    fn start_app(&self) -> Result<(), Error> {
        panic!("the app was started");
    }

    fn setup(&self, step: SetupStep) -> Result<Setup, Error> {
        let mut plays = self.world.plays();
        plays.steps.push(step);
        Ok(plays.setup)
    }

    fn setup_unless(&self, step: SetupStep, stop: &dyn Fn() -> bool) -> Result<Setup, Error> {
        if !self.world.plays().setup_asks {
            return self.setup(step);
        }
        self.world.plays().steps.push(step);
        until("nobody waits for setup", stop);
        self.world.plays().setup_asks = false;
        Ok(Setup::Opened)
    }

    fn sign_in(&self) -> Option<SignIn> {
        let on = self.world.plays().sign_in.last().copied();
        Some(if on == Some(true) {
            SignIn::On
        } else {
            SignIn::Off
        })
    }

    fn set_sign_in(&self, on: bool) -> Result<(), Error> {
        let mut plays = self.world.plays();
        if plays.windows_refuses {
            return Err(Error::Input { call: "the entry" });
        }
        plays.sign_in.push(on);
        Ok(())
    }
}

struct Here(Arc<World>);

impl Around for Here {
    fn with(&self, stop: &dyn Stop, work: &mut dyn FnMut(&Outside, &Home)) {
        let world = &self.0;
        let mine = Mine { world, stop };
        let outside = Outside {
            web: &mine,
            ha_web: &FakeHa(Arc::clone(world)),
            programs: &mine,
            clock: &mine,
            console: &mine,
            keys: &**world,
            browser: &mine,
            random: &WindowsRandom,
            readers: &mine,
            window: &NoWindow,
            stop,
        };
        work(&outside, &world.home());
    }

    fn redraw(&self) {}

    fn open_time_settings(&self) -> Result<(), Error> {
        self.0.plays().opened.push(String::from("time"));
        Ok(())
    }
}

impl Loops for World {
    fn held(&self) -> &Held {
        self.held.as_ref().unwrap()
    }

    fn shown(&self) -> Shown {
        self.plays().shown.clone()
    }

    fn without_loop(&self, work: &mut dyn FnMut()) {
        self.plays().rests += 1;
        work();
    }

    fn look_again(&self) {
        self.plays().looks += 1;
    }
}

impl Room {
    fn new() -> Room {
        Room::of(World::new())
    }

    fn of(world: Arc<World>) -> Room {
        let loops: Arc<dyn Loops> = Arc::<World>::clone(&world);
        let jobs = Jobs::with(Box::new(Here(Arc::clone(&world))), loops);
        Room { jobs, world }
    }

    fn ask(&self, job: Job) {
        let name = format!("{job:?}");
        assert!(self.jobs.ask(job), "{name} was not taken");
    }

    /// What came of the next jobs, as soon as there are so many.
    fn done(&self, count: usize) -> Vec<Done> {
        let mut done = vec![];
        until("so many jobs are done", || {
            done.extend(self.jobs.done());
            done.len() >= count
        });
        assert_eq!(done.len(), count, "{done:?}");
        done
    }

    fn does(&self, job: Job) -> Done {
        self.ask(job);
        self.done(1).remove(0)
    }

    fn start_link(&self) {
        let label = String::from(" My PC ");
        self.ask(Job::Link { label });
    }

    fn is_at(&self, what: &str, is: impl Fn(&Linking) -> bool) -> Linking {
        let mut at = Linking::No;
        until(what, || {
            at = self.jobs.linking();
            is(&at)
        });
        at
    }

    fn question(&self) -> u64 {
        let at = self.is_at("the question", |at| matches!(at, Linking::Question { .. }));
        let Linking::Question {
            attempt,
            account,
            site,
        } = at
        else {
            unreachable!();
        };
        assert_eq!((account.as_str(), site.as_str()), ("alpha", "Example"));
        attempt
    }

    /// Waits for the end of a try, of which nothing can be left at the site.
    fn link_ends(&self) -> Result<(), NotLinked> {
        match self.is_at("the end", |at| matches!(at, Linking::Ended { .. })) {
            Linking::Ended { came, site_knows } => {
                assert!(site_knows);
                came
            }
            _ => unreachable!(),
        }
    }

    fn make_link(&self) -> Link {
        self.start_link();
        let attempt = self.question();
        self.ask(Job::SaysYes { attempt, yes: true });
        assert_eq!(self.link_ends(), Ok(()));
        self.world.link().unwrap()
    }
}

/// Well below the time of anything that this could have waited for.
fn at_once(what: &str, is: impl FnMut() -> bool) {
    let started = Instant::now();
    until(what, is);
    let took = started.elapsed();
    assert!(took < Duration::from_secs(2), "{what}: {took:?}");
}

// ---- Linking ----

#[test]
fn a_link_is_made_with_clicks() {
    let room = Room::new();
    let world = &room.world;
    assert_eq!(room.jobs.linking(), Linking::No);
    // Who sits there clicks twice. The second click starts nothing.
    room.start_link();
    let again = String::from("My PC");
    assert!(!room.jobs.ask(Job::Link { label: again }));
    let attempt = room.question();
    assert_eq!(attempt, 1);
    assert_eq!(world.link(), None);
    // An answer to another question counts for nothing.
    let (yes, other) = (true, attempt + 1);
    assert!(!room.jobs.ask(Job::SaysYes {
        attempt: other,
        yes
    }));
    assert!(!room.jobs.ask(Job::OpenAgain));
    room.ask(Job::SaysYes { attempt, yes });
    assert_eq!(room.link_ends(), Ok(()));
    assert_eq!(world.paths(), ["/v1/link", CONFIRM]);
    let link = world.link().unwrap();
    assert!(!link.send_new && link.allowed.is_empty());
    assert_eq!(world.home().settings().unwrap().label(), "My PC");
    assert!(!world.folder.join("new-key.json").exists());
    assert!(world.plays().looks > 0);
    // A late answer changes nothing, and one that stands is left alone.
    let no = Job::SaysYes {
        attempt,
        yes: false,
    };
    assert!(!room.jobs.ask(no));
    room.start_link();
    assert_eq!(room.link_ends(), Err(NotLinked::Already));
    assert_eq!(world.link().unwrap().key_id, link.key_id);
    assert_eq!(world.paths().len(), 2);
}

#[test]
fn a_no_links_nothing() {
    let room = Room::new();
    room.start_link();
    let attempt = room.question();
    room.ask(Job::SaysYes {
        attempt,
        yes: false,
    });
    // The first answer stands.
    assert!(!room.jobs.ask(Job::SaysYes { attempt, yes: true }));
    assert_eq!(room.link_ends(), Err(NotLinked::No));
    assert_eq!(room.world.paths(), ["/v1/link", UNDO]);
    room.world.check_nothing_left();
}

/// Whoever gives up waits for nobody, and nothing is left. After that a new try works.
#[test]
fn a_link_is_given_up_at_once() {
    for hangs in [
        "/.well-known/ccomem.json",
        "the page",
        "/v1/link",
        "question",
    ] {
        let room = Room::new();
        let world = &room.world;
        world.hang(hangs);
        world.plays().approves = hangs != "the page";
        room.start_link();
        match hangs {
            "the page" => {
                room.is_at("the page", |at| matches!(at, Linking::Waiting { .. }));
            }
            "question" => {
                room.question();
            }
            path => world.waits_for(path),
        }
        room.ask(Job::CancelLink);
        let over = [
            Linking::Cancelling,
            Linking::Ended {
                came: Err(NotLinked::Cancelled),
                site_knows: true,
            },
        ];
        assert!(over.contains(&room.jobs.linking()), "{hangs}");
        at_once(hangs, || room.jobs.linking() == over[1]);
        // The site is told of a key that it never got, where nobody knows whether it did.
        world.door().problems.clear();
        world.check_nothing_left();
        world.answer(hangs);
        world.plays().approves = true;
        assert!(!room.make_link().send_new, "{hangs}");
    }
}

/// The yes and the cancel: what came first stands.
#[test]
fn a_cancel_after_the_yes_changes_nothing() {
    let room = Room::new();
    room.world.hang(CONFIRM);
    room.start_link();
    let attempt = room.question();
    room.ask(Job::SaysYes { attempt, yes: true });
    room.ask(Job::CancelLink);
    room.world.waits_for(CONFIRM);
    room.ask(Job::CancelLink);
    let at = room.jobs.linking();
    assert!(matches!(at, Linking::Finishing { .. }), "{at:?}");
    room.world.answer(CONFIRM);
    assert_eq!(room.link_ends(), Ok(()));
    assert!(room.world.link().is_some());
    assert_eq!(room.world.paths(), ["/v1/link", CONFIRM]);
}

#[test]
fn the_page_opens_again_and_takes_a_code() {
    let room = Room::new();
    let world = &room.world;
    world.plays().comes_back = false;
    world.plays().opens = false;
    room.start_link();
    let may_type = |at: &Linking| matches!(at, Linking::Waiting { may_type: true, .. });
    let at = room.is_at("a code may be typed", may_type);
    let Linking::Waiting {
        address: Some(address),
        left,
        goes_to,
        ..
    } = at
    else {
        panic!("no address to open by hand");
    };
    assert_eq!(
        Some(address.expose()),
        world.plays().opened.first().map(|one| &**one)
    );
    assert!(left > Duration::from_secs(290) && goes_to == world.site().to_string());
    world.plays().opens = true;
    room.ask(Job::OpenAgain);
    until("it is open again", || world.plays().opened.len() == 2);
    let opened = world.plays().opened.clone();
    assert_eq!(opened[0], opened[1]);
    let typed = |code: &str| Job::TypedCode(Secret::new(code.to_owned()));
    room.ask(typed("something"));
    room.is_at("it says so", |at| {
        matches!(at, Linking::Waiting { wrong: true, .. })
    });
    room.ask(typed("0123-4567-89ab-cdef"));
    room.question();
    assert!(!room.jobs.ask(typed("0123-4567-89ab-cdef")));
}

/// A try that the program was ended in is taken back at the next start.
#[test]
fn the_next_start_tidies_up() {
    let world = World::new();
    let link = world.linked();
    let kept = json!({"key_name": link.key_name, "site": link.site.to_string(),
        "upload": link.upload.to_string()});
    std::fs::write(world.folder.join("new-key.json"), kept.to_string()).unwrap();
    world.home().remove_link().unwrap();
    world.door().linked = false;
    let room = Room::of(world);
    until("its name is gone", || {
        !room.world.folder.join("new-key.json").exists()
    });
    // Nobody looks at the key before: who has it open at that moment keeps it from being deleted.
    assert!(!room.world.has_key());
    assert_eq!(room.world.paths(), [UNDO]);
    room.make_link();
}

#[test]
fn the_end_of_the_program_gives_a_link_up() {
    let room = Room::new();
    room.start_link();
    room.question();
    let started = Instant::now();
    room.jobs.end();
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(room.link_ends(), Err(NotLinked::Cancelled));
    assert_eq!(room.world.paths(), ["/v1/link", UNDO]);
    room.world.check_nothing_left();
    let label = String::new();
    assert!(!room.jobs.ask(Job::Link { label }));
}

/// A site that does not answer holds the end of the program up for two seconds at most.
#[test]
fn the_program_ends_without_a_site() {
    let room = Room::new();
    room.world.hang(UNDO);
    room.start_link();
    room.question();
    let started = Instant::now();
    room.jobs.end();
    let took = started.elapsed();
    assert!((1900..4000).contains(&took.as_millis()), "{took:?}");
    // The name of the key is there for the next start.
    assert!(room.world.folder.join("new-key.json").exists());
    room.world.answer(UNDO);
    assert_eq!(room.link_ends(), Err(NotLinked::Cancelled));
}

/// The link was ended on the site. A new one takes its place, and nothing of the old one stays.
#[test]
fn an_ended_link_makes_room_for_a_new_one() {
    let room = Room::new();
    let old = room.world.linked();
    WindowsKeys.delete(&test_name(&old.key_name)).unwrap();
    std::fs::create_dir(room.world.home().sent()).unwrap();
    std::fs::write(room.world.home().sent().join("7.json"), "{}").unwrap();
    room.world.door().linked = false;
    let new = room.make_link();
    assert_ne!(new.key_id, old.key_id);
    assert!(matches!(room.done(1)[..], [Done::OldLinkOff(_)]));
    assert!(!room.world.home().sent().exists());
    assert_eq!(room.world.paths(), ["/v1/link", CONFIRM]);
}

/// The new link would go to another site than the old one, and the notice did not name that.
#[test]
fn a_yes_counts_for_one_site_alone() {
    let room = Room::new();
    let old = room.world.linked();
    WindowsKeys.delete(&test_name(&old.key_name)).unwrap();
    let other = site_address("https://example.com").unwrap();
    room.world.home().save_site(&other).unwrap();
    room.start_link();
    assert_eq!(room.link_ends(), Err(NotLinked::NotAgreed));
    assert!(room.world.plays().opened.is_empty());
}

// ---- Wishes to stop ----

/// The worker waits for the reader and the site does not answer. The PC is unlinked all the same.
#[test]
fn unlinking_waits_for_nobody() {
    let room = Room::new();
    let world = &room.world;
    let link = world.linked();
    let key_id = link.key_id.clone();
    let other = String::from("another");
    assert_eq!(room.does(Job::Unlink { key_id: other }), Done::OtherLink);
    assert!(world.link().is_some());
    for hangs in ["reader", "/v1/unlink"] {
        world.hang(hangs);
    }
    room.ask(Job::Preview(None));
    world.waits_for("reader");
    room.ask(Job::Unlink { key_id });
    at_once("it is unlinked", || world.link().is_none());
    world.waits_for("/v1/unlink");
    assert!(room.jobs.busy() && room.jobs.telling() && room.jobs.done().is_empty());
    assert!(world.plays().rests > 0);
    // The key goes last, so its name is kept until then.
    assert!(world.has_key() && world.folder.join("new-key.json").exists());
    // A new link waits until the site knows. Giving up does not wait for that.
    room.start_link();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(room.jobs.linking(), Linking::Opening);
    assert!(world.plays().opened.is_empty());
    room.ask(Job::CancelLink);
    at_once("it is given up", || {
        room.link_ends() == Err(NotLinked::Cancelled)
    });
    room.start_link();
    world.answer("/v1/unlink");
    let Done::Unlinked(came) = room.done(1).remove(0) else {
        panic!("not unlinked");
    };
    assert!(came.told && came.left.is_none() && !room.jobs.telling());
    let attempt = room.question();
    room.ask(Job::SaysYes { attempt, yes: true });
    assert_eq!(room.link_ends(), Ok(()));
    assert_eq!(world.paths(), ["/v1/unlink", "/v1/link", CONFIRM]);
    world.answer("reader");
    assert!(matches!(room.done(1)[..], [Done::Preview { .. }]));
    assert!(world.link().is_some_and(|new| new.key_id != link.key_id));
}

/// The program is ended while the site is told. Nothing of the link is used any more, and the
/// next start has the site told and deletes the key.
#[test]
fn an_unlinking_cut_off_goes_on_later() {
    let room = Room::new();
    let world = Arc::clone(&room.world);
    let key_id = world.linked().key_id;
    std::fs::create_dir(world.home().sent()).unwrap();
    world.hang("/v1/unlink");
    room.ask(Job::Unlink { key_id });
    world.waits_for("/v1/unlink");
    room.jobs.end();
    let Done::Unlinked(came) = room.done(1).remove(0) else {
        panic!("not unlinked");
    };
    assert!(!came.told && came.left.is_none());
    assert!(world.link().is_none() && !world.home().sent().exists());
    assert!(world.has_key() && world.folder.join("new-key.json").exists());
    drop(room);
    world.answer("/v1/unlink");
    // An undo ends a link whatever it is, which this made-up site does not know.
    world.door().linked = false;
    let next = Room::of(Arc::clone(&world));
    until("its name is gone", || {
        !world.folder.join("new-key.json").exists()
    });
    world.check_nothing_left();
    assert_eq!(world.paths().last().map(String::as_str), Some(UNDO));
    drop(next);
}

/// Without a site, or with a file that somebody else holds, the PC is unlinked as far as it
/// goes, and what is left is said.
#[test]
fn unlinking_says_what_is_left() {
    let room = Room::new();
    let world = &room.world;
    let key_id = world.linked().key_id;
    world.server.lock().unwrap().take();
    let Done::Unlinked(came) = room.does(Job::Unlink { key_id }) else {
        panic!("not unlinked");
    };
    assert!(!came.told && came.left.is_none());
    world.check_nothing_left();

    let room = Room::new();
    let world = &room.world;
    let key_id = world.linked().key_id;
    let lock = world.folder.join("link.lock");
    let in_the_way = std::fs::File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(&lock)
        .unwrap();
    let unlink = Job::Unlink { key_id };
    let Done::Unlinked(came) = room.does(unlink.clone()) else {
        panic!("not unlinked");
    };
    assert!(came.told && came.left.is_some_and(|left| left.name == "link.json"));
    assert!(!world.has_key());
    drop(in_the_way);
    std::fs::remove_file(lock).unwrap();
    std::fs::write(world.folder.join("link.json"), "{").unwrap();
    let came = room.does(unlink);
    assert!(
        matches!(came, Done::File(error) if error.trouble == Trouble::Broken),
        "{came:?}"
    );
}

/// A key that an earlier run left behind is for a site to hear of. Before the yes to the notice
/// no site hears of anything. A key that no site knows goes at once.
#[test]
fn an_old_key_waits_for_the_yes() {
    for site_knows in [true, false] {
        let world = World::new();
        let link = world.linked();
        let mut kept = json!({"key_name": link.key_name});
        if site_knows {
            kept["site"] = json!(link.site.to_string());
            kept["upload"] = json!(link.upload.to_string());
        }
        let file = world.folder.join("new-key.json");
        std::fs::write(&file, kept.to_string()).unwrap();
        world.home().remove_link().unwrap();
        set(&world.home(), "consent", json!({"agreed": false}));
        let room = Room::of(Arc::clone(&world));
        if site_knows {
            std::thread::sleep(Duration::from_millis(500));
        } else {
            until("its name is gone", || !file.exists());
        }
        assert_eq!((file.exists(), world.has_key()), (site_knows, site_knows));
        assert_eq!(world.door().connections, 0);
        drop(room);
    }
}

/// A new link waits until the site has heard that the old one is over, and the window can say so.
#[test]
fn the_site_hears_of_the_old_link_first() {
    let room = Room::new();
    let world = &room.world;
    let old = world.linked();
    let over = json!({"key_name": old.key_name, "site": old.site.to_string(),
        "upload": old.upload.to_string()});
    // By then the look for what an earlier run left is over.
    assert_eq!(room.does(Job::TellOfNew(true)), Done::Kept);
    world.home().remove_link().unwrap();
    std::fs::write(world.folder.join("new-key.json"), over.to_string()).unwrap();
    world.hang(UNDO);
    room.start_link();
    world.waits_for(UNDO);
    assert!(room.jobs.telling());
    assert_eq!(room.jobs.linking(), Linking::Opening);
    // Who gives that up loses nothing of it.
    room.ask(Job::CancelLink);
    assert_eq!(room.link_ends(), Err(NotLinked::Cancelled));
    assert!(!room.jobs.telling() && room.jobs.done().is_empty());
    assert!(world.has_key() && world.folder.join("new-key.json").exists());
    world.answer(UNDO);
    room.make_link();
    assert!(!room.jobs.telling());
}

/// Two clicks that come fast: unlink, and link again.
#[test]
fn a_new_link_right_after_unlinking() {
    let room = Room::new();
    let key_id = room.world.linked().key_id;
    room.ask(Job::Unlink {
        key_id: key_id.clone(),
    });
    assert_ne!(room.make_link().key_id, key_id);
    assert!(matches!(room.done(1)[..], [Done::Unlinked(_)]));
}

/// The site of the link is the one to tell, also where a new link would go to another one.
#[test]
fn the_site_of_the_old_link_is_told() {
    let room = Room::new();
    let key_id = room.world.linked().key_id;
    let other = site_address("https://example.com").unwrap();
    room.world.home().save_site(&other).unwrap();
    let came = room.does(Job::Unlink { key_id });
    assert!(
        matches!(came, Done::Unlinked(ref came) if came.told),
        "{came:?}"
    );
    assert_eq!(room.world.paths(), ["/v1/unlink"]);
    // For that other one nobody agreed.
    room.start_link();
    assert_eq!(room.link_ends(), Err(NotLinked::NotAgreed));
}

/// A no comes while the yes still waits for the reader. The no stands.
#[test]
fn the_last_answer_stands() {
    let room = Room::new();
    let world = &room.world;
    world.linked();
    let key_id = world.link().unwrap().key_id;
    let skips = |link: &mut Link| link.remember_skip(&[BRAVO]);
    world.home().change_link(&key_id, skips).unwrap();
    let choose = |uid, send| Job::Choose {
        key_id: key_id.clone(),
        uid,
        send,
    };
    world.hang("reader");
    room.ask(choose(BRAVO, true));
    world.waits_for("reader");
    // Two others are answered meanwhile, and nobody is asked for them.
    room.ask(choose(ALPHA, false));
    at_once("Alpha is not sent", || {
        world.link().unwrap().choice(ALPHA) == Choice::Never
    });
    room.ask(choose(CHARLIE, true));
    at_once("Charlie is sent", || {
        world.link().unwrap().choice(CHARLIE) == Choice::Send
    });
    room.ask(choose(BRAVO, false));
    assert_eq!(room.done(3), [Done::Kept, Done::Kept, Done::Kept]);
    world.answer("reader");
    room.done(1);
    assert_eq!(world.link().unwrap().choice(BRAVO), Choice::Skipped);
    // And a yes that nobody takes back counts.
    room.ask(choose(BRAVO, true));
    assert_eq!(room.done(1), [Done::Kept]);
    assert_eq!(world.link().unwrap().choice(BRAVO), Choice::Send);
    assert_eq!(world.plays().unskipped, [BRAVO, BRAVO]);
}

#[test]
fn home_assistant_off_waits_for_nobody() {
    let room = Room::new();
    let world = &room.world;
    let connect = || Job::Connect {
        address: Secret::new(HA.to_owned()),
        key: Secret::new(ha_key()),
    };
    world.hang("home assistant");
    room.ask(connect());
    world.waits_for("home assistant");
    room.ask(Job::HomeAssistantOff);
    let done = room.done(2);
    assert!(done.contains(&Done::HomeAssistantOff(OffOutcome::Off)));
    let connected = |done: &&Done| matches!(done, Done::Connected(_));
    let gave_up = done.iter().find(connected).unwrap();
    assert_ne!(*gave_up, Done::Connected(SetupOutcome::Connected));
    assert!(!world.folder.join("ha.bin").exists());
    assert_ne!(world.setting("ha")["on"], json!(true));
    world.answer("home assistant");
    assert_eq!(
        room.does(connect()),
        Done::Connected(SetupOutcome::Connected)
    );
    assert!(HaKeyFile(&world.home()).load().unwrap().is_some());
    assert!(matches!(room.does(Job::TestMessage), Done::Tested(_)));
    assert_eq!(world.plays().messages, 3);
    room.does(Job::HomeAssistantOff);
    assert!(!world.folder.join("ha.bin").exists());
}

/// Whoever is on the screen was not answered about, and ticking the box is no answer either.
#[test]
fn the_box_is_for_new_characters_alone() {
    let room = Room::new();
    let world = &room.world;
    let key_id = world.linked().key_id;
    world.plays().shown.characters = vec![Character {
        uid: BRAVO,
        seen: None,
        in_world: false,
        choice: Choice::NotAsked,
        sent: None,
    }];
    let send_new = |on| Job::SendNew {
        key_id: key_id.clone(),
        on,
    };
    assert_eq!(room.does(send_new(true)), Done::Kept);
    let first_seen = |uid: u64| {
        let meet = |link: &mut Link| link.meet(&[uid], &[], true);
        world.home().change_link(&key_id, meet).unwrap();
        world.link().unwrap().choice(uid)
    };
    assert_eq!(first_seen(BRAVO), Choice::NotAsked);
    assert_eq!(first_seen(CHARLIE), Choice::Send);
    assert_eq!(room.does(send_new(false)), Done::Kept);
    assert!(!world.link().unwrap().send_new);
    assert_eq!(first_seen(CHARLIE + 1), Choice::NotAsked);
    let other = Job::SendNew {
        key_id: String::from("another"),
        on: true,
    };
    assert_eq!(room.does(other), Done::OtherLink);
}

// ---- The notice, and the other jobs ----

/// Before the yes nobody is asked for anything.
#[test]
fn nothing_is_reached_before_the_yes() {
    let room = Room::new();
    let world = &room.world;
    let host = world.site().host().to_owned();
    let agree = |site: &str, agreed| Job::Agree {
        site: site.to_owned(),
        answer: Answer {
            agreed,
            share: false,
        },
    };
    set(&world.home(), "consent", json!({"agreed": false}));
    let check = || {
        room.start_link();
        assert_eq!(room.link_ends(), Err(NotLinked::NotAgreed));
        let connect = Job::Connect {
            address: Secret::new(HA.to_owned()),
            key: Secret::new(ha_key()),
        };
        assert_eq!(room.does(connect), Done::NotAgreed);
        assert_eq!(room.does(Job::TestMessage), Done::NotAgreed);
        assert_eq!(room.does(Job::StartReader), Done::NotAgreed);
        assert_eq!(room.does(Job::Share(true)), Done::NotAgreed);
        assert!(matches!(room.does(Job::Preview(None)), Done::NoPreview(_)));
        let plays = world.plays();
        assert_eq!((plays.connects, plays.messages), (0, 0));
        assert!(plays.opened.is_empty() && plays.keys.is_empty());
        assert_eq!(world.door().connections, 0);
    };
    check();
    assert_eq!(room.does(agree("example.com", true)), Done::OtherSite);
    check();
    assert_eq!(room.does(agree(&host, true)), Done::Kept);
    assert_eq!(room.does(Job::StartReader), Done::Reader(Ok(())));
    assert_eq!(room.does(Job::Share(true)), Done::Kept);
    // Who takes the yes back links nothing.
    room.start_link();
    room.question();
    room.ask(agree(&host, false));
    assert_eq!(room.link_ends(), Err(NotLinked::Cancelled));
    assert!(!world.has_key());
}

/// Setup ends this program itself, and only after the person's yes. So it is waited for, and a
/// double click opens no second one.
#[test]
fn setup_opens_once_and_is_waited_for() {
    for (job, step) in [
        (Job::Remove, SetupStep::Uninstall),
        (Job::Repair, SetupStep::Install),
    ] {
        let room = Room::new();
        for came in [Setup::NotThere, Setup::Ended(1)] {
            room.world.plays().setup = came;
            assert_eq!(room.does(job.clone()), Done::Setup(came));
            assert_eq!(room.world.plays().steps.pop(), Some(step));
        }
        room.world.plays().setup_asks = true;
        room.ask(job.clone());
        at_once("setup asks", || !room.world.plays().steps.is_empty());
        assert!(!room.jobs.ask(job) && !room.jobs.ask(Job::OthersRead(true)));
        assert_eq!(room.world.plays().steps, [step]);
        // The question may stand there for an hour. Everything else goes on.
        assert!(!room.jobs.busy());
        assert!(matches!(room.does(Job::Report), Done::Report(_)));
        // The person says yes, and setup has this program end. It waits for nobody then.
        room.jobs.end();
        assert_eq!(room.done(1), [Done::Setup(Setup::Opened)]);
        assert!(!room.jobs.ask(Job::Remove));
    }
}

/// That step replaces no file of this program, so the program goes on.
#[test]
fn others_may_read_and_this_one_goes_on() {
    let room = Room::new();
    for (on, step) in [(true, SetupStep::RawOn), (false, SetupStep::RawOff)] {
        for came in [Setup::NotThere, Setup::Ended(1), Setup::Ended(0)] {
            room.world.plays().setup = came;
            assert_eq!(room.does(Job::OthersRead(on)), Done::OthersRead(came));
            assert_eq!(room.world.plays().steps.pop(), Some(step));
        }
    }
    // The person leaves setup's question where it is, and ends the program.
    room.world.plays().setup_asks = true;
    room.ask(Job::OthersRead(true));
    at_once("setup asks", || !room.world.plays().steps.is_empty());
    room.jobs.end();
    assert_eq!(room.done(1), [Done::OthersRead(Setup::Opened)]);
}

#[test]
fn one_short_job_at_a_time() {
    let room = Room::new();
    let world = &room.world;
    world.linked();
    world.hang("reader");
    room.ask(Job::StartReader);
    world.waits_for("reader");
    assert!(room.jobs.busy());
    assert!(!room.jobs.ask(Job::Report) && !room.jobs.ask(Job::LastSent));
    // What only changes a file is taken.
    assert_eq!(room.does(Job::TellOfNew(false)), Done::Kept);
    assert_eq!(room.does(Job::ToldOfClosing), Done::Kept);
    assert_eq!(world.setting("tell_of_new"), json!(false));
    assert_eq!(world.setting("told_of_closing"), json!(true));
    world.answer("reader");
    assert_eq!(room.done(1), [Done::Reader(Ok(()))]);
    assert!(!room.jobs.busy());
    assert_eq!(room.does(Job::LastSent), Done::LastSent(None));
}

#[test]
fn the_sign_in_is_kept_as_windows_took_it() {
    let room = Room::new();
    assert_eq!(room.does(Job::SignIn(true)), Done::Kept);
    assert_eq!(room.world.setting("start"), json!("windows"));
    room.world.plays().windows_refuses = true;
    assert!(matches!(room.does(Job::SignIn(false)), Done::Windows(_)));
    assert_eq!(room.world.setting("start"), json!("windows"));
    room.world.plays().windows_refuses = false;
    assert_eq!(room.does(Job::SignIn(false)), Done::Kept);
    assert_eq!(room.world.setting("start"), json!("ask"));
    assert_eq!(room.world.plays().sign_in, [true, false]);
}

#[test]
fn pages_are_opened() {
    let room = Room::new();
    let site = room.world.site().to_string();
    for (place, done) in [
        (Place::MyData, Done::Kept),
        (Place::Options, Done::Kept),
        (Place::HowToLink, Done::Kept),
        (Place::TimeSettings, Done::Kept),
        (Place::HomeAssistantHelp, Done::NoPage),
    ] {
        assert_eq!(room.does(Job::Open(place)), done);
    }
    let pages = ["/my", "/my#options", "/my#how-to-link"].map(|page| format!("{site}{page}"));
    let opened = room.world.plays().opened.clone();
    assert_eq!(opened[..3], pages);
    assert_eq!(opened[3..], ["time"]);
}

// ---- What must not be written down ----

/// Everything that names somebody or opens something goes through the jobs, and then nothing of
/// it is in the report, in the log, or in what a failed test would print.
#[test]
fn no_name_and_no_key_is_written_down() {
    let room = Room::new();
    let world = &room.world;
    world.door().account = String::from("zulu-account");
    let (mut printed, mut secrets) = (String::new(), vec![]);
    let mut see = |what: &dyn std::fmt::Debug| printed += &format!("{what:?}\n");
    let typed = Secret::new(String::from("0123-4567-89ab-cdef"));
    see(&Job::TypedCode(typed));
    room.start_link();
    let question = |at: &Linking| matches!(at, Linking::Question { .. });
    let mut seen = vec![];
    until("the question", || {
        let at = room.jobs.linking();
        seen.push(at.clone());
        question(&at)
    });
    for at in &seen {
        see(at);
        if let Linking::Waiting { code, .. } = at {
            secrets.push(code.clone());
        }
    }
    let yes = Job::SaysYes {
        attempt: 1,
        yes: true,
    };
    room.ask(yes);
    assert_eq!(room.link_ends(), Ok(()));
    see(&room.jobs.linking());
    let link = world.link().unwrap();
    assert_eq!(link.account, "zulu-account");
    world.plays().shown = Shown {
        now: NOW,
        site: link.site.host().to_owned(),
        label: String::from("Desk of Bravo"),
        agreed: true,
        link: Some(ccomem_app::shown::Linked {
            key_id: link.key_id.clone(),
            account: link.account.clone(),
            site_name: link.site_name.clone(),
            goes_to: link.upload.to_string(),
            ..Default::default()
        }),
        characters: vec![Character {
            uid: ALPHA,
            seen: Some(ccomem_app::shown::Seen {
                uid: ALPHA,
                name: String::from("Alpha"),
                ..Default::default()
            }),
            in_world: true,
            choice: Choice::Send,
            sent: None,
        }],
        home_assistant: ccomem_app::shown::HomeAssistant::On {
            address: HA.to_owned(),
            encrypted: false,
        },
        log: vec![ccomem_app::shown::Entry {
            time: NOW,
            text: String::from("Alpha was sent"),
        }],
        ..Shown::default()
    };
    let choose = Job::Choose {
        key_id: link.key_id.clone(),
        uid: BRAVO,
        send: true,
    };
    let connect = Job::Connect {
        address: Secret::new(HA.to_owned()),
        key: Secret::new(ha_key()),
    };
    let sent = world.home().sent();
    std::fs::create_dir_all(&sent).unwrap();
    std::fs::write(sent.join("7.json"), "{\"name\": \"Alpha\"}").unwrap();
    for job in [choose, connect, Job::TestMessage, Job::Preview(Some(ALPHA))] {
        see(&job);
        see(&room.does(job));
    }
    see(&room.does(Job::LastSent));
    world.home().note(NOW, "sent", "", 12);
    world.home().note(NOW, "skip", "", ALPHA);
    let Done::Report(report) = room.does(Job::Report) else {
        panic!("no report");
    };
    assert!(report.contains("Linked: yes") && report.contains("sent 12"));
    see(&Done::Report(report.clone()));
    let unlink = Job::Unlink {
        key_id: link.key_id.clone(),
    };
    see(&unlink);
    see(&room.does(unlink));
    let log = std::fs::read_to_string(world.folder.join("app.log")).unwrap();
    let port = world.door().port.to_string();
    secrets.extend([
        link.key_id,
        link.key_name,
        link.account,
        link.site_name,
        port,
        ha_key(),
        CODE.to_owned(),
        String::from("0123-4567"),
        BRAVO.to_string(),
        String::from("192.168"),
        String::from("127.0.0.1"),
        String::from("Alpha"),
        String::from("Bravo"),
    ]);
    secrets.extend(world.plays().opened.iter().cloned());
    assert!(secrets.len() > 14, "the check code was never seen");
    for secret in secrets {
        for text in [&printed, &report, &log] {
            assert!(!text.contains(&secret), "{secret} in {text}");
        }
    }
    // The log of this test was given one id, as no part of the program does.
    assert!(log.contains(&ALPHA.to_string()));
    assert!(!report.contains(&ALPHA.to_string()) && !printed.contains(&ALPHA.to_string()));
}
