//! The two programs: `ccomem`, which a person runs in a console, and
//! `ccomemw`, which stays with its icon and its window and does the same
//! reading and sending. Here the real things of this PC and the logic are put
//! together.

mod stay;

use crate::commands::{self, parse, Command};
use crate::outside::{
    forget_typed, Browser, Console, CtrlC, CtrlCOrCommand, Heard, NoticeWindow, Outside, PcClock,
    Stop, Terminal, UsualBrowser, Window, WindowsKeys, WindowsRandom,
};
use crate::programs::Programs;
use crate::reader::Readers;
use crate::state::Home;
use crate::web::{HaWeb, WinHttp, WinHttpUntil};
use ccomem_notice::{Answer, Notice};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

/// The folder of the program's files inside the person's own one.
const FOLDER: &str = "CCOmem";

/// The status of a program that was given words it does not take.
const WRONG_WORDS: u8 = 2;

/// How long a console window that closes with the program stays open, so that a person can read
/// what was said last.
const WINDOW_STAYS: Duration = Duration::from_secs(600);

/// How often such a window looks whether the person wants it to close.
const LOOK: Duration = Duration::from_millis(500);

/// What the program was started with, as far as its threads need it. It is plain data: each
/// thread makes its own [`Outside`] of it, for that cannot go from one to another.
#[derive(Debug, Clone)]
pub struct Start {
    /// The folder of the program's files.
    home: PathBuf,
    /// The number of the window that a question of Windows stands in front of, or 0. A
    /// development build has Windows ask nothing.
    #[cfg_attr(feature = "stand-in", allow(dead_code))]
    window: usize,
    /// What a development build was told.
    #[cfg(feature = "stand-in")]
    options: crate::stand_in::Options,
}

/// What depends on whether this is a build for a release.
struct Build {
    readers: Box<dyn Readers>,
    browser: Box<dyn Browser>,
    programs: Box<dyn Programs>,
}

impl Start {
    /// Does some work with the real things around the program: its own reader connection, and a
    /// web that gives up when `stop` says so. No notice is shown from there.
    ///
    /// What has to reach the site although somebody wants to stop goes through another call,
    /// with a `stop` that does not know of that wish.
    pub fn outside<T>(
        &self,
        stop: &dyn Stop,
        console: &dyn Console,
        work: impl FnOnce(&Outside, &Home) -> T,
    ) -> T {
        let build = self.build();
        let outside = Outside {
            web: &WinHttpUntil(stop),
            ha_web: &HaWeb,
            clock: &PcClock::start(),
            console,
            keys: &WindowsKeys,
            browser: &*build.browser,
            random: &WindowsRandom,
            readers: &*build.readers,
            programs: &*build.programs,
            window: &NoWindow,
            stop,
        };
        work(&outside, &Home::new(self.home.clone()))
    }

    /// The same, with this window in front: a question of Windows for administrator rights, which
    /// starting the reader can lead to, then stands before it and not behind it. The number is
    /// the one of [`Wake::window`](ccomem_win_ui::Wake::window).
    pub fn in_front_of(&self, window: usize) -> Start {
        Start {
            window,
            ..self.clone()
        }
    }

    /// Whether the program lives without its window and shows no message, as tests need it.
    fn no_window(&self) -> bool {
        #[cfg(feature = "stand-in")]
        return self.options.no_window;
        #[cfg(not(feature = "stand-in"))]
        false
    }

    /// A build for a release: the installed reader and the person's usual
    /// browser.
    #[cfg(not(feature = "stand-in"))]
    fn build(&self) -> Build {
        Build {
            readers: Box::new(crate::reader::InstalledReader),
            browser: Box::new(UsualBrowser),
            programs: Box::new(crate::programs::InstalledPrograms {
                window: self.window,
            }),
        }
    }

    /// A development build: what its options say, and never the real things.
    #[cfg(feature = "stand-in")]
    fn build(&self) -> Build {
        use crate::stand_in::{NoBrowser, NoReader, StandInPrograms};
        Build {
            browser: match self.options.no_browser {
                true => Box::new(NoBrowser),
                false => Box::new(UsualBrowser),
            },
            readers: match self.options.reader.clone() {
                Some(reader) => Box::new(reader),
                None => Box::new(NoReader),
            },
            programs: Box::new(StandInPrograms(self.options.clone())),
        }
    }
}

#[cfg(test)]
impl Start {
    /// For a test that runs threads of the program: the same as in the program, with the files
    /// in this folder.
    pub(crate) fn in_folder(folder: PathBuf) -> Start {
        Start::with_options(folder, &[])
    }

    /// The same, with a stand-in for the reader that this test program plays at the pipe.
    #[cfg(feature = "stand-in")]
    pub(crate) fn with_stand_in(folder: PathBuf, pipe: &str) -> Start {
        let own = std::env::current_exe().unwrap();
        Start::with_options(folder, &["--stand-in", pipe, own.to_str().unwrap()])
    }

