//! `ccomem`, the program a person runs. It only puts the real things of this
//! PC and the library together.

#![forbid(unsafe_code)]

use ccomem_app::commands::{parse, run, Command};
use ccomem_app::outside::{
    Browser, Console, CtrlC, CtrlCOrCommand, NoticeWindow, Outside, PcClock, Terminal,
    UsualBrowser, WindowsKeys, WindowsRandom,
};
use ccomem_app::reader::Readers;
use ccomem_app::state::Home;
use ccomem_app::web::{HaWeb, WinHttp, WinHttpUntil};
use std::path::PathBuf;
use std::process::ExitCode;

/// The folder of the program's files inside the person's own one.
const FOLDER: &str = "CCOmem";

/// What depends on whether this is a build for a release.
struct Build {
    home: PathBuf,
    readers: Box<dyn Readers>,
    browser: Box<dyn Browser>,
}

/// A build for a release: the person's own folder, the installed reader and
/// their usual browser.
#[cfg(not(feature = "stand-in"))]
fn build<'a>(words: &'a [&'a str], real: PathBuf) -> Result<(Build, &'a [&'a str]), String> {
    let build = Build {
        home: real,
        readers: Box::new(ccomem_app::reader::InstalledReader),
        browser: Box::new(UsualBrowser),
    };
    Ok((build, words))
}

/// A development build: what its options say, and never the real things.
#[cfg(feature = "stand-in")]
fn build<'a>(words: &'a [&'a str], real: PathBuf) -> Result<(Build, &'a [&'a str]), String> {
    use ccomem_app::stand_in::{options, NoBrowser, NoReader};
    // Where Windows does not say which rights there are, they count as too many.
    let elevated = ccomem_win_user::is_elevated().unwrap_or(true);
    let (options, words) = options(words, &real, elevated).map_err(|why| why.to_string())?;
    let build = Build {
        home: options.home,
        readers: match options.reader {
            Some(reader) => Box::new(reader),
            None => Box::new(NoReader),
        },
        browser: match options.no_browser {
            true => Box::new(NoBrowser),
            false => Box::new(UsualBrowser),
        },
    };
    Ok((build, words))
}

fn main() -> ExitCode {
    // Before anything else, for it decides where Windows takes libraries from.
    let limited = ccomem_win_user::limit_library_search();
    let console = Terminal::default();
    if let Some(what) = ccomem_app::DEVELOPMENT {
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
    let read = build(&words, real)
        .and_then(|(build, words)| Ok((build, parse(words).map_err(|why| why.to_string())?)));
    let (build, command) = match read {
        Ok(read) => read,
        Err(why) => {
            console.say(&why);
            return ExitCode::from(2);
        }
    };
    let home = Home::new(build.home);
    let mut outside = Outside {
        web: &WinHttp,
        ha_web: &HaWeb,
        clock: &PcClock::start(),
        console: &console,
        keys: &WindowsKeys,
        browser: &*build.browser,
        random: &WindowsRandom,
        readers: &*build.readers,
        window: &NoticeWindow,
        stop: &CtrlC,
    };
    // Any other command ends at once with Ctrl+C, as a person expects.
    let stop = CtrlCOrCommand(&home);
    let web = WinHttpUntil(&stop);
    if command == Command::Run {
        (outside.stop, outside.web) = (&stop, &web);
        if let Err(error) = ccomem_win_user::listen_for_stop() {
            console.say(&format!("Ctrl+C will end the program at once: {error}."));
        }
    }
    if run(command, &outside, &home) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
