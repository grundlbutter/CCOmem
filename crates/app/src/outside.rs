//! What the logic needs from the PC around it: the time, a person to talk
//! to, the key store, the browser and random bytes. Each is a small trait
//! here, with the real thing next to it. The web has a file of its own,
//! [`crate::web`].

use crate::address::{Page, Site};
use crate::reader::Readers;
use crate::state::{Home, Settings};
use crate::web::Web;
use ccomem_win_user::{Error, Key};
use std::cell::RefCell;
use std::io::{BufRead, Read, Write};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

/// Everything outside of the logic, as one value to pass on.
#[derive(Clone, Copy)]
pub struct Outside<'a> {
    pub web: &'a dyn Web,
    pub clock: &'a dyn Clock,
    pub console: &'a dyn Console,
    pub keys: &'a dyn KeyStore,
    pub browser: &'a dyn Browser,
    pub random: &'a dyn Random,
    pub readers: &'a dyn Readers,
    pub notice: &'a dyn Notice,
    pub stop: &'a dyn Stop,
}

/// The time, and waiting.
pub trait Clock {
    /// The PC's clock, in milliseconds since the start of 1970.
    fn unix_ms(&self) -> u64;
    /// How long this clock has run. It only ever goes forward, also when
    /// somebody sets the PC's clock.
    fn running(&self) -> Duration;
    /// Lets this much time go by.
    fn wait(&self, time: Duration);
}

/// The real clock.
pub struct PcClock(Instant);

impl PcClock {
    /// A clock that starts to run now.
    pub fn start() -> PcClock {
        PcClock(Instant::now())
    }
}

impl Clock for PcClock {
    fn unix_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |time| u64::try_from(time.as_millis()).unwrap_or(0))
    }

    fn running(&self) -> Duration {
        self.0.elapsed()
    }

    fn wait(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// What came of waiting for a line from the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// The person typed this line.
    Line(String),
    /// The time went by and no line came.
    Nothing,
    /// No line will come any more: nobody can type here.
    Closed,
}

/// A place to tell the person something and to hear what they type.
pub trait Console {
    /// Shows one piece of text, and ends the line.
    fn say(&self, text: &str);
    /// Writes exactly these bytes and nothing around them.
    fn show(&self, bytes: &[u8]);
    /// Waits for the next line, at most this long.
    fn hear(&self, most: Duration) -> Heard;
}

/// The most bytes of one typed line that are kept.
const LINE_MOST: u64 = 4096;

/// The program's own console. A thread reads what is typed from the first
/// time somebody wants to hear it, and ends with the program.
#[derive(Default)]
pub struct Terminal {
    lines: RefCell<Option<Receiver<String>>>,
}

/// Passes on line after line of what is typed, until nobody listens or
/// nothing more can come.
fn read_lines(mut from: impl BufRead + Send + 'static) -> Receiver<String> {
    let (pass_on, lines) = channel();
    std::thread::spawn(move || loop {
        let mut line = Vec::new();
        match from.by_ref().take(LINE_MOST).read_until(b'\n', &mut line) {
            Ok(1..) => {}
            Ok(0) | Err(_) => return,
        }
        let line = String::from_utf8_lossy(&line).trim().to_owned();
        if pass_on.send(line).is_err() {
            return;
        }
    });
    lines
}

/// Waits for the next line that such a thread passes on.
fn next_line(lines: &Receiver<String>, most: Duration) -> Heard {
    match lines.recv_timeout(most) {
        Ok(line) => Heard::Line(line),
        Err(RecvTimeoutError::Timeout) => Heard::Nothing,
        Err(RecvTimeoutError::Disconnected) => Heard::Closed,
    }
}

impl Console for Terminal {
    fn say(&self, text: &str) {
        let mut out = std::io::stdout();
        // `println!` would end the program with a panic when nobody reads the output.
        let _nobody_may_read = writeln!(out, "{text}").and_then(|()| out.flush());
    }

    fn show(&self, bytes: &[u8]) {
        let mut out = std::io::stdout();
        let _nobody_may_read = out.write_all(bytes).and_then(|()| out.flush());
    }

    fn hear(&self, most: Duration) -> Heard {
        let mut lines = self.lines.borrow_mut();
        let from = || read_lines(std::io::BufReader::new(std::io::stdin()));
        next_line(lines.get_or_insert_with(from), most)
    }
}

/// The key of a PC, as far as the logic uses it.
pub trait PcKey {
    /// The public half: the 65 bytes `04 || X || Y`.
    fn public(&self) -> [u8; 65];
    /// Signs a SHA-256 hash. The answer is the 64 bytes `r || s`.
    fn sign(&self, digest: &[u8; 32]) -> Result<[u8; 64], Error>;
}

/// Where the keys of a PC are made and kept.
pub trait KeyStore {
    /// Makes a new key under this name.
    fn create(&self, name: &str) -> Result<Box<dyn PcKey>, Error>;
    /// Opens the key of this name. `None` when there is none.
    fn open(&self, name: &str) -> Result<Option<Box<dyn PcKey>>, Error>;
    /// Removes the key of this name for good. `false` when there was none.
    fn delete(&self, name: &str) -> Result<bool, Error>;
}

impl PcKey for Key {
    fn public(&self) -> [u8; 65] {
        Key::public(self)
    }

