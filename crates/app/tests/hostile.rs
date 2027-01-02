//! Attacks on the whole app: a notice that was almost agreed to, files that
//! are not what they should be, a reader that answers nonsense or nothing,
//! and commands that meet each other.

mod common;

use ccomem_app::state::{App, Home};
#[cfg(not(feature = "stand-in"))]
use std::path::Path;
use std::path::PathBuf;
#[cfg(not(feature = "stand-in"))]
use std::process::Command;

/// A folder of one test, removed when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        let name = format!("ccomem-test-{}", common::random_text());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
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

#[test]
fn of_two_at_once_one_gets_the_lock() {
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                let folder = Folder::new();
                for round in 0..25 {
                    let both = std::sync::Barrier::new(2);
                    let one = || {
                        both.wait();
                        folder.home().only_app().unwrap()
                    };
                    let (first, second) = std::thread::scope(|pair| {
                        let (first, second) = (pair.spawn(one), pair.spawn(one));
                        (first.join().unwrap(), second.join().unwrap())
                    });
                    assert!(first.is_some() != second.is_some(), "round {round}");
                }
            });
        }
    });
}

/// A power cut can leave the lock of an app without a window behind, with its
/// mark in it. The next app runs in a console, and must not count as the other
/// kind: after a link it would be started again without a window.
#[test]
fn an_old_mark_says_nothing_of_a_new_app() {
    let folder = Folder::new();
    std::fs::write(folder.0.join("run.lock"), "b").unwrap();
    let _held = folder.home().only_app().unwrap().unwrap();
    assert_eq!(folder.home().running_app(), Some(App::Console));
}

/// A command that looks while an app without a window begins or ends must never
/// take it for one in a console: it would not start it again after a link.
#[test]
fn app_without_a_window_is_one_from_start() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let folder = Folder::new();
    let ended = AtomicBool::new(false);
    let seen = std::thread::scope(|scope| {
        let look = scope.spawn(|| {
            let mut seen = Vec::new();
            while !ended.load(Ordering::SeqCst) {
                seen.extend(folder.home().running_app());
            }
            seen
        });
        for _ in 0..200 {
            let _held = folder.home().run_as(App::Background);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        ended.store(true, Ordering::SeqCst);
        look.join().unwrap()
    });
    assert!(seen.contains(&App::Background));
    assert!(!seen.contains(&App::Console));
}

/// A command such as `ccomem link` keeps every app from starting while it
/// works. It is no running app, and nobody has to end it.
#[test]
fn a_command_at_work_is_no_running_app() {
    let folder = Folder::new();
    let held = folder.home().keep_apps_out().unwrap();
    assert!(held.is_some());
    assert_eq!(folder.home().running_app(), None);
    assert!(folder.home().run_as(App::Console).unwrap().is_none());
    assert!(folder.home().keep_apps_out().unwrap().is_none());
    drop(held);
    assert!(folder.home().run_as(App::Console).unwrap().is_some());
}

/// Some editors put a mark at the start of a file. `link.json` may have it.
#[test]
fn an_editors_mark_does_not_break_settings() {
    let folder = Folder::new();
    let text = "\u{feff}{\"label\": \"Desk\"}";
    std::fs::write(folder.0.join("settings.json"), text).unwrap();
    let label = folder.home().settings().map(|kept| kept.label().to_owned());
    assert_eq!(label.as_deref(), Ok("Desk"));
}

/// Both programs, built the way a release is, ask Windows to leave their
/// memory out of a report about a crash. A debug build would not do here: it
/// also holds the names of calls that nothing makes.
#[cfg(not(feature = "stand-in"))]
#[test]
fn both_keep_memory_out_of_reports() {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("release-check");
    let built = Command::new(std::env::var_os("CARGO").expect("Cargo runs the tests"))
        .args(["build", "--release", "--locked", "--offline", "--jobs", "4"])
        .args(["--package", "ccomem-app", "--bins", "--target-dir"])
        .arg(&target)
        // Not a folder for one machine kind only, whatever the outer build was asked for.
        .env_remove("CARGO_BUILD_TARGET")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{said}");
    for program in ["ccomem.exe", "ccomemw.exe"] {
        let file = std::fs::read(target.join("release").join(program)).unwrap();
        let name = b"WerSetFlags\0";
        let found = file.windows(name.len()).any(|part| part == name);
        assert!(found, "{program}");
    }
}

