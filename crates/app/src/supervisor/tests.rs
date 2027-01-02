//! The threads of the program that stays, with a folder of the test's own. Nobody agreed to a
//! notice there, unless a test says so.

use super::*;
use crate::address::upload_address;
use crate::proto::b64u_encode;
use crate::state::{App, Link};
use ccomem_ports::Store;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How long a thread has for what a test waits for.
const LONG: Duration = Duration::from_secs(20);

struct Test {
    folder: PathBuf,
    wakes: Arc<AtomicUsize>,
    supervisor: Supervisor,
}

fn folder() -> PathBuf {
    let random = ccomem_win_user::random(8).unwrap();
    let random: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    std::env::temp_dir().join(format!("ccomem-test-{random}"))
}

fn set(home: &Home, key: &str, value: Value) {
    home.store().unwrap().set(key, Some(value)).unwrap();
}

/// A yes to the notice for the site that every build begins with.
fn agree(home: &Home) {
    let site = home.site_in_use().unwrap();
    let version = ccomem_notice::NOTICE_VERSION;
    let yes = json!({"agreed": true, "share": false, "version": version, "at": 7,
        "site": site.host()});
    set(home, "consent", yes);
}

fn key_id(byte: u8) -> String {
    b64u_encode(&[byte; 32])
}

/// A link of this PC, with a made-up key.
fn link(home: &Home) {
    let site = home.site_in_use().unwrap();
    let link = Link {
        upload: upload_address(&site.to_string(), &site).unwrap(),
        site,
        site_name: String::from("Example"),
        key_name: String::from("ccomem-device-00000000"),
        key_id: key_id(1),
        account: String::from("alpha"),
        number: 7,
        resend: String::new(),
        skip: vec![],
        allowed: vec![],
        refused: vec![],
        sightings: false,
        linked_at: None,
        send_new: false,
        met: vec![],
        met_all: true,
        other: Default::default(),
    };
    home.save_link(&link).unwrap();
}

impl Test {
    fn new(before: impl FnOnce(&Home)) -> Test {
        let folder = folder();
        Test::with(folder.clone(), Start::in_folder(folder), before)
    }

    fn with(folder: PathBuf, start: Start, before: impl FnOnce(&Home)) -> Test {
        let home = Home::new(folder.clone());
        before(&home);
        let held = home.hold(App::Background).unwrap().unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let counts = Arc::clone(&wakes);
        let wake = move || _ = counts.fetch_add(1, Ordering::SeqCst);
        Test {
            folder,
            wakes,
            supervisor: Supervisor::telling(start, Arc::new(held), Box::new(wake)),
        }
    }

    fn home(&self) -> Home {
        Home::new(self.folder.clone())
    }

    fn until(&self, what: &str, done: impl Fn(&Shown) -> bool) {
        let started = Instant::now();
        while !done(&self.supervisor.shown()) {
            let shown = self.supervisor.shown();
            assert!(started.elapsed() < LONG, "waited for {what}: {shown:#?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn wakes(&self) -> usize {
        self.wakes.load(Ordering::SeqCst)
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        self.supervisor.end();
        let _may_not_be_there = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn before_the_yes_it_knows_and_keeps_still() {
    let test = Test::new(|_| {});
    test.until("the first look", |shown| shown.life == Life::Going);
    let shown = test.supervisor.shown();
    assert!(!shown.agreed && shown.characters.is_empty() && shown.link.is_none());
    assert_eq!(shown.facts, Facts::default());
    assert!(shown.tell_of_new && !shown.told_of_closing);
    // The line in the log about that may still be on its way.
    std::thread::sleep(FILES * 2);
    let wakes = test.wakes();
    std::thread::sleep(FILES * 3);
    assert_eq!(test.wakes(), wakes);
    // A look that somebody asked for wakes nobody either, when it finds the same.
    test.supervisor.look_again();
    std::thread::sleep(FILES / 2);
    assert_eq!(test.wakes(), wakes);
    assert_eq!(test.supervisor.shown().log.len(), 1);
}

/// A link from before can be seen, and so be ended, also where the notice is not agreed to. Nobody
/// is asked about a character then.
#[test]
fn a_link_is_shown_before_the_yes_too() {
    let test = Test::new(|_| {});
    test.until("the first look", |shown| shown.life == Life::Going);
    link(&test.home());
    test.until("the link", |shown| shown.link.is_some());
    let shown = test.supervisor.shown();
    assert!(!shown.agreed && shown.characters.is_empty());
    assert_eq!(shown.facts, Facts::default());
}

/// What another program changes is seen without a word from anybody.
#[test]
fn a_changed_file_is_noticed() {
    let test = Test::new(|_| {});
    test.until("the first look", |shown| shown.life == Life::Going);
    agree(&test.home());
    test.until("the yes", |shown| shown.agreed);
    set(&test.home(), "tell_of_new", json!(false));
    set(&test.home(), "told_of_closing", json!(true));
    test.until("the choices", |shown| {
        !shown.tell_of_new && shown.told_of_closing
    });
    std::fs::write(test.folder.join("settings.json"), "{").unwrap();
    test.until("the trouble", |shown| {
        shown
            .trouble
            .is_some_and(|error| error.name == "settings.json")
    });
    // What was known before still stands, but for the trouble.
    assert!(test.supervisor.shown().told_of_closing);
}

/// The work has what it needs: no loop runs, and the proof that this is the one app.
#[test]
fn work_waits_until_the_loop_rests() {
    let test = Test::new(agree);
    let resting = || test.supervisor.inside.lock().resting;
    let gave = test.supervisor.without_loop(|_held: &Held| {
        assert!(resting());
        std::thread::sleep(Duration::from_millis(50));
        assert!(resting());
        7
    });
    assert_eq!(gave, 7);
    // It goes on also after work that failed.
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        test.supervisor.without_loop(|_| panic!("made up"));
    }));
    assert!(failed.is_err());
    assert_eq!(test.supervisor.inside.lock().rests, 0);
    assert_eq!(test.supervisor.without_loop(|_| 8), 8);
}

#[test]
fn two_pieces_of_work_follow_one_another() {
    let test = Test::new(|_| {});
    let at_work = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                test.supervisor.without_loop(|_| {
                    assert_eq!(at_work.fetch_add(1, Ordering::SeqCst), 0);
                    std::thread::sleep(Duration::from_millis(20));
                    at_work.fetch_sub(1, Ordering::SeqCst);
                });
            });
        }
    });
}

