//! Asking Windows for administrator rights: setup starts its own file once more, and Windows
//! asks the person before it does.
//!
//! What Windows is asked is made by a pure function, [`elevate_request`], and that is what
//! the tests hold. No test calls [`run_elevated`].

use std::mem::size_of;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_BAD_ARGUMENTS, ERROR_CANCELLED, ERROR_INVALID_HANDLE};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::programs::{joined, quoted, Started};
use crate::text::wide;
use crate::{last_error, own_file, system_folder, Result, WinError};

/// The only words that setup starts itself with.
const STEPS: [&[&str]; 6] = [
    &["elevated", "install", "service=auto"],
    &["elevated", "install", "service=manual"],
    &["elevated", "install", "service=none"],
    &["elevated", "uninstall"],
    &["elevated", "raw", "on"],
    &["elevated", "raw", "off"],
];

/// Why a step was not run with administrator rights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevateError {
    /// The person answered Windows' question with no.
    Declined,
    /// Windows could not start the step, or the wait for it failed. The number is the one
    /// that Windows gave.
    Failed(u32),
}

impl From<WinError> for ElevateError {
    fn from(error: WinError) -> ElevateError {
        match error.code {
            ERROR_CANCELLED => ElevateError::Declined,
            code => ElevateError::Failed(code),
        }
    }
}

/// What Windows is asked to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElevateRequest {
    /// How: the word that has Windows ask for administrator rights.
    pub verb: &'static str,
    /// The program: this program's own file, between double quotes.
    pub file: String,
    /// Its words, with a space between them.
    pub words: String,
    /// The folder it starts in: the system folder.
    pub folder: String,
}

/// Makes the request for one of the steps that setup starts itself for. Any other words are
/// refused.
pub fn elevate_request(
    own_file: &Path,
    system_folder: &Path,
    words: &[&str],
) -> Result<ElevateRequest> {
    let refused = WinError {
        call: "words that are no step of setup",
        code: ERROR_BAD_ARGUMENTS,
    };
    if !STEPS.contains(&words) {
        return Err(refused);
    }
    Ok(ElevateRequest {
        verb: "runas",
        file: quoted(own_file)?,
        words: joined(words)?,
        folder: system_folder.to_str().ok_or(refused)?.to_string(),
    })
}

/// Starts this program once more with administrator rights, for one of its steps, waits for
/// it to end and gives the status it ended with. Windows asks the person first.
pub fn run_elevated(words: &[&str]) -> std::result::Result<u32, ElevateError> {
    let request = elevate_request(&own_file()?, &system_folder()?, words)?;
    let started = ask(&request, SW_SHOWNORMAL)?;
    // Without a limit the wait ends only when the step has ended.
    match started.wait(None)? {
        Some(status) => Ok(status),
        None => Err(ElevateError::Failed(ERROR_INVALID_HANDLE)),
    }
}

/// The part of Windows that starts programs for people uses COM, which a program switches on
/// first. It is switched off when this is dropped.
struct Com(bool);

impl Com {
    fn on() -> Com {
        let how = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
        // SAFETY: the null pointer is what the call asks for. If COM is on already in
        // another way, the call says so and changes nothing, and that serves as well.
        let answer = unsafe { CoInitializeEx(null_mut(), how as u32) };
        Com(answer >= 0)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: COM was switched on by this value, on this thread, once.
            unsafe { CoUninitialize() };
        }
    }
}

/// Has Windows start what the request says.
fn ask(request: &ElevateRequest, show: i32) -> Result<Started> {
    let verb = wide(request.verb)?;
    let file = wide(&request.file)?;
    let words = wide(&request.words)?;
    let folder = wide(&request.folder)?;
    let mut about = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: words.as_ptr(),
        lpDirectory: folder.as_ptr(),
        nShow: show,
        ..SHELLEXECUTEINFOW::default()
    };

    let _com = Com::on();
    // SAFETY: `about` is whole, and every text it names ends with a zero and lives until
    // after the call.
    if unsafe { ShellExecuteExW(&mut about) } == 0 {
        return Err(last_error("ShellExecuteExW"));
    }
    if about.hProcess.is_null() {
        return Err(WinError {
            call: "ShellExecuteExW",
            code: ERROR_INVALID_HANDLE,
        });
    }
    // SAFETY: Windows just gave out this handle and nothing else holds it.
    Ok(Started::new(unsafe {
        OwnedHandle::from_raw_handle(about.hProcess)
    }))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::time::Duration;

    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    use super::{ask, elevate_request, ElevateError, ElevateRequest, WinError};
    use crate::files::tests::TestFolder;
    use crate::programs::quoted;
    use crate::system_folder;

    const OWN: &str = "X:\\made up\\ccomem-setup.exe";
    const SYSTEM: &str = "X:\\Windows\\System32";

    #[test]
    fn each_step_is_asked_for_like_this() {
        for (words, joined) in [
            (
                &["elevated", "install", "service=auto"][..],
                "elevated install service=auto",
            ),
            (
                &["elevated", "install", "service=manual"],
                "elevated install service=manual",
            ),
            (
                &["elevated", "install", "service=none"],
                "elevated install service=none",
            ),
            (&["elevated", "uninstall"], "elevated uninstall"),
            (&["elevated", "raw", "on"], "elevated raw on"),
            (&["elevated", "raw", "off"], "elevated raw off"),
        ] {
            assert_eq!(
                elevate_request(Path::new(OWN), Path::new(SYSTEM), words),
                Ok(ElevateRequest {
                    verb: "runas",
                    file: format!("\"{OWN}\""),
                    words: joined.to_string(),
                    folder: SYSTEM.to_string(),
                })
            );
        }
    }

    #[test]
    fn other_words_and_other_files_are_refused() {
        for words in [
            &[][..],
            &["elevated"],
            &["uninstall"],
            &["elevated", "install"],
            &["elevated", "install", "service=other"],
            &["elevated", "uninstall", "more"],
            &["elevated uninstall"],
        ] {
            let request = elevate_request(Path::new(OWN), Path::new(SYSTEM), words);
            assert!(request.is_err(), "{words:?}");
        }
        let words = ["elevated", "uninstall"];
        for file in ["ccomem-setup.exe", "X:\\a\"b\\ccomem-setup.exe"] {
            assert!(elevate_request(Path::new(file), Path::new(SYSTEM), &words).is_err());
        }
    }

    /// The call itself, with the ordinary word "open" in place of the one that has Windows
    /// ask for rights: a small program of Windows, in a folder with a space in its name, is
    /// started without a window, and its status comes back.
    #[test]
    fn windows_takes_a_file_between_quotes() {
        let test = TestFolder::new();
        let folder = test.0.join("made up");
        fs::create_dir(&folder).expect("a folder");
        let program = folder.join("alpha.exe");
        let system = system_folder().expect("the system folder");
        fs::copy(system.join("whoami.exe"), &program).expect("a copy");

        for (words, status) in [("", 0), ("no-such-word", 1)] {
            let request = ElevateRequest {
                verb: "open",
                file: quoted(&program).expect("a full path"),
                words: words.to_string(),
                folder: system.to_str().expect("plain text").to_string(),
            };
            let started = ask(&request, SW_HIDE).expect("it starts");
            let ended = started.wait(Some(Duration::from_secs(30)));
            assert_eq!(ended, Ok(Some(status)));
        }
    }

    #[test]
    fn a_no_is_told_from_a_failure() {
        let error = |code| {
            ElevateError::from(WinError {
                call: "made up",
                code,
            })
        };

        assert_eq!(error(1223), ElevateError::Declined);
        assert_eq!(error(5), ElevateError::Failed(5));
    }
}
