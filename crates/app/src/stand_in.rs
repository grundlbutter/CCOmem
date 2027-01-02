//! The options of a development build. They stand before the words of a
//! command, and a normal build does not know them.

use crate::address::Page;
use crate::outside::Browser;
use crate::programs::{Programs, Setup};
use crate::reader::{Reader, ReaderError, Readers, StandInReader};
use ccomem_win_user::{Error, PipeError, ServiceState, SetupStep};
use std::fmt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What a development build was told before its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// `--stand-in <data pipe name> <reader program file>`: which pipe to
    /// ask, and which program must answer on it. Without it there is no reader.
    pub reader: Option<StandInReader>,
    /// `--home <folder>`: where the program's files lie.
    pub home: PathBuf,
    /// `--no-browser`: the address of a page is shown and not opened.
    pub no_browser: bool,
    /// `--no-window`: `ccomemw` lives without its window and its icon, and shows no message.
    pub no_window: bool,
}

/// Why a development build does not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoStart {
    /// It has administrator rights, or Windows did not say whether it has.
    Rights,
    /// An option has no value, or was given twice.
    Option,
    /// It was not told a folder for its files, or not by a full path.
    NoHome,
    /// That folder is the one of the real program, or lies in it.
    RealHome,
}

impl fmt::Display for NoStart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NoStart::Rights => "This build does not run with administrator rights.",
            NoStart::Option => {
                "These are the options of this build, and they stand before the command:\n  \
                 --stand-in <data pipe name> <reader program file>\n  \
                 --home <folder>\n  \
                 --no-browser\n  \
                 --no-window"
            }
            NoStart::NoHome => "Name a folder for the files by its full path: --home <folder>",
            NoStart::RealHome => "That is the folder of the real program. Name another one.",
        })
    }
}

impl std::error::Error for NoStart {}

/// Reads the options, and gives the words that follow them. `real` is the
/// folder of the real program, and `elevated` whether this one has
/// administrator rights.
pub fn options<'a>(
    words: &'a [&'a str],
    real: &Path,
    elevated: bool,
) -> Result<(Options, &'a [&'a str]), NoStart> {
    if elevated {
        return Err(NoStart::Rights);
    }
    let (mut reader, mut home) = (None, None);
    let (mut no_browser, mut no_window) = (false, false);
    let mut words = words;
    loop {
        let repeated = match words {
            ["--stand-in", pipe, program, rest @ ..] => {
                words = rest;
                let one = StandInReader {
                    pipe: (*pipe).to_owned(),
                    program: PathBuf::from(program),
                };
                reader.replace(one).is_some()
            }
            ["--home", folder, rest @ ..] => {
                words = rest;
                home.replace(PathBuf::from(folder)).is_some()
            }
            ["--no-browser", rest @ ..] => {
                words = rest;
                std::mem::replace(&mut no_browser, true)
            }
            ["--no-window", rest @ ..] => {
                words = rest;
                std::mem::replace(&mut no_window, true)
            }
            ["--stand-in" | "--home", ..] => return Err(NoStart::Option),
            _ => break,
        };
        if repeated {
            return Err(NoStart::Option);
        }
    }
    let home = home.filter(|home| home.is_absolute());
    let home = home.ok_or(NoStart::NoHome)?;
    if lies_in(&home, real) {
        return Err(NoStart::RealHome);
    }
    let options = Options {
        reader,
        home,
        no_browser,
        no_window,
    };
    Ok((options, words))
}

/// Whether a folder is `other` or lies in it, whatever way it is written.
fn lies_in(folder: &Path, other: &Path) -> bool {
    // The part that is there is taken as Windows knows it: a link is followed.
    let plain = |path: &Path| -> PathBuf {
        let whole = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let there = whole
            .ancestors()
            .find_map(|start| Some((start, start.canonicalize().ok()?)));
        let known = match there {
            Some((start, known)) => match whole.strip_prefix(start) {
                Ok(rest) => known.join(rest),
                Err(_) => whole,
            },
            None => whole,
        };
        PathBuf::from(known.to_string_lossy().to_lowercase())
    };
    plain(folder).starts_with(plain(other))
}

/// What there is without `--stand-in`: no reader.
pub struct NoReader;

impl Readers for NoReader {
    fn connect(&self) -> Result<Box<dyn Reader>, ReaderError> {
        Err(ReaderError::Pipe(PipeError::Away))
    }
}

