//! Starting this project's other programs: the app without a console window,
//! the installed setup program, and the installed reader where there is no
//! service.
//!
//! What may be started is a closed list: a [`Line`] is made of a folder and
//! of fixed names and words, by pure functions that the tests hold.

use crate::browser::Com;
use crate::folder::system_folder;
use crate::{last_error, len32, Error, Result};
use std::ffi::OsStr;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null;
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, HWND, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, WaitForSingleObject, CREATE_NEW_PROCESS_GROUP,
    DETACHED_PROCESS, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// The folder of the installed programs inside the machine's program folder.
const FOLDER: &str = "CCOmem";

/// What the installed setup program is asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupStep {
    /// Install, or repair what is installed.
    Install,
    Uninstall,
    /// Switch raw access on or off.
    RawOn,
    RawOff,
}

/// A program and the words it is started with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    program: PathBuf,
    quoted: String,
    words: &'static str,
}

impl Line {
    fn new(program: PathBuf, words: &'static str) -> Result<Line> {
        const CALL: &str = "the path of a program";
        let odd = |letter: char| letter == '"' || letter.is_control();
        let text = program.to_str().filter(|text| !text.contains(odd));
        match text {
            Some(text) if program.is_absolute() => Ok(Line {
                quoted: format!("\"{text}\""),
                program,
                words,
            }),
            _ => Err(Error::Input { call: CALL }),
        }
    }

    /// The installed reader, for the way in which Windows asks the person.
    pub fn reader(program_files: &Path) -> Result<Line> {
        let file = program_files.join(FOLDER).join("ccomem-reader.exe");
        Line::new(file, "prompt")
    }

    /// The app without a console window, out of this folder.
    pub fn background(folder: &Path) -> Result<Line> {
        Line::new(folder.join("ccomemw.exe"), "run")
    }

    /// The installed setup program.
    pub fn setup(program_files: &Path, step: SetupStep) -> Result<Line> {
        let words = match step {
            SetupStep::Install => "",
            SetupStep::Uninstall => "uninstall",
            SetupStep::RawOn => "raw on",
            SetupStep::RawOff => "raw off",
        };
        let file = program_files.join(FOLDER).join("ccomem-setup.exe");
        Line::new(file, words)
    }

    /// The program's path between double quotes.
    pub fn quoted(&self) -> &str {
        &self.quoted
    }

    pub fn words(&self) -> &str {
        self.words
    }

    /// The whole command line.
    pub fn text(&self) -> String {
        match self.words {
            "" => self.quoted.clone(),
            words => format!("{} {words}", self.quoted),
        }
    }