/// The build that people get knows nothing of the other one's options.
#[cfg(not(feature = "stand-in"))]
#[test]
fn a_release_holds_no_word_of_other_build() {
    for program in [env!("CARGO_BIN_EXE_ccomem"), env!("CARGO_BIN_EXE_ccomemw")] {
        let file = std::fs::read(program).unwrap();
        for text in [
            "DEVELOPMENT BUILD",
            "--stand-in",
            "--no-browser",
            "--no-window",
            "--home",
        ] {
            let found = file.windows(text.len()).any(|part| part == text.as_bytes());
            assert!(!found, "{text}");
        }
    }
}

#[cfg(feature = "stand-in")]
mod built {
    use super::common::{agreed_to, random_text, set, whole};
    use super::Folder;
    use ccomem_app::address::{site_address, upload_address};
    use ccomem_app::ports::HaKeyFile;
    use ccomem_app::proto::b64u_encode;
    use ccomem_app::state::Link;
    use ccomem_ports::KeyFile;
    use ccomem_win_user::{sha256, Key, StandInPipe};
    use serde_json::{json, Value};
    use std::fs::File;
    use std::io::{ErrorKind, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    const CCOMEM: &str = env!("CARGO_BIN_EXE_ccomem");
    const CCOMEMW: &str = env!("CARGO_BIN_EXE_ccomemw");
    const NO_WINDOW: u32 = 0x0800_0000;
    const LONG: Duration = Duration::from_secs(40);
    const ALPHA: u64 = 1_000_001;

    /// One request: its path and its number.
    type Came = (String, u64);

    /// A server on 127.0.0.1 that never answers a batch, and says yes to
    /// everything else.
    struct Site {
        port: u16,
        came: Arc<Mutex<Vec<Came>>>,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl Site {
        fn start() -> Site {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let came: Arc<Mutex<Vec<Came>>> = Arc::default();
            let stop = Arc::new(AtomicBool::new(false));
            let (its_came, its_stop) = (Arc::clone(&came), Arc::clone(&stop));
            let thread = std::thread::spawn(move || {
                let mut unanswered = Vec::new();
                while !its_stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => unanswered.extend(Site::serve(stream, &its_came)),
                        Err(error) if error.kind() == ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => panic!("accept failed: {error}"),
                    }
                }
            });
            Site {
                port,
                came,
                stop,
                thread: Some(thread),
            }
        }

        /// Gives the connection back when it is left without an answer.
        fn serve(mut stream: TcpStream, came: &Mutex<Vec<Came>>) -> Option<TcpStream> {
            stream.set_nonblocking(false).unwrap();
            let limit = Some(Duration::from_secs(5));
            stream.set_read_timeout(limit).unwrap();
            let (mut bytes, mut piece) = (Vec::new(), [0u8; 4096]);
            let got = loop {
                if let Some(got) = whole(&bytes) {
                    break got;
                }
                match stream.read(&mut piece) {
                    Ok(count @ 1..) => bytes.extend_from_slice(&piece[..count]),
                    // Also a connection without a request counts.
                    _ => {
                        came.lock().unwrap().push((String::new(), 0));
                        return None;
                    }
                }
            };
            let number = got.header("X-CCOmem-Number").parse().unwrap_or(0);
            came.lock().unwrap().push((got.path.clone(), number));
            if got.path == "/v1/batch" {
                return Some(stream);
            }
            let answer = b"HTTP/1.1 200 X\r\nContent-Length: 12\r\n\r\n{\"ok\": true}";
            stream.write_all(answer).unwrap();
            None
        }

        fn came(&self) -> Vec<Came> {
            self.came.lock().unwrap().clone()
        }
    }

