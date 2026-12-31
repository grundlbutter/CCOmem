//! Starting one of CCOmem's own programs, by its full path and with fixed words. No command
//! shell has a part in it.

use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::null;
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_BAD_PATHNAME, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, WaitForSingleObject, CREATE_NEW_CONSOLE, CREATE_NO_WINDOW,
    DETACHED_PROCESS, INFINITE, PROCESS_INFORMATION, STARTUPINFOW,
};

use crate::text::wide;
use crate::{last_error, system_folder, Result, WinError};

/// What a started program shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    /// A console window of its own.
    OwnConsole,
    /// No window: it runs until it has done its work.
    Hidden,
    /// No console at all: it goes on by itself.
    Detached,
}

/// A program that was started.
#[derive(Debug)]
pub struct Started(OwnedHandle);

impl Started {
    /// Takes the handle of a process that Windows just gave out.
    pub(crate) fn new(process: OwnedHandle) -> Started {
        Started(process)
    }

    /// Waits until the program has ended, and gives the status it ended with. Gives nothing
    /// when it still runs after `limit`. Without a limit the wait goes on until the end.
    pub fn wait(&self, limit: Option<Duration>) -> Result<Option<u32>> {
        let limit = match limit {
            Some(limit) => u32::try_from(limit.as_millis()).unwrap_or(INFINITE - 1),
            None => INFINITE,
        };
        // SAFETY: the handle is open for as long as `self` lives.
        match unsafe { WaitForSingleObject(self.0.as_raw_handle(), limit) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Ok(None),
            _ => return Err(last_error("WaitForSingleObject")),
        }
        let mut status = 0;
        // SAFETY: the handle is open, and `status` is a place for one number.
        if unsafe { GetExitCodeProcess(self.0.as_raw_handle(), &mut status) } == 0 {
            return Err(last_error("GetExitCodeProcess"));
        }
        Ok(Some(status))
    }
}

/// Starts the program at `path`, a full path, with these words. It starts in the system
/// folder and gets nothing that this program has open.
pub fn start_program(path: &Path, words: &[&str], window: Window) -> Result<Started> {
    let quoted = quoted(path)?;
    let words = joined(words)?;
    let mut command = wide(format!("{quoted} {words}"))?;
    let path = wide(path)?;
    let folder = wide(system_folder()?)?;
    let flags = match window {
        Window::OwnConsole => CREATE_NEW_CONSOLE,
        Window::Hidden => CREATE_NO_WINDOW,
        Window::Detached => DETACHED_PROCESS,
    };
    let start = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..STARTUPINFOW::default()
    };
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: every text ends with a zero, and `command` may be written, which this call
    // asks for. `start` is whole, and `started` is a place for one such value. The null
    // pointers are allowed.
    let made = unsafe {
        CreateProcessW(
            path.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            flags,
            null(),
            folder.as_ptr(),
            &start,
            &mut started,
        )
    };
    if made == 0 {
        return Err(last_error("CreateProcessW"));
    }
    // SAFETY: Windows just gave out both handles and nothing else holds them. The one of the
    // thread is not needed and is closed at once.
    let (process, _thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(started.hProcess),
            OwnedHandle::from_raw_handle(started.hThread),
        )
    };
    Ok(Started::new(process))
}

/// A full path between double quotes. A path that is not full, or that holds a double quote,
/// is refused.
pub(crate) fn quoted(path: &Path) -> Result<String> {
    match path.to_str() {
        Some(text) if path.is_absolute() && !text.contains('"') => Ok(format!("\"{text}\"")),
        _ => Err(WinError {
            call: "a path that is not a full one",
            code: ERROR_BAD_PATHNAME,
        }),
    }
}