/// The other programs of a development build. It asks nothing of the
/// installed reader and its service, starts neither of them, and knows no
/// setup program. The app without a window it starts from its own folder, with
/// the options that it was given itself.
pub struct StandInPrograms(pub Options);

impl Programs for StandInPrograms {
    fn reader_there(&self) -> bool {
        true
    }

    fn service(&self) -> ServiceState {
        ServiceState::NotInstalled
    }

    fn with_windows(&self) -> Option<bool> {
        None
    }

    fn start_service(&self) -> Result<(), Error> {
        Err(Error::Input {
            call: "a development build",
        })
    }

    fn ask_for_reader(&self) -> Result<bool, Error> {
        Ok(false)
    }

    fn start_app(&self) -> Result<(), Error> {
        const NO_WINDOW: u32 = 0x0800_0000;
        const CALL: &str = "CreateProcessW";
        let own = std::env::current_exe().map_err(|_| Error::Answer { call: CALL })?;
        let mut app = Command::new(own.with_file_name("ccomemw.exe"));
        if let Some(reader) = &self.0.reader {
            app.arg("--stand-in").arg(&reader.pipe).arg(&reader.program);
        }
        app.arg("--home").arg(&self.0.home);
        let flags = [
            (self.0.no_browser, "--no-browser"),
            (self.0.no_window, "--no-window"),
        ];
        app.args(flags.iter().filter(|(on, _)| *on).map(|(_, word)| word));
        app.arg("run");
        app.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(NO_WINDOW);
        let code = |error: std::io::Error| error.raw_os_error().unwrap_or(0).unsigned_abs();
        app.spawn().map(drop).map_err(|error| Error::Windows {
            call: CALL,
            code: code(error),
        })
    }

    fn setup(&self, _step: SetupStep) -> Result<Setup, Error> {
        Ok(Setup::NotThere)
    }
}

/// A browser that opens nothing, for `--no-browser`. Linking then shows the
/// address of the first page, as it does whenever no browser could be opened.
/// The page of the way back holds a value that nobody is to see, so linking
/// ends when only this could open it.
pub struct NoBrowser;

impl Browser for NoBrowser {
    fn open(&self, _page: &Page) -> Result<(), Error> {
        Err(Error::Input {
            call: "--no-browser",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL: &str = r"X:\Person\CCOmem";

    fn read<'a>(words: &'a [&'a str]) -> Result<(Options, &'a [&'a str]), NoStart> {
        options(words, Path::new(REAL), false)
    }

    #[test]
    fn options_stand_before_the_command() {
        let words = [
            "--stand-in",
            "ccomem-test-data",
            r"X:\reader.exe",
            "--home",
            r"X:\home",
            "--no-browser",
            "--no-window",
            "link",
            "--site",
            "https://example.com",
        ];
        let expected = Options {
            reader: Some(StandInReader {
                pipe: String::from("ccomem-test-data"),
                program: PathBuf::from(r"X:\reader.exe"),
            }),
            home: PathBuf::from(r"X:\home"),
            no_browser: true,
            no_window: true,
        };
        assert_eq!(read(&words), Ok((expected, &words[7..])));
        let (options, rest) = read(&["--home", r"X:\home", "run", "--no-browser"]).unwrap();
        assert!(options.reader.is_none() && !options.no_browser && !options.no_window);
        // An option after the command is a word like any other.
        assert_eq!(rest, ["run", "--no-browser"]);
    }

    #[test]
    fn a_wrong_start_is_refused() {
        for (words, why) in [
            (&["run"][..], NoStart::NoHome),
            (&["--home"], NoStart::Option),
            (&["--home", "home", "run"], NoStart::NoHome),
            (&["--stand-in", "a", "--home"], NoStart::NoHome),
            (&["--stand-in", "a"], NoStart::Option),
            (&["--no-browser", "--no-browser"], NoStart::Option),
            (&["--no-window", "--no-window"], NoStart::Option),
            (&["--home", REAL, "run"], NoStart::RealHome),
            (&["--home", r"x:\person\ccomem\more"], NoStart::RealHome),
            (&["--home", r"X:\a\..\Person\CCOmem\"], NoStart::RealHome),
        ] {
            assert_eq!(read(words).unwrap_err(), why, "{words:?}");
        }
        assert!(read(&["--home", r"X:\Person\CCOmem2"]).is_ok());
        let words = ["--home", r"X:\home"];
        let elevated = options(&words, Path::new(REAL), true);
        assert_eq!(elevated.unwrap_err(), NoStart::Rights);
    }
}
