//! States of the program that are made up: for the tests of the window, and for its pictures.

// The tests and the pictures each use their own part of this.
#![allow(dead_code)]

use ccomem_app::home_assistant::Tried;
use ccomem_app::jobs::{Done, Job, Linking};
use ccomem_app::link::NotLinked;
use ccomem_app::overview::Starts;
use ccomem_app::reader::Counts;
use ccomem_app::shown::{
    Came, Character, Entry, Facts, GameReader, HomeAssistant, Life, Linked, Seen, Shown, Upload,
};
use ccomem_app::state::Choice;
use ccomem_app::window::Behind;
use ccomem_win_user::{LocalTime, SignIn};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

pub const MINUTE: u64 = 60;
pub const HOUR: u64 = 60 * MINUTE;
pub const DAY: u64 = 24 * HOUR;

/// The evening of 1 January 2027, 22:46:00 by [`clock`].
pub const NOW: u64 = 20_454 * DAY + 22 * HOUR + 46 * MINUTE;

pub const KEY_ID: &str = "the-first-link";
pub const SITE: &str = "cco.ccoverwatch.com";

/// What a clock without a time zone shows, in the days around [`NOW`].
pub fn clock(unix: u64) -> Option<LocalTime> {
    let (year, month, day) = match unix / DAY {
        20_453 => (2026, 12, 31),
        20_454 => (2027, 1, 1),
        20_455 => (2027, 1, 2),
        _ => return None,
    };
    Some(LocalTime {
        year,
        month,
        day,
        hour: (unix % DAY / HOUR) as u8,
        minute: (unix % HOUR / MINUTE) as u8,
        second: (unix % MINUTE) as u8,
    })
}

pub fn counts(seen: u64) -> Counts {
    Counts {
        seen,
        read: seen,
        no_character: 0,
        unknown_build: 0,
        unreadable: 0,
        stopped: 0,
        refused: 0,
        elevated: 0,
        listening: seen,
        own_message: seen,
    }
}

pub fn character(uid: u64, name: &str, level: u64, choice: Choice) -> Character {
    Character {
        uid,
        seen: Some(Seen {
            uid,
            name: name.to_owned(),
            level,
            time: NOW - 20,
            warehouses: true,
            banks: true,
        }),
        in_world: false,
        choice,
        sent: None,
    }
}

pub fn alpha(choice: Choice) -> Character {
    character(1, "Alpha", 130, choice)
}

pub fn bravo(choice: Choice) -> Character {
    character(2, "Bravo", 127, choice)
}

pub fn charlie(choice: Choice) -> Character {
    character(3, "Charlie", 98, choice)
}

/// The program goes on, and the notice is agreed. There is no link.
pub fn agreed() -> Shown {
    Shown {
        now: NOW,
        life: Life::Going,
        read: true,
        site: SITE.to_owned(),
        agreed: true,
        label: "My PC".to_owned(),
        sign_in: Some(SignIn::On),
        reader_starts: Some(Starts::WithWindows),
        others_read: Some(false),
        tell_of_new: true,
        ..Shown::default()
    }
}

/// It is linked, the game runs, and these characters are known. The first is in the world.
pub fn linked(mut characters: Vec<Character>) -> Shown {
    let mut in_world = Vec::new();
    if let Some(first) = characters.first_mut() {
        first.in_world = true;
        in_world.push(first.uid);
    }
    Shown {
        link: Some(Linked {
            key_id: KEY_ID.to_owned(),
            account: "delta".to_owned(),
            site_name: SITE.to_owned(),
            goes_to: SITE.to_owned(),
            since: Some(NOW - HOUR),
            send_new: false,
            ended: None,
        }),
        characters,
        facts: Facts {
            reader: GameReader::Running,
            game: Some(counts(1)),
            in_world,
            ..Facts::default()
        },
        ..agreed()
    }
}

/// Two are sent, one is not, and the site took the last upload.
pub fn good() -> Shown {
    let (mut alpha, mut bravo) = (alpha(Choice::Send), bravo(Choice::Send));
    alpha.sent = Some(NOW - 70);
    (bravo.sent, bravo.in_world) = (Some(NOW - 70), true);
    let mut charlie = charlie(Choice::Never);
    if let Some(seen) = &mut charlie.seen {
        seen.time = NOW - 30 * HOUR;
    }
    let mut shown = linked(vec![alpha, bravo, charlie]);
    shown.facts.in_world = vec![1, 2];
    shown.facts.game = Some(counts(2));
    shown.facts.upload = upload(Came::Taken);
    shown
}

/// The last upload was 70 seconds ago, and came to this.
pub fn upload(came: Came) -> Upload {
    Upload {
        time: Some(NOW - 70),
        came,
        characters: 2,
        taken_before: true,
        ..Upload::default()
    }
}

pub fn with_upload(came: Came) -> Shown {
    let mut shown = good();
    shown.facts.upload = upload(came);
    shown
}