/// Words with a space between them. A word that is not made of small letters, `-` and `=` is
/// refused, so none needs quotes.
pub(crate) fn joined(words: &[&str]) -> Result<String> {
    let plain = |word: &&str| {
        !word.is_empty()
            && word
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || matches!(byte, b'-' | b'='))
    };
    if words.iter().all(plain) {
        Ok(words.join(" "))
    } else {
        Err(WinError {
            call: "a word that is not a plain one",
            code: ERROR_BAD_PATHNAME,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::{joined, quoted, start_program, Window};
    use crate::files::tests::TestFolder;
    use crate::{remove_file, replace, system_folder};

    #[test]
    fn a_program_is_started_and_waited_for() {
        // A small program of Windows that prints and ends. Without a word it says who runs
        // it and ends with 0, and with a word it does not know it ends with 1.
        let path = system_folder()
            .expect("the system folder")
            .join("whoami.exe");
        for (words, status) in [(&[][..], 0), (&["no-such-word"], 1)] {
            for window in [Window::Hidden, Window::Detached] {
                let started = start_program(&path, words, window).expect("it starts");

                let ended = started.wait(Some(Duration::from_secs(30)));
                assert_eq!(ended, Ok(Some(status)), "{words:?}");
                assert_eq!(started.wait(None), Ok(Some(status)));
            }
        }
    }

    #[test]
    fn a_wait_can_end_before_the_program() {
        let path = system_folder()
            .expect("the system folder")
            .join("waitfor.exe");
        // It waits for a signal of this name, which nobody gives. The test ends it.
        let started = start_program(&path, &["ccomemtest"], Window::Hidden).expect("it starts");

        assert_eq!(started.wait(Some(Duration::from_millis(50))), Ok(None));
        end(&started);
        assert_eq!(started.wait(Some(Duration::from_secs(30))), Ok(Some(7)));
    }

    /// A program that runs can be neither replaced nor removed, but it can be given another
    /// name, and then another file can have its old one. The removal is built on that.
    #[test]
    fn a_running_program_can_be_moved_away() {
        let test = TestFolder::new();
        let (path, aside) = (test.0.join("a.exe"), test.0.join("a.exe.gone"));
        let waitfor = system_folder().expect("a folder").join("waitfor.exe");
        std::fs::copy(waitfor, &path).expect("a copy");
        let started = start_program(&path, &["ccomemtesttwo"], Window::Hidden).expect("it starts");
        assert_eq!(started.wait(Some(Duration::from_millis(50))), Ok(None));
        let new = test.0.join("a.exe.new");
        std::fs::write(&new, b"MZ new").expect("a file");

        assert!(replace(&new, &path).is_err());
        assert!(remove_file(&path).is_err());
        assert_eq!(replace(&path, &aside), Ok(()));
        assert_eq!(replace(&new, &path), Ok(()));
        assert!(remove_file(&aside).is_err(), "it still runs");
        end(&started);
        assert_eq!(started.wait(Some(Duration::from_secs(30))), Ok(Some(7)));
    }

    /// Ends a program that this test started.
    fn end(started: &super::Started) {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Threading::TerminateProcess;

        // SAFETY: the handle is open and is the one of a program that this test started.
        assert_ne!(unsafe { TerminateProcess(started.0.as_raw_handle(), 7) }, 0);
    }

    #[test]
    fn only_full_paths_and_plain_words() {
        assert_eq!(
            quoted(Path::new("X:\\made up\\alpha.exe")).as_deref(),
            Ok("\"X:\\made up\\alpha.exe\"")
        );
        for path in ["alpha.exe", "\\alpha.exe", "X:alpha.exe", "", "X:\\a\"b"] {
            assert!(quoted(Path::new(path)).is_err(), "{path}");
        }
        assert_eq!(joined(&["ha", "setup"]).as_deref(), Ok("ha setup"));
        assert_eq!(joined(&["service=auto"]).as_deref(), Ok("service=auto"));
        assert_eq!(joined(&[]).as_deref(), Ok(""));
        for word in ["", "a b", "a\"", "A", "..", "a\\b", "a/b", "%a%", "\u{e4}"] {
            assert!(joined(&["run", word]).is_err(), "{word}");
        }
    }
}