    fn with_options(folder: PathBuf, options: &[&str]) -> Start {
        let text = folder.to_str().unwrap();
        let more: &[&str] = match cfg!(feature = "stand-in") {
            true => &["--home", text, "--no-browser", "--no-window"],
            false => &[],
        };
        let words = [options, more].concat();
        let real = match cfg!(feature = "stand-in") {
            true => PathBuf::from("C:\\real"),
            false => folder.clone(),
        };
        let started = begin(&words, real).unwrap();
        started.0
    }
}

/// A build for a release takes every word as one of the command, and has its
/// files in the person's own folder.
#[cfg(not(feature = "stand-in"))]
fn begin<'a>(words: &'a [&'a str], real: PathBuf) -> Result<(Start, &'a [&'a str]), String> {
    Ok((
        Start {
            home: real,
            window: 0,
        },
        words,
    ))
}

/// A development build has its options before the command.
#[cfg(feature = "stand-in")]
fn begin<'a>(words: &'a [&'a str], real: PathBuf) -> Result<(Start, &'a [&'a str]), String> {
    use crate::stand_in::options;
    // Where Windows does not say which rights there are, they count as too many.
    let elevated = ccomem_win_user::is_elevated().unwrap_or(true);
    let (options, words) = options(words, &real, elevated).map_err(|why| why.to_string())?;
    let home = options.home.clone();
    Ok((
        Start {
            home,
            window: 0,
            options,
        },
        words,
    ))
}

/// The console of the program that has none. What would be said is dropped:
/// what matters of it is in the log, in the program's own words.
pub(crate) struct Silent;

impl Console for Silent {
    fn say(&self, _text: &str) {}

    fn show(&self, _bytes: &[u8]) {}

    fn hear(&self, _most: Duration) -> Heard {
        Heard::Closed
    }

    fn hear_secret(&self, _most: Duration) -> Heard {
        Heard::Closed
    }

    fn attended(&self) -> bool {
        false
    }
}

/// The same for the notice: it is never shown there.
struct NoWindow;

impl Window for NoWindow {
    fn show(&self, _: &Notice, _: bool, _: bool) -> Option<Answer> {
        None
    }
}

/// How a program ends.
struct Ended {
    code: ExitCode,
    /// Whether the person may still want to read what it said. While its window waits for that,
    /// its file is in use, and setup cannot replace it.
    to_read: bool,
}

impl Ended {
    /// An end before any command did something.
    fn early(code: ExitCode) -> Ended {
        Ended {
            code,
            to_read: true,
        }
    }
}

/// The program `ccomem`.
pub fn console() -> ExitCode {
    let terminal = Terminal::default();
    let ended = start(&terminal, |start, words| command(&terminal, start, words));
    // Setup opens such a window for linking, and so does a double click.
    if ended.to_read && ccomem_win_user::window_closes_with_program() {
        wait_for_enter(&terminal, &ccomem_win_user::stop_asked);
    }
    ended.code
}

/// Waits until the person has read what was said last. Who pressed Ctrl+C in the window or closes
/// it does not want to read on: that is what `stop` says.
fn wait_for_enter(console: &dyn Console, stop: &dyn Fn() -> bool) {
    if stop() {
        return;
    }
    // Who pressed Enter while the command was still at work has not read its last words.
    forget_typed(console);
    console.say("\nPress Enter to close this window.");
    for _ in 0..WINDOW_STAYS.as_millis() / LOOK.as_millis() {
        if stop() || console.hear(LOOK) != Heard::Nothing {
            return;
        }
    }
}

/// The program `ccomemw`. It takes the word `run`, the word `show`, or none.
pub fn windowless() -> ExitCode {
    let ended = start(&Silent, stay::stay);
    ended.code
}

/// Begins either of the two: `go` is given what it was started with, and its words.
fn start(console: &dyn Console, go: impl FnOnce(Start, &[&str]) -> Ended) -> Ended {
    // Before anything else, for it decides where Windows takes libraries from.
    let limited = ccomem_win_user::limit_library_search();
    // And before the program holds anything of a person. Without it the program does its
    // work all the same.
    let _a_report_may_hold_more = ccomem_win_user::keep_memory_out_of_reports();
    if let Some(what) = crate::DEVELOPMENT {
        console.say(what);
    }
    if let Err(error) = limited {
        console.say(&format!("The program does not start: {error}."));
        return Ended::early(ExitCode::FAILURE);
    }
    let words: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let real = match ccomem_win_user::local_app_data() {
        Ok(folder) => folder.join(FOLDER),
        Err(error) => {
            console.say(&format!("Your own folder could not be found: {error}."));
            return Ended::early(ExitCode::FAILURE);
        }
    };
    match begin(&words, real) {
        Ok((start, words)) => go(start, words),
        Err(why) => {
            console.say(&why);
            Ended::early(ExitCode::from(WRONG_WORDS))
        }
    }
}

/// Does one command of a person in a console.
fn command(console: &dyn Console, start: Start, words: &[&str]) -> Ended {
    let command = match parse(words) {
        Ok(command) => command,
        Err(why) => {
            console.say(&why.to_string());
            return Ended::early(ExitCode::from(WRONG_WORDS));
        }
    };
    let build = start.build();
    let home = Home::new(start.home);
    let mut outside = Outside {
        web: &WinHttp,
        ha_web: &HaWeb,
        clock: &PcClock::start(),
        console,
        keys: &WindowsKeys,
        browser: &*build.browser,
        random: &WindowsRandom,
        readers: &*build.readers,
        programs: &*build.programs,
        window: &NoticeWindow,
        stop: &CtrlC,
    };
    // Any other command ends at once with Ctrl+C, as a person expects.
    let stop = CtrlCOrCommand::new(&home);
    let web = WinHttpUntil(&stop);
    if command == Command::Run {
        (outside.stop, outside.web) = (&stop, &web);
        if let Err(error) = ccomem_win_user::listen_for_stop() {
            console.say(&format!("Ctrl+C will end the program at once: {error}."));
        }
    }
    let to_setup = matches!(command, Command::Setup(_));
    let status = commands::status(command, &outside, &home);
    Ended {
        code: ExitCode::from(status),
        // Setup says all in windows of its own. And an app that another command ended is in the
        // way of that command.
        to_read: !(to_setup && status == 0 || stop.by_command()),
    }
}

#[cfg(test)]
mod tests {
    use super::{begin, wait_for_enter, Silent, LOOK, WINDOW_STAYS};
    use crate::outside::{Console, Heard, Stop};
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;
    use std::time::Duration;

    /// Each thread makes its own, and all of them work in the folder of the start.
    #[test]
    fn a_thread_makes_its_own_outside() {
        let folder = std::env::temp_dir().join(format!("ccomem-start-{}", std::process::id()));
        let text = folder.to_str().unwrap();
        let (words, real): (&[&str], _) = if cfg!(feature = "stand-in") {
            (&["--home", text, "--no-browser", "run"], "C:\\real")
        } else {
            (&["run"], text)
        };
        let (start, left) = begin(words, PathBuf::from(real)).unwrap();
        assert_eq!(left, ["run"]);
        for asked in [true, false] {
            struct Says(bool);
            impl Stop for Says {
                fn asked(&self) -> bool {
                    self.0
                }
            }
            let start = start.clone();
            let thread = std::thread::spawn(move || {
                start.outside(&Says(asked), &Silent, |outside, home| {
                    assert!(!outside.console.attended());
                    (outside.stop.asked(), home.sent())
                })
            });
            // Nothing is made in the folder by that alone.
            assert_eq!(thread.join().unwrap(), (asked, folder.join("sent")));
            assert!(!folder.exists());
        }
    }

    /// A window in which the person presses Enter at one of the looks.
    #[derive(Default)]
    struct Window {
        /// How often Enter was pressed before the sentence was there.
        early: Cell<u32>,
        enter: Option<(u32, Heard)>,
        looks: Cell<u32>,
        said: RefCell<Vec<String>>,
    }

    impl Console for Window {
        fn say(&self, text: &str) {
            self.said.borrow_mut().push(text.to_owned());
        }

        fn show(&self, _bytes: &[u8]) {}

        fn hear(&self, most: Duration) -> Heard {
            if self.said.borrow().is_empty() {
                let early = self.early.get();
                self.early.set(early.saturating_sub(1));
                return match early {
                    0 => Heard::Nothing,
                    _ => Heard::Line(String::new()),
                };
            }
            assert_eq!(most, LOOK);
            self.looks.set(self.looks.get() + 1);
            match &self.enter {
                Some((look, heard)) if *look == self.looks.get() => heard.clone(),
                _ => Heard::Nothing,
            }
        }

        fn hear_secret(&self, _most: Duration) -> Heard {
            Heard::Closed
        }

        fn attended(&self) -> bool {
            true
        }
    }

    #[test]
    fn a_window_closes_after_enter() {
        for heard in [Heard::Line(String::new()), Heard::Closed] {
            let window = Window {
                enter: Some((3, heard)),
                ..Window::default()
            };
            wait_for_enter(&window, &|| false);
            assert_eq!(window.looks.get(), 3);
            assert_eq!(
                *window.said.borrow(),
                ["\nPress Enter to close this window."]
            );
        }
    }

    /// Who pressed Enter while the command was still at work has not read its last words.
    #[test]
    fn an_early_enter_does_not_close_it() {
        let window = Window {
            early: Cell::new(2),
            enter: Some((3, Heard::Line(String::new()))),
            ..Window::default()
        };
        wait_for_enter(&window, &|| false);
        assert_eq!((window.early.get(), window.looks.get()), (0, 3));
    }

    #[test]
    fn nobody_is_waited_for_without_end() {
        let window = Window::default();
        wait_for_enter(&window, &|| false);
        assert_eq!(LOOK * window.looks.get(), WINDOW_STAYS);
    }

    #[test]
    fn a_window_that_is_closed_does_not_wait() {
        let window = Window::default();
        wait_for_enter(&window, &|| window.looks.get() == 2);
        assert_eq!(window.looks.get(), 2);
        // Who pressed Ctrl+C before does not want to read on.
        let window = Window::default();
        wait_for_enter(&window, &|| true);
        assert_eq!((window.looks.get(), window.said.borrow().len()), (0, 0));
    }
}