    impl Drop for Site {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                let _a_failed_server_fails_its_test_anyway = thread.join();
            }
        }
    }

    /// A linked PC with the notice agreed to and Alpha allowed.
    struct Pc {
        // Dropped in this order: the programs first, and the folder last.
        running: Vec<Child>,
        key: Option<KeyGuard>,
        site: Site,
        pipe: StandInPipe,
        folder: Folder,
    }

    struct KeyGuard(String);

    impl Drop for KeyGuard {
        fn drop(&mut self) {
            let _may_be_gone = Key::delete(&self.0);
        }
    }

    impl Drop for Pc {
        fn drop(&mut self) {
            for mut child in self.running.drain(..) {
                let _it_may_have_ended = child.kill().and_then(|()| child.wait().map(drop));
            }
        }
    }

    fn book(request: &str) -> String {
        let one = json!({"uid": ALPHA, "name": "Alpha", "level": 70, "seen": 1_798_700_000,
            "sections": {"silver": {"ts": 1_798_700_000, "amount": 5}}});
        let answer = match request {
            "info" => json!({"ok": true, "api": 1, "builds": {"serial": 1}, "rev": 1}),
            "clients" => json!({"ok": true, "clients": []}),
            "book" => json!({"ok": true, "rev": 1, "builds": {"serial": 1}, "online": [],
                "characters": [one]}),
            _ => json!({"ok": true}),
        };
        answer.to_string()
    }

    impl Pc {
        fn new(reader: impl Fn(&str) -> String + Send + Sync + 'static) -> Pc {
            let name = format!("ccomem-test-{}", random_text());
            let pc = Pc {
                running: vec![],
                key: None,
                site: Site::start(),
                pipe: StandInPipe::start(&name, reader).unwrap(),
                folder: Folder::new(),
            };
            let site = site_address(&format!("http://127.0.0.1:{}", pc.site.port)).unwrap();
            let home = pc.folder.home();
            home.save_site(&site).unwrap();
            set(&home, "consent", agreed_to(site.host()));
            pc
        }

        fn link(&mut self) {
            let key_name = format!("ccomem-test-{}", &random_text()[..8]);
            let key = Key::create(&key_name).unwrap();
            self.key = Some(KeyGuard(key_name.clone()));
            let home = self.folder.home();
            let site = home.settings().unwrap().site().clone();
            let link = Link {
                upload: upload_address(&site.to_string(), &site).unwrap(),
                site,
                site_name: String::from("Example"),
                key_name,
                key_id: b64u_encode(&sha256(&key.public()).unwrap()),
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
            home.save_link(&link).unwrap();
        }

        /// Sets up Home Assistant at the same server, and gives its key.
        fn set_up_ha(&self) -> String {
            let key = random_text() + &random_text();
            let home = self.folder.home();
            HaKeyFile(&home).save(key.as_bytes()).unwrap();
            let address = format!("http://127.0.0.1:{}", self.site.port);
            set(&home, "ha", json!({"address": address, "on": true}));
            key
        }

        /// Starts a program that nobody can type into.
        fn start(&mut self, program: &str, words: &[&str]) {
            let said = File::options()
                .append(true)
                .create(true)
                .open(self.folder.0.join("said.txt"))
                .unwrap();
            let child = Command::new(program)
                .args(["--stand-in", self.pipe.name()])
                .arg(std::env::current_exe().unwrap())
                .arg("--home")
                .arg(&self.folder.0)
                .args(["--no-browser", "--no-window"])
                .args(words)
                .stdin(Stdio::null())
                .stdout(said.try_clone().unwrap())
                .stderr(said)
                .creation_flags(NO_WINDOW)
                .spawn()
                .unwrap();
            self.running.push(child);
        }

        /// The status of the program that was started last. `None` when it
        /// did not end in this time.
        fn ended(&mut self, most: Duration) -> Option<i32> {
            let started = Instant::now();
            let child = self.running.last_mut().unwrap();
            while started.elapsed() < most {
                if let Some(status) = child.try_wait().unwrap() {
                    self.running.pop();
                    return status.code();
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            None
        }

        fn does(&mut self, program: &str, words: &[&str]) -> Option<i32> {
            self.start(program, words);
            self.ended(LONG)
        }

        /// Starts the program that stays, waits until it said in the log why it does nothing,
        /// and ends it. Gives that word.
        fn rests(&mut self) -> String {
            let reasons = |pc: &Pc| pc.log().matches(" loop ").count();
            let before = reasons(self);
            self.start(CCOMEMW, &["run"]);
            self.until("the reason", |pc| reasons(pc) > before);
            self.ends();
            let log = self.log();
            let (_, last) = log.rsplit_once(" loop ").unwrap();
            last.split(' ').next().unwrap().to_owned()
        }

        /// Asks the program that was started last to end.
        fn ends(&mut self) {
            let asks = self.folder.home().ask_end().unwrap();
            assert_eq!(self.ended(LONG), Some(0));
            drop(asks);
        }

        fn said(&self) -> String {
            std::fs::read_to_string(self.folder.0.join("said.txt")).unwrap()
        }

        fn log(&self) -> String {
            std::fs::read_to_string(self.folder.0.join("app.log")).unwrap_or_default()
        }

        fn until(&self, what: &str, done: impl Fn(&Pc) -> bool) {
            let started = Instant::now();
            while !done(self) {
                let text = self.said();
                assert!(started.elapsed() < LONG, "waited for {what}: {text}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    #[test]
    fn what_is_almost_a_yes_opens_nothing() {
        let mut pc = Pc::new(book);
        pc.link();
        pc.set_up_ha();
        let good = agreed_to("127.0.0.1");
        let with = |key: &str, value: Value| {
            let mut answer = good.clone();
            answer[key] = value;
            answer
        };
        let mut without_site = good.clone();
        without_site.as_object_mut().unwrap().remove("site");
        let almost = [
            with("agreed", json!("true")),
            with("agreed", json!(1)),
            with("agreed", json!(false)),
            with("version", json!(0)),
            with("version", json!("1")),
            with("site", json!("127.0.0.1.example.com")),
            with("site", json!("")),
            without_site,
            json!([good.clone()]),
            json!(good.to_string()),
        ];
        let commands = [
            &["run"][..],
            &["start"],
            &["link"],
            &["characters"],
            &["preview"],
            &["ha", "test"],
        ];
        for answer in almost {
            set(&pc.folder.home(), "consent", answer.clone());
            for words in commands {
                assert_eq!(pc.does(CCOMEM, words), Some(1), "{words:?} {answer}");
            }
            assert_eq!(pc.rests(), "not-agreed", "{answer}");
            pc.does(CCOMEM, &["status"]);
            pc.does(CCOMEM, &[]);
        }
        // Files that cannot be read keep it closed as well.
        for name in ["settings.json", "link.json"] {
            std::fs::write(pc.folder.0.join(name), "{").unwrap();
            for words in commands {
                assert_eq!(pc.does(CCOMEM, words), Some(1), "{words:?} {name}");
            }
            assert_eq!(pc.rests(), name);
        }
        assert_eq!((pc.pipe.clients(), pc.site.came()), (0, vec![]));
    }

    /// The log is all that a person has of the program without a window. It
    /// must not say that they did not agree when their file is broken.
    #[test]
    fn broken_file_not_logged_as_no_agreement() {
        let mut pc = Pc::new(book);
        std::fs::write(pc.folder.0.join("settings.json"), "{").unwrap();
        assert_eq!(pc.rests(), "settings.json");
        let log = pc.log();
        assert!(!log.contains("not-agreed"), "{log}");
    }

    /// Something of the name `run.stop` that cannot be removed must not end
    /// every run at once as if the person had asked for that.
    #[test]
    fn a_stop_file_that_stays_is_told() {
        let mut pc = Pc::new(book);
        pc.link();
        std::fs::create_dir(pc.folder.0.join("run.stop")).unwrap();
        pc.start(CCOMEM, &["run"]);
        let status = pc.ended(Duration::from_secs(5));
        let said = pc.said();
        assert!(status != Some(0) || said.contains("run.stop"), "{said}");
    }

    /// The second of two consoles that ask the app to end at once waits as
    /// the first one does.
    #[test]
    fn two_stops_at_once_both_wait() {
        let mut pc = Pc::new(book);
        let home = pc.folder.home();
        let held = home.only_app().unwrap().unwrap();
        let first = home.ask_end().unwrap();
        pc.start(CCOMEM, &["stop"]);
        std::thread::sleep(Duration::from_secs(1));
        drop((first, held));
        let status = pc.ended(LONG);
        assert_eq!(status, Some(0), "{}", pc.said());
    }

    /// A run beside `ccomem link` does not claim that an app runs, and
    /// `ccomem stop` has nothing to end.
    #[test]
    fn a_command_at_work_is_told_as_that() {
        let mut pc = Pc::new(book);
        pc.link();
        let _held = pc.folder.home().keep_apps_out().unwrap().unwrap();
        assert_eq!(pc.does(CCOMEM, &["run"]), Some(1));
        let said = pc.said();
        assert!(said.contains("Another ccomem command is at work"), "{said}");
        assert_eq!(pc.does(CCOMEM, &["stop"]), Some(0), "{}", pc.said());
        assert!(pc.said().contains("CCOmem is not running"));
    }

    #[test]
    fn unlinking_ends_a_batch_under_way() {
        let mut pc = Pc::new(book);
        pc.link();
        let secret = pc.set_up_ha();
        pc.start(CCOMEM, &["run"]);
        pc.until("a batch", |pc| {
            pc.site.came().iter().any(|(path, _)| path == "/v1/batch")
        });
        assert_eq!(pc.does(CCOMEM, &["unlink"]), Some(0), "{}", pc.said());
        assert_eq!(pc.ended(LONG), Some(0), "{}", pc.said());
        for name in ["link.json", "last.json", "sent", "run.lock", "run.stop"] {
            assert!(!pc.folder.0.join(name).exists(), "{name}");
        }
        let key_name = pc.key.as_ref().unwrap().0.clone();
        assert!(Key::open(&key_name).unwrap().is_none());
        let signed: Vec<Came> = pc.site.came();
        let signed: Vec<Came> = signed
            .into_iter()
            .filter(|(_, number)| *number > 0)
            .collect();
        assert_eq!(signed.last().unwrap().0, "/v1/unlink");
        assert!(
            signed.windows(2).all(|two| two[0].1 < two[1].1),
            "{signed:?}"
        );
        // The key for Home Assistant is in no file as it is.
        for entry in std::fs::read_dir(&pc.folder.0).unwrap() {
            let file = std::fs::read(entry.unwrap().path()).unwrap();
            let found = file
                .windows(secret.len())
                .any(|part| part == secret.as_bytes());
            assert!(!found);
        }
    }

    #[test]
    fn odd_reader_sends_and_blocks_nothing() {
        type Reader = fn(&str) -> String;
        let readers: [Reader; 5] = [
            |_| String::from("{\"ok\": true}"),
            |_| "[".repeat(100_000),
            |_| "x".repeat(10 * 1024 * 1024),
            |_| {
                std::thread::sleep(Duration::from_secs(60));
                String::new()
            },
            // A list that holds what is no id.
            |request| match request {
                "book" => book("book").replace("\"online\":[]", "\"online\":[-1]"),
                _ => book(request),
            },
        ];
        for (number, reader) in readers.into_iter().enumerate() {
            let mut pc = Pc::new(reader);
            pc.link();
            assert_eq!(pc.does(CCOMEM, &["preview"]), Some(1), "reader {number}");
            pc.start(CCOMEM, &["run"]);
            pc.until("the reader", |pc| pc.said().contains("Press Ctrl+C"));
            std::thread::sleep(Duration::from_millis(500));
            let stopped = pc.does(CCOMEM, &["stop"]);
            assert_eq!(stopped, Some(0), "reader {number}: {}", pc.said());
            assert_eq!(pc.ended(LONG), Some(0), "reader {number}: {}", pc.said());
            assert_eq!(pc.site.came(), [], "reader {number}");
            assert!(!pc.said().contains("panicked"), "{}", pc.said());
        }
    }
}
