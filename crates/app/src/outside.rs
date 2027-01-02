//! What the logic needs from the PC around it: the time, a person to talk
//! to, the key store, the browser and random bytes. Each is a small trait
//! here, with the real thing next to it. The web has a file of its own,
//! [`crate::web`], and what the other crates of this program want to have
//! from outside is made of these in [`crate::ports`].

use crate::address::Page;
use crate::home_assistant::HaWay;
use crate::programs::Programs;
use crate::reader::Readers;
use crate::state::Home;
use crate::web::Web;
use ccomem_notice::{Answer, Notice, NoticeUi};
use ccomem_win_ui::WinNoticeUi;
use ccomem_win_user::{Error, Key};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};

/// Everything outside of the logic, as one value to pass on.
#[derive(Clone, Copy)]
pub struct Outside<'a> {
    /// The way to the site.
    pub web: &'a dyn Web,
    /// The way to the person's own Home Assistant.
    pub ha_web: HaWay<'a>,
    pub clock: &'a dyn Clock,
    pub console: &'a dyn Console,
    pub keys: &'a dyn KeyStore,
    pub browser: &'a dyn Browser,
    pub random: &'a dyn Random,
    pub readers: &'a dyn Readers,
    /// The other programs of this project, and the reader's service.
    pub programs: &'a dyn Programs,
    pub window: &'a dyn Window,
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
    /// The same for a secret, which is not shown while it is typed.
    fn hear_secret(&self, most: Duration) -> Heard;
    /// Whether a person can type here. Input that comes from a file or from
    /// another program is no person.
    fn attended(&self) -> bool;
}

/// How long lines that were typed too early are looked for.
const EARLY: Duration = Duration::from_millis(100);

/// The most such lines that are dropped.
const EARLY_MOST: usize = 1000;

/// Drops what was typed before a question is there: it is no answer to it.
pub(crate) fn forget_typed(console: &dyn Console) {
    for _ in 0..EARLY_MOST {
        if !matches!(console.hear(EARLY), Heard::Line(_)) {
            break;
        }
    }
}

/// The most bytes of one typed line that are kept.
const LINE_MOST: u64 = 4096;

/// The program's own console. A thread reads what is typed, one line each
/// time somebody wants to hear one, and ends with the program.
#[derive(Default)]
pub struct Terminal {
    typing: RefCell<Option<Typing>>,
}

/// The thread that reads, as the program talks to it.
struct Typing {
    /// Asks for one line. `true` when it must not be shown.
    ask: Sender<bool>,
    /// The lines that were asked for. `None` when no more can come.
    lines: Receiver<Option<String>>,
    /// Whether a line was asked for that did not come yet.
    waiting: bool,
}

impl Typing {
    fn start(mut read: impl FnMut(bool) -> Option<String> + Send + 'static) -> Typing {
        let (ask, asked) = channel();
        let (pass_on, lines) = channel();
        std::thread::spawn(move || {
            for hidden in asked {
                let line = read(hidden);
                let over = line.is_none();
                if pass_on.send(line).is_err() || over {
                    return;
                }
            }
        });
        Typing {
            ask,
            lines,
            waiting: false,
        }
    }

    /// Waits for the next line. The wait for an earlier line goes on when
    /// that one did not come in its time. A secret does not take part in
    /// such a wait, for the console already shows what is typed for it.
    fn next(&mut self, hidden: bool, most: Duration) -> Heard {
        if self.waiting && hidden {
            return Heard::Closed;
        }
        if !self.waiting && self.ask.send(hidden).is_err() {
            return Heard::Closed;
        }
        self.waiting = true;
        match self.lines.recv_timeout(most) {
            Ok(Some(line)) => {
                self.waiting = false;
                Heard::Line(line.trim().to_owned())
            }
            Err(RecvTimeoutError::Timeout) => Heard::Nothing,
            Ok(None) | Err(RecvTimeoutError::Disconnected) => Heard::Closed,
        }
    }
}