    /// Whether the program is there as a plain file: no folder and no link.
    pub fn is_there(&self) -> bool {
        std::fs::symlink_metadata(&self.program).is_ok_and(|about| about.is_file())
    }
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

/// Has Windows start the installed reader with administrator rights. Windows
/// asks the person first: `false` when they said no. The question stands in front of the window
/// with the number `window`, or 0 where there is none.
///
/// This is the one function of the app that makes Windows ask for such rights,
/// and what it starts is always [`Line::reader`].
pub fn start_reader_with_prompt(program_files: &Path, window: usize) -> Result<bool> {
    let line = Line::reader(program_files)?;
    match open_with(&line, "runas", window) {
        Ok(()) => Ok(true),
        Err(Error::Windows {
            code: ERROR_CANCELLED,
            ..
        }) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Asks Windows to start a program without a window, in the way that `verb`
/// says.
fn open_with(line: &Line, verb: &str, window: usize) -> Result<()> {
    const CALL: &str = "ShellExecuteExW";
    if !line.is_there() {
        return Err(Error::Input { call: CALL });
    }
    let (verb, file, words) = (wide(verb), wide(&line.quoted), wide(line.words));
    let folder = wide(system_folder()?);
    let _com = Com::start();
    let mut order = SHELLEXECUTEINFOW {
        cbSize: len32(CALL, size_of::<SHELLEXECUTEINFOW>())?,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: window as HWND,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: words.as_ptr(),
        lpDirectory: folder.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: `order` has its own size in it, every text ends with a zero and lives until after the call, `hwnd` is only the number of a window and may be one that is gone, and every other pointer is null.
    if unsafe { ShellExecuteExW(&mut order) } == 0 {
        return Err(last_error(CALL));
    }
    Ok(())
}

/// Starts the app without a console window out of this folder. It goes on by
/// itself when this program ends.
pub fn start_in_background(folder: &Path) -> Result<()> {
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    start(&Line::background(folder)?, flags).map(drop)
}

/// Starts the installed setup program with ordinary rights. A switch of raw
/// access is waited for, and this gives the status that setup ended with.
///
/// An install and a removal are only started, and give `None`: they replace or
/// remove this program's own file, which is in use for as long as it runs. The
/// same `None` comes as soon as `stop` says that nobody waits any more: setup
/// goes on by itself then.
pub fn start_setup(
    program_files: &Path,
    step: SetupStep,
    stop: &dyn Fn() -> bool,
) -> Result<Option<u32>> {
    let setup = start(&Line::setup(program_files, step)?, 0)?;
    match step {
        SetupStep::Install | SetupStep::Uninstall => Ok(None),
        SetupStep::RawOn | SetupStep::RawOff => ended(&setup, stop),
    }
}

/// Starts a program as this person, in Windows' system folder. It gets
/// nothing of what this program has open.
fn start(line: &Line, flags: u32) -> Result<OwnedHandle> {
    const CALL: &str = "CreateProcessW";
    if !line.is_there() {
        return Err(Error::Input { call: CALL });
    }
    let (program, mut text) = (wide(&line.program), wide(line.text()));
    let folder = wide(system_folder()?);
    let about = STARTUPINFOW {
        cb: len32(CALL, size_of::<STARTUPINFOW>())?,
        ..Default::default()
    };
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: every text ends with a zero, `text` is writable as the call asks, `about` has its own size in it, `started` is a place for the answer, and the pointers that are null may be null.
    let made = unsafe {
        CreateProcessW(
            program.as_ptr(),
            text.as_mut_ptr(),
            null(),
            null(),
            0,
            flags,
            null(),
            folder.as_ptr(),
            &about,
            &mut started,
        )
    };
    if made == 0 {
        return Err(last_error(CALL));
    }
    // SAFETY: Windows just gave out this handle, and nothing else holds or closes it.
    let _not_needed = unsafe { OwnedHandle::from_raw_handle(started.hThread) };
    // SAFETY: the same holds for this one.
    Ok(unsafe { OwnedHandle::from_raw_handle(started.hProcess) })
}

/// How often somebody who waits for a program is asked whether they still do, in milliseconds.
const ASK_AGAIN: u32 = 200;

/// Waits until a program has ended, and gives its status. `None` when `stop` came first.
fn ended(process: &OwnedHandle, stop: &dyn Fn() -> bool) -> Result<Option<u32>> {
    loop {
        // SAFETY: the handle is open for as long as `process` lives.
        match unsafe { WaitForSingleObject(process.as_raw_handle(), ASK_AGAIN) } {
            WAIT_OBJECT_0 => break,
            WAIT_TIMEOUT if stop() => return Ok(None),
            WAIT_TIMEOUT => {}
            _ => return Err(last_error("WaitForSingleObject")),
        }
    }
    let mut status = 0;
    // SAFETY: the handle is open, and `status` is a place for one number.
    if unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut status) } == 0 {
        return Err(last_error("GetExitCodeProcess"));
    }
    Ok(Some(status))
}

#[cfg(test)]
mod tests {
    use super::*;

    // No test calls one of the three public functions that start something:
    // the calls behind them start small programs of Windows here.

    const FILES: &str = r"X:\Program Files";

    #[test]
    fn only_these_lines_can_be_made() {
        let files = Path::new(FILES);
        let reader = Line::reader(files).unwrap();
        assert_eq!(
            reader.quoted(),
            r#""X:\Program Files\CCOmem\ccomem-reader.exe""#
        );
        assert_eq!(reader.words(), "prompt");
        let folder = Path::new(r"X:\made up\CCOmem");
        let background = Line::background(folder).unwrap();
        assert_eq!(background.text(), r#""X:\made up\CCOmem\ccomemw.exe" run"#);
        let setup = r#""X:\Program Files\CCOmem\ccomem-setup.exe""#;
        for (step, words) in [
            (SetupStep::Install, ""),
            (SetupStep::Uninstall, " uninstall"),
            (SetupStep::RawOn, " raw on"),
            (SetupStep::RawOff, " raw off"),
        ] {
            let line = Line::setup(files, step).unwrap();
            assert_eq!(line.text(), format!("{setup}{words}"));
        }
    }

    #[test]
    fn nothing_else_gets_into_a_line() {
        for folder in [
            "",
            "Program Files",
            r"\Program Files",
            "X:\\a\" run \"",
            "X:\\a\nb",
            "X:\\a\0b",
        ] {
            let folder = Path::new(folder);
            assert!(Line::reader(folder).is_err(), "{folder:?}");
            assert!(Line::background(folder).is_err());
            assert!(Line::setup(folder, SetupStep::Install).is_err());
        }
    }

    /// A small program of Windows. Without a word it ends with 0, and with
    /// one that it does not know with 1.
    fn whoami(words: &'static str) -> Line {
        Line::new(system_folder().unwrap().join("whoami.exe"), words).unwrap()
    }

    #[test]
    fn a_started_program_tells_its_status() {
        for (words, status) in [("/logonid", 0), ("made-up", 1)] {
            let started = start(&whoami(words), DETACHED_PROCESS).unwrap();
            assert_eq!(ended(&started, &|| false), Ok(Some(status)), "{words}");
        }
    }

    /// The program that waits may end, and the other one goes on.
    #[test]
    fn nobody_has_to_wait_to_the_end() {
        let ping = system_folder().unwrap().join("ping.exe");
        let line = Line::new(ping, "-n 4 127.0.0.1").unwrap();
        let began = std::time::Instant::now();
        let started = start(&line, DETACHED_PROCESS).unwrap();
        assert_eq!(ended(&started, &|| true), Ok(None));
        assert!(began.elapsed().as_millis() < 2_500);
        assert_eq!(ended(&started, &|| false), Ok(Some(0)));
    }

    #[test]
    fn windows_takes_the_path_between_quotes() {
        // "open" stands here for the word that makes Windows ask for rights.
        assert_eq!(open_with(&whoami("made-up"), "open", 0), Ok(()));
    }

    #[test]
    fn only_a_plain_file_is_started() {
        let system = system_folder().unwrap();
        for path in [system.join("ccomem-no-such-file.exe"), system] {
            let line = Line::new(path, "").unwrap();
            assert!(!line.is_there());
            assert!(start(&line, 0).is_err() && open_with(&line, "open", 0).is_err());
        }
        assert!(whoami("").is_there());
    }
}
