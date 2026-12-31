//! The two programs: `ccomem`, which a person runs in a console, and
//! `ccomemw`, the same reading and sending without a console window. Here
//! the real things of this PC and the logic are put together.

use crate::commands::{self, parse, Command};
use crate::outside::{
    Browser, Console, CtrlC, CtrlCOrCommand, Heard, NoticeWindow, Outside, PcClock, Terminal,
    UsualBrowser, Window, WindowsKeys, WindowsRandom,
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

/// What depends on whether this is a build for a release.
struct Build {
    home: PathBuf,
    readers: Box<dyn Readers>,
    browser: Box<dyn Browser>,
    programs: Box<dyn Programs>,
}

/// A build for a release: the person's own folder, the installed reader and
/// their usual browser.
#[cfg(not(feature = "stand-in"))]
fn build<'a>(words: &'a [&'a str], real: PathBuf) -> Result<(Build, &'a [&'a str]), String> {
    let build = Build {
        home: real,
        readers: Box::new(crate::reader::InstalledReader),
        browser: Box::new(UsualBrowser),
        programs: Box::new(crate::programs::InstalledPrograms),
    };
    Ok((build, words))
}

/// A development build: what its options say, and never the real things.
#[cfg(feature = "stand-in")]
fn build<'a>(words: &'a [&'a str], real: PathBuf) -> Result<(Build, &'a [&'a str]), String> {
    use crate::stand_in::{options, NoBrowser, NoReader, StandInPrograms};
    // Where Windows does not say which rights there are, they count as too many.
    let elevated = ccomem_win_user::is_elevated().unwrap_or(true);
    let (options, words) = options(words, &real, elevated).map_err(|why| why.to_string())?;
    let build = Build {
        home: options.home.clone(),
        browser: match options.no_browser {
            true => Box::new(NoBrowser),
            false => Box::new(UsualBrowser),
        },
        readers: match options.reader.clone() {
            Some(reader) => Box::new(reader),
            None => Box::new(NoReader),
        },
        programs: Box::new(StandInPrograms(options)),
    };
    Ok((build, words))
}

/// The console of the program that has none. What would be said is dropped:
/// what matters of it is in the log, in the program's own words.
struct Silent;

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

/// The program `ccomem`.
pub fn console() -> ExitCode {
    start(&Terminal::default(), &NoticeWindow, |words| {
        parse(words).map_err(|why| why.to_string())
    })
}

/// The program `ccomemw`. It takes the one word `run`.
pub fn windowless() -> ExitCode {
    start(&Silent, &NoWindow, |words| match words {
        ["run"] => Ok(Command::RunInBackground),
        _ => Err(String::new()),
    })
}

fn start(
    console: &dyn Console,
    window: &dyn Window,
    read: impl Fn(&[&str]) -> Result<Command, String>,
) -> ExitCode {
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
        return ExitCode::FAILURE;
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
            return ExitCode::FAILURE;
        }
    };
    let read = build(&words, real).and_then(|(build, words)| Ok((build, read(words)?)));
    let (build, command) = match read {
        Ok(read) => read,
        Err(why) => {
            console.say(&why);
            return ExitCode::from(WRONG_WORDS);
        }
    };
    let home = Home::new(build.home);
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
        window,
        stop: &CtrlC,
    };
    // Any other command ends at once with Ctrl+C, as a person expects.
    let stop = CtrlCOrCommand(&home);
    let web = WinHttpUntil(&stop);
    if matches!(command, Command::Run | Command::RunInBackground) {
        (outside.stop, outside.web) = (&stop, &web);
        if let Err(error) = ccomem_win_user::listen_for_stop() {
            console.say(&format!("Ctrl+C will end the program at once: {error}."));
        }
    }
    ExitCode::from(commands::status(command, &outside, &home))
}