/// Nobody waits for a loop that has ended, also not one who comes later.
#[test]
fn after_the_end_work_is_still_done() {
    let test = Test::new(agree);
    let started = Instant::now();
    test.supervisor.end();
    test.supervisor.end();
    assert_eq!(test.supervisor.without_loop(|_| 7), 7);
    assert!(started.elapsed() < Duration::from_secs(3));
}

/// The site is not asked again and again after it ended a link, also where the disk took no word
/// of that. Another link, and Home Assistant, still give something to do.
#[test]
fn an_end_that_was_not_kept_counts() {
    let folder = folder();
    let home = Home::new(folder.clone());
    link(&home);
    agree(&home);
    let works = |ended| matches!(to_do(&home, ended), ToDo::Work);
    let ended = (key_id(1), End::Unlinked);
    let other = (key_id(2), End::Unlinked);
    let (before, same, another) = (works(None), works(Some(&ended)), works(Some(&other)));
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!((before, same, another), (true, false, true));
}

/// The real loop with a stand-in for the reader, which reads on all the time.
#[cfg(feature = "stand-in")]
#[test]
fn nobody_is_woken_while_only_time_goes_by() {
    use crate::ports::HaKeyFile;
    use ccomem_ports::KeyFile;
    use ccomem_win_user::StandInPipe;

    let looks = Arc::new(AtomicUsize::new(0));
    let counts = Arc::clone(&looks);
    let answers = move |request: &str| {
        let rev = counts.fetch_add(1, Ordering::SeqCst);
        let bag = json!({"ts": 5 + rev, "items": []});
        let clients = json!([{"pid": 4, "build": "1108", "known": true, "image": null,
            "character": 1_000_001}]);
        let characters = json!([{"uid": 1_000_001, "name": "Alpha", "level": 70,
            "seen": 5 + rev, "sections": {"bag": bag}}]);
        let counted = json!({"seen": 1, "read": 1, "no_character": 0, "unknown_build": 0,
            "unreadable": 0, "stopped": 0, "refused": 0, "elevated": 0, "listening": 1,
            "own_message": [4]});
        let answer = match request {
            "info" => json!({"ok": true, "api": 1, "program": "0.1.0", "raw": false,
                "builds": {"serial": 1}, "rev": rev, "game_clients": counted}),
            "clients" => json!({"ok": true, "clients": clients}),
            _ => json!({"ok": true, "rev": rev, "builds": {"serial": 1},
                "online": [1_000_001], "characters": characters}),
        };
        answer.to_string()
    };
    let name = folder().file_name().unwrap().to_string_lossy().into_owned();
    let pipe = StandInPipe::start(&name, answers).unwrap();
    let folder = folder();
    let test = Test::with(
        folder.clone(),
        Start::with_stand_in(folder, pipe.name()),
        |home| {
            agree(home);
            HaKeyFile(home)
                .save("made-up-".repeat(3).as_bytes())
                .unwrap();
            // Nobody listens at this port.
            let ha = json!({"address": "http://127.0.0.1:9", "on": true});
            set(home, "ha", ha);
        },
    );
    test.until("the character", |shown| shown.characters.len() == 1);
    test.until("the message that failed", |shown| {
        shown.facts.tried.is_some()
    });
    std::thread::sleep(FILES * 2);
    let (wakes, before) = (test.wakes(), looks.load(Ordering::SeqCst));
    std::thread::sleep(Duration::from_secs(12));
    assert!(looks.load(Ordering::SeqCst) > before, "it did not look");
    assert_eq!(test.wakes(), wakes, "{:#?}", test.supervisor.shown());
    let shown = test.supervisor.shown();
    assert!(shown.characters[0].in_world);
    assert_eq!(shown.facts.reader, GameReader::Running);
    assert_eq!(shown.facts.game.unwrap().read, 1);
}