impl Terminal {
    fn next(&self, hidden: bool, most: Duration) -> Heard {
        let read = |hidden: bool| {
            let line = match hidden {
                true => ccomem_win_user::read_hidden_line(LINE_MOST),
                false => ccomem_win_user::read_line(LINE_MOST),
            };
            line.ok().flatten()
        };
        let mut typing = self.typing.borrow_mut();
        let typing = typing.get_or_insert_with(|| Typing::start(read));
        typing.next(hidden, most)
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
        self.next(false, most)
    }

    fn hear_secret(&self, most: Duration) -> Heard {
        let heard = self.next(true, most);
        // The thread that reads may still wait, and the program may end before it.
        ccomem_win_user::show_typing();
        if self.attended() {
            // The Enter at its end was not shown either.
            self.say("");
        }
        heard
    }

    fn attended(&self) -> bool {
        ccomem_win_user::input_is_console()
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

/// The notice as a window.
pub trait Window {
    /// Shows the notice and waits for the answer. `None` when no window can
    /// be shown, so that nobody was asked.
    fn show(&self, notice: &Notice, share_now: bool, again: bool) -> Option<Answer>;
}

/// The window that `ccomem-win-ui` opens.
pub struct NoticeWindow;

impl Window for NoticeWindow {
    fn show(&self, notice: &Notice, share_now: bool, again: bool) -> Option<Answer> {
        WinNoticeUi::new().show(notice, share_now, again)
    }
}

/// How the program hears that it should end.
pub trait Stop {
    fn asked(&self) -> bool;

    /// Whether the end is a pause only: the same program goes on soon, so nobody is told that it
    /// has ended.
    fn goes_on(&self) -> bool {
        false
    }

    /// Whether something changed, so that the next look comes now. Asking takes the wish back.
    fn look_now(&self) -> bool {
        false
    }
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
pub struct CtrlCOrCommand<'a> {
    home: &'a Home,
    /// Whether a command wanted it at the last look.
    command: Cell<bool>,
}

impl CtrlCOrCommand<'_> {
    pub fn new(home: &Home) -> CtrlCOrCommand<'_> {
        CtrlCOrCommand {
            home,
            command: Cell::new(false),
        }
    }

    /// Whether it was a command that wanted the app to end.
    pub fn by_command(&self) -> bool {
        self.command.get()
    }
}

impl Stop for CtrlCOrCommand<'_> {
    fn asked(&self) -> bool {
        self.command.set(self.home.end_asked());
        self.command.get() || CtrlC.asked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn typed_lines_come_one_by_one() {
        let mut typed = vec!["yes", "", " no "].into_iter();
        let mut typing = Typing::start(move |_| typed.next().map(str::to_owned));
        for line in ["yes", "", "no"] {
            assert_eq!(typing.next(false, LONG), Heard::Line(line.to_owned()));
        }
        assert_eq!(typing.next(false, LONG), Heard::Closed);
        assert_eq!(typing.next(false, LONG), Heard::Closed);
        assert_eq!(typing.next(true, LONG), Heard::Closed);
    }

    #[test]
    fn a_secret_is_read_as_one() {
        // What is read says how it was read.
        let mut typing = Typing::start(|hidden| Some(hidden.to_string()));
        assert_eq!(typing.next(false, LONG), Heard::Line("false".to_owned()));
        assert_eq!(typing.next(true, LONG), Heard::Line("true".to_owned()));
        assert_eq!(typing.next(false, LONG), Heard::Line("false".to_owned()));
    }

    #[test]
    fn a_wait_without_a_line_ends_and_goes_on() {
        let (typed, lines) = channel::<String>();
        let mut typing = Typing::start(move |_| lines.recv().ok());
        assert_eq!(typing.next(false, Duration::ZERO), Heard::Nothing);
        // A secret typed now would be shown, so nobody is asked for one.
        assert_eq!(typing.next(true, LONG), Heard::Closed);
        typed.send("late".to_owned()).unwrap();
        assert_eq!(typing.next(false, LONG), Heard::Line("late".to_owned()));
        assert_eq!(typing.next(false, Duration::ZERO), Heard::Nothing);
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