pub fn home_assistant() -> HomeAssistant {
    HomeAssistant::On {
        address: "http://homeassistant.local:8123".to_owned(),
        encrypted: false,
    }
}

pub fn tried(word: &str) -> Option<Tried> {
    Some(Tried::read(NOW - 65, word).expect("a known word"))
}

/// No link, and Home Assistant takes the messages.
pub fn at_home() -> Shown {
    let mut shown = linked(vec![alpha(Choice::NotAsked)]);
    shown.link = None;
    shown.home_assistant = home_assistant();
    shown.facts.tried = tried("taken");
    shown
}

pub fn log() -> Vec<Entry> {
    let rows = [
        (70, "Something new was sent. The site has it."),
        (130, "You allowed Alpha to be sent."),
        (700, "New character: Alpha. It waits for your answer."),
        (720, "1 character is read."),
        (810, "CCOmem reads and sends."),
        (870, "The game reader is there."),
        (871, "CCOmem started."),
        (25 * HOUR, "CCOmem ended."),
    ];
    rows.map(|(ago, text)| Entry {
        time: NOW - ago,
        text: text.to_owned(),
    })
    .to_vec()
}

pub fn waiting() -> Linking {
    Linking::Waiting {
        code: "7K4M92".to_owned(),
        left: Duration::from_secs(271),
        goes_to: SITE.to_owned(),
        address: None,
        may_type: false,
        wrong: false,
    }
}

pub fn last_question() -> Linking {
    Linking::Question {
        attempt: 3,
        account: "delta".to_owned(),
        site: SITE.to_owned(),
    }
}

/// It is over, and nothing of it is left at the site.
pub fn ended(came: Result<(), NotLinked>) -> Linking {
    Linking::Ended {
        came,
        site_knows: true,
    }
}

/// A body as it is sent, with one character.
pub fn body() -> Vec<u8> {
    let piece = r#"{"dura":4100,"effect":0,"enchant":12,"legendary":0,"max_dura":5200,"plus":3,"socket1":255,"socket2":0,"type":111003,"uid":500001}"#;
    let item = r#"{"dura":1,"enchant":0,"legendary":0,"max_dura":1,"plus":0,"slot":0,"socket1":0,"socket2":0,"type":1088001,"uid":500002}"#;
    format!(
        "{{\"builds\":{{\"serial\":2}},\"characters\":[{{\"level\":130,\"name\":\"Alpha\",\
         \"sections\":{{\"bag\":{{\"items\":[{item},{item}],\"ts\":1900000020}},\
         \"silver\":{{\"amount\":250,\"ts\":1900000030}},\
         \"worn\":{{\"pieces\":[{piece},null,{piece}],\"ts\":1900000010}}}},\
         \"seen\":1900000058,\"uid\":1000001}}],\"format\":1,\"full\":true,\
         \"made\":1900000060,\"program\":\"0.2.0\"}}"
    )
    .into_bytes()
}

/// A program that is made up. What the window asked it for is written down.
pub struct MadeUp {
    pub shown: RefCell<Shown>,
    pub linking: RefCell<Linking>,
    pub done: RefCell<Vec<Done>>,
    pub busy: Cell<bool>,
    /// A site is still told that an old link is off.
    pub telling: Cell<bool>,
    pub asked: RefCell<Vec<Job>>,
    pub looked_again: Cell<usize>,
    pub running: Cell<Duration>,
}

impl MadeUp {
    pub fn new(shown: Shown) -> Rc<MadeUp> {
        Rc::new(MadeUp {
            shown: RefCell::new(shown),
            linking: RefCell::new(Linking::No),
            done: RefCell::default(),
            busy: Cell::new(false),
            telling: Cell::new(false),
            asked: RefCell::default(),
            looked_again: Cell::new(0),
            running: Cell::new(Duration::from_secs(100)),
        })
    }
}

/// The same, as the window takes it.
pub struct Given(pub Rc<MadeUp>);

impl Behind for Given {
    fn shown(&self) -> Shown {
        self.0.shown.borrow().clone()
    }

    fn look_again(&self) {
        self.0.looked_again.set(self.0.looked_again.get() + 1);
    }

    fn ask(&self, job: Job) -> bool {
        if self.0.busy.get() {
            return false;
        }
        self.0.asked.borrow_mut().push(job);
        true
    }

    fn busy(&self) -> bool {
        self.0.busy.get()
    }

    fn linking(&self) -> Linking {
        self.0.linking.borrow().clone()
    }

    fn telling(&self) -> bool {
        self.0.telling.get()
    }

    fn done(&self) -> Vec<Done> {
        self.0.done.take()
    }

    fn clock(&self, unix: u64) -> Option<LocalTime> {
        clock(unix)
    }

    fn running(&self) -> Duration {
        self.0.running.get()
    }
}