    fn sign(&self, digest: &[u8; 32]) -> Result<[u8; 64], Error> {
        Key::sign(self, digest)
    }
}

/// Windows' own key store, for the current Windows user.
pub struct WindowsKeys;

impl KeyStore for WindowsKeys {
    fn create(&self, name: &str) -> Result<Box<dyn PcKey>, Error> {
        Ok(Box::new(Key::create(name)?))
    }

    fn open(&self, name: &str) -> Result<Option<Box<dyn PcKey>>, Error> {
        Ok(Key::open(name)?.map(|key| Box::new(key) as Box<dyn PcKey>))
    }

    fn delete(&self, name: &str) -> Result<bool, Error> {
        Key::delete(name)
    }
}

/// The person's browser.
pub trait Browser {
    /// Opens a page of a site in it.
    fn open(&self, page: &Page) -> Result<(), Error>;
}

/// The browser that Windows opens web addresses with.
pub struct UsualBrowser;

impl Browser for UsualBrowser {
    fn open(&self, page: &Page) -> Result<(), Error> {
        ccomem_win_user::open_browser(page.address())
    }
}

/// A source of bytes that nobody can guess.
pub trait Random {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), Error>;
}

/// Windows' own random source.
pub struct WindowsRandom;

impl Random for WindowsRandom {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), Error> {
        bytes.copy_from_slice(&ccomem_win_user::random(bytes.len())?);
        Ok(())
    }
}

/// Whether the person agreed to the notice about their data.
pub trait Notice {
    /// Whether they agreed to the notice that named this site. An answer for
    /// one site does not count for another.
    fn agreed(&self, settings: &Settings, site: &Site) -> bool;
}

/// The answer to the notice as `settings.json` holds it, under the key
/// `consent`. Whatever is not a clear yes for this site counts as a no.
pub struct KeptAnswer;

impl Notice for KeptAnswer {
    fn agreed(&self, settings: &Settings, site: &Site) -> bool {
        let site = site.to_string();
        let Some(answer) = settings.get("consent") else {
            return false;
        };
        let named = answer.get("site").and_then(|named| named.as_str());
        // The notice shows a site without the `https://` in front of it.
        let same = |named: &str| {
            named.eq_ignore_ascii_case(&site)
                || Some(named.to_ascii_lowercase().as_str()) == site.strip_prefix("https://")
        };
        answer.get("agreed").and_then(|agreed| agreed.as_bool()) == Some(true)
            && named.is_some_and(same)
    }
}

/// How the program hears that it should end.
pub trait Stop {
    fn asked(&self) -> bool;
}

/// Ctrl+C in the program's console, or the console being closed.
pub struct CtrlC;

impl Stop for CtrlC {
    fn asked(&self) -> bool {
        ccomem_win_user::stop_asked()
    }
}

/// The same, or another command of this person that wants the running app to
/// end first.
pub struct CtrlCOrCommand<'a>(pub &'a Home);

impl Stop for CtrlCOrCommand<'_> {
    fn asked(&self) -> bool {
        CtrlC.asked() || self.0.end_asked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::site_address;
    use serde_json::json;

    #[test]
    fn only_a_clear_yes_for_the_site_counts() {
        let nowhere = std::env::temp_dir().join("ccomem-test-no-such-folder");
        let mut settings = Home::new(nowhere).settings().unwrap();
        let site = site_address("https://example.com").unwrap();
        assert!(!KeptAnswer.agreed(&settings, &site));
        for (answer, agreed) in [
            (json!({"agreed": true, "site": "example.com"}), true),
            (json!({"agreed": true, "site": "https://example.com"}), true),
            (json!({"agreed": false, "site": "example.com"}), false),
            (json!({"agreed": "true", "site": "example.com"}), false),
            (json!({"agreed": true, "site": "other.example.com"}), false),
            (json!({"agreed": true}), false),
            (json!(true), false),
        ] {
            settings.set("consent", answer.clone());
            assert_eq!(KeptAnswer.agreed(&settings, &site), agreed, "{answer}");
        }
    }

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn typed_lines_come_one_by_one() {
        let typed = format!("yes\r\n\n  no \n\u{fc}\n{}", "a".repeat(5000));
        let lines = read_lines(std::io::Cursor::new(typed.into_bytes()));
        let next = || next_line(&lines, LONG);
        for line in ["yes", "", "no", "\u{fc}", &"a".repeat(4096)] {
            assert_eq!(next(), Heard::Line(line.to_owned()));
        }
        assert_eq!(next(), Heard::Line("a".repeat(904)));
        assert_eq!(next(), Heard::Closed);
    }

    #[test]
    fn a_wait_without_a_line_ends() {
        let (_kept_open, lines) = channel();
        assert_eq!(next_line(&lines, Duration::ZERO), Heard::Nothing);
    }

    #[test]
    fn the_clock_runs_forward() {
        let clock = PcClock::start();
        let before = clock.running();
        clock.wait(Duration::from_millis(5));
        assert!(clock.running() >= before + Duration::from_millis(5));
        // The start of 2026, in milliseconds.
        assert!(clock.unix_ms() > 1_767_225_600_000);
    }

    #[test]
    fn random_bytes_fill_what_they_are_given() {
        let mut bytes = [0u8; 32];
        WindowsRandom.fill(&mut bytes).unwrap();
        assert_ne!(bytes, [0u8; 32]);
    }
}
