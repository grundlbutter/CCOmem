//! Reading what a person types: whether anybody can type at all, one line,
//! and one line that is not shown on the screen. And whether the window that
//! they type in closes with the program.

use crate::{last_error, Error, Result};
use std::io::{BufRead, Read};
use std::sync::{Mutex, PoisonError};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetConsoleProcessList, GetConsoleWindow, GetStdHandle, SetConsoleCtrlHandler,
    SetConsoleMode, CONSOLE_MODE, ENABLE_ECHO_INPUT, STD_HANDLE, STD_INPUT_HANDLE,
    STD_OUTPUT_HANDLE,
};

/// The program's input or its output. Windows owns the handle, so nobody closes it here.
fn standard(which: STD_HANDLE) -> Option<HANDLE> {
    // SAFETY: the call takes one number and no memory.
    let handle = unsafe { GetStdHandle(which) };
    (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then_some(handle)
}

/// The program's input.
fn input() -> Option<HANDLE> {
    standard(STD_INPUT_HANDLE)
}

/// How a console treats what is typed or shown. `None` when this is no console.
fn mode(console: HANDLE) -> Option<CONSOLE_MODE> {
    let mut mode = 0;
    // SAFETY: the call refuses a handle that is no console, and `mode` is a place for one number.
    (unsafe { GetConsoleMode(console, &mut mode) } != 0).then_some(mode)
}

/// Whether the program's input is a console, so that a person can type. A
/// file, a pipe and no input at all are none.
pub fn input_is_console() -> bool {
    input().and_then(mode).is_some()
}

/// Whether the program has a console window for itself, such as one that was
/// opened by a double click. It closes with the program, and nobody can read
/// what was said last. One that is started from a shell shares its window. And where
/// the output goes into a file, there is nothing to read in the window.
pub fn window_closes_with_program() -> bool {
    let mut programs = [0; 2];
    // SAFETY: the array has as many places as the call is told.
    let count = unsafe { GetConsoleProcessList(programs.as_mut_ptr(), programs.len() as u32) };
    // SAFETY: the call takes nothing. What it gives is only compared.
    let window = unsafe { GetConsoleWindow() };
    let shown = standard(STD_OUTPUT_HANDLE).and_then(mode).is_some();
    count == 1 && !window.is_null() && shown && input_is_console()
}

/// The console that does not show what is typed now, as the number of its
/// handle, and how it was before.
static HIDDEN: Mutex<Option<(usize, CONSOLE_MODE)>> = Mutex::new(None);

/// Has the console show again what is typed, if a question for a secret
/// switched that off. A program that gives up waiting for the secret must
/// call this, for the console outlives the program and stays as it was left.
pub fn show_typing() {
    let hidden = HIDDEN.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some((input, before)) = hidden {
        // SAFETY: the handle is the console whose mode was changed, and the call takes no memory.
        let _nothing_to_do_if_it_fails = unsafe { SetConsoleMode(input as HANDLE, before) };
    }
}

/// What Windows calls when the person ends the program while they are asked
/// for a secret. It leaves everything else to who is asked next: Ctrl+C ends
/// the program as ever.
unsafe extern "system" fn ending(_: u32) -> BOOL {
    show_typing();
    0
}

/// A console that does not show what is typed. Dropping this puts it back to
/// how it was, and so does the end of the program by Ctrl+C.
struct Hidden;

impl Hidden {
    /// Switches the showing off. `None` when the input is no console: then
    /// nothing shows what comes.
    fn start(input: HANDLE) -> Result<Option<Hidden>> {
        let Some(before) = mode(input) else {
            return Ok(None);
        };
        // SAFETY: the handler is a function of this program that lives as long as it.
        if unsafe { SetConsoleCtrlHandler(Some(ending), 1) } == 0 {
            return Err(last_error("SetConsoleCtrlHandler"));
        }
        // From here on the drop takes both back.
        let hidden = Hidden;
        *HIDDEN.lock().unwrap_or_else(PoisonError::into_inner) = Some((input as usize, before));
        // SAFETY: the handle is a console, and the call takes no memory.
        if unsafe { SetConsoleMode(input, before & !ENABLE_ECHO_INPUT) } == 0 {
            return Err(last_error("SetConsoleMode"));
        }
        Ok(Some(hidden))
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        show_typing();
        // SAFETY: the handler is the one that was added.
        let _nothing_to_do_if_it_fails = unsafe { SetConsoleCtrlHandler(Some(ending), 0) };
    }
}

/// The next line without its ending, of at most `most` bytes. What a longer
/// line has over that comes as the next one. `None` when nothing comes any more.
fn line_from(from: &mut impl BufRead, most: u64) -> std::io::Result<Option<String>> {
    let mut line = Vec::new();
    if from.take(most).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    let line = line.strip_suffix(b"\n").unwrap_or(&line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    Ok(Some(String::from_utf8_lossy(line).into_owned()))
}

/// Waits for one typed line of at most `most` bytes, and gives it without its
/// ending. `None` when the input has ended.
pub fn read_line(most: u64) -> Result<Option<String>> {
    line_from(&mut std::io::stdin().lock(), most).map_err(|error| Error::Windows {
        call: "ReadConsoleW",
        code: error.raw_os_error().unwrap_or(0) as u32,
    })
}

/// The same for a secret: the console does not show what is typed. It shows
/// it again afterwards, also when reading failed. When the input is no
/// console the line is read as it comes.
pub fn read_hidden_line(most: u64) -> Result<Option<String>> {
    let _hidden = match input() {
        Some(input) => Hidden::start(input)?,
        None => None,
    };
    read_line(most)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::System::Console::{SetStdHandle, ENABLE_PROCESSED_INPUT};

    #[test]
    fn lines_come_without_their_ending() {
        let typed = format!("yes\r\n\n  no \n\u{fc}\n{}", "a".repeat(5000));
        let mut from = Cursor::new(typed.into_bytes());
        let mut next = || line_from(&mut from, 4096).unwrap();
        for line in ["yes", "", "  no ", "\u{fc}", &"a".repeat(4096)] {
            assert_eq!(next().as_deref(), Some(line));
        }
        assert_eq!(next(), Some("a".repeat(904)));
        assert_eq!(next(), None);
    }

    /// Set for the copy of this test program that a test below starts.
    const CHILD: &str = "CCOMEM_TEST_CONSOLE";

    /// Starts one test of this program once more, with a console of its own
    /// that has no window, and with a pipe as its input.
    fn child(test: &str, typed: &[u8]) -> String {
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([test, "--nocapture"])
            .env(CHILD, "1")
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(typed).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[test]
    fn a_pipe_is_no_console_and_is_read() {
        if std::env::var_os(CHILD).is_some() {
            assert!(!input_is_console());
            let first = read_hidden_line(100).unwrap();
            let (second, third) = (read_line(100).unwrap(), read_line(100).unwrap());
            println!("told {first:?} {second:?} {third:?}");
            return;
        }
        let told = child("a_pipe_is_no_console_and_is_read", b"made up\r\nmore");
        let expected = r#"told Some("made up") Some("more") None"#;
        assert!(told.contains(expected), "{told}");
    }

    /// The console of this process, whatever its input is.
    fn console() -> std::fs::File {
        let mut both = std::fs::File::options();
        both.read(true).write(true).open("CONIN$").unwrap()
    }

    #[test]
    fn a_console_hides_and_shows_again() {
        if std::env::var_os(CHILD).is_some() {
            let console = console();
            let input = console.as_raw_handle();
            let before = mode(input).unwrap();
            assert_ne!(before & ENABLE_ECHO_INPUT, 0);
            let hidden = Hidden::start(input).unwrap().unwrap();
            assert_eq!(mode(input), Some(before & !ENABLE_ECHO_INPUT));
            drop(hidden);
            assert_eq!(mode(input), Some(before));

            // Who gives up waiting shows it again. The reading that ends later changes nothing.
            let hidden = Hidden::start(input).unwrap().unwrap();
            show_typing();
            assert_eq!(mode(input), Some(before));
            let other = before & !ENABLE_PROCESSED_INPUT;
            // SAFETY: the handle is a console, and the call takes no memory.
            assert_ne!(unsafe { SetConsoleMode(input, other) }, 0);
            drop(hidden);
            assert_eq!(mode(input), Some(other));
            println!("told");
            return;
        }
        assert!(child("a_console_hides_and_shows_again", b"").contains("told"));
    }

    /// Runs this command line in a console window of its own that is not shown,
    /// and gives the number that it ends with.
    fn in_a_window(command: &str) -> u32 {
        use std::ptr::null;
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{
            CreateProcessW, GetExitCodeProcess, WaitForSingleObject, CREATE_NEW_CONSOLE,
            PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
        };
        let mut command: Vec<u16> = command.encode_utf16().chain([0]).collect();
        // SAFETY: both structures are plain numbers and pointers, for which zero is a value. The command
        // line ends with a zero and may be written to, and both handles are closed once.
        unsafe {
            let mut start: STARTUPINFOW = std::mem::zeroed();
            start.cb = size_of::<STARTUPINFOW>() as u32;
            // And `wShowWindow` stays 0, which hides the window.
            start.dwFlags = STARTF_USESHOWWINDOW;
            let mut started: PROCESS_INFORMATION = std::mem::zeroed();
            let done = CreateProcessW(
                null(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_NEW_CONSOLE,
                null(),
                null(),
                &start,
                &mut started,
            );
            assert_ne!(done, 0, "{}", last_error("CreateProcessW"));
            let waited = WaitForSingleObject(started.hProcess, 20_000);
            assert_eq!(waited, WAIT_OBJECT_0);
            let mut ended = 0;
            assert_ne!(GetExitCodeProcess(started.hProcess, &mut ended), 0);
            CloseHandle(started.hThread);
            CloseHandle(started.hProcess);
            ended
        }
    }

    #[test]
    fn only_a_window_of_its_own_closes() {
        const TEST: &str = "only_a_window_of_its_own_closes";
        if std::env::var_os(CHILD).is_none() {
            let told = child(TEST, b"");
            assert!(told.contains("told"), "{told}");
            return;
        }
        // SAFETY: the call takes nothing. What it gives is only compared.
        if unsafe { GetConsoleWindow() }.is_null() {
            // The program is alone in this console too, but there is no window that closes.
            assert!(!window_closes_with_program());
            let this = std::env::current_exe().unwrap();
            let once_more = format!("\"{}\" {TEST}", this.display());
            assert_eq!(in_a_window(&once_more), 0);
            println!("told");
            return;
        }
        assert!(window_closes_with_program());
        // The same window for a program whose output goes elsewhere.
        let shown = standard(STD_OUTPUT_HANDLE).unwrap();
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        for (output, closes) in [(file.as_raw_handle(), false), (shown, true)] {
            // SAFETY: the handle is open, and the file lives until the output is the console again.
            assert_ne!(unsafe { SetStdHandle(STD_OUTPUT_HANDLE, output) }, 0);
            assert_eq!(window_closes_with_program(), closes);
        }
        // While another program shares the window it stays, as with a shell. A program joins
        // the console a moment after its start.
        let becomes = |closes: bool| {
            let started = std::time::Instant::now();
            while window_closes_with_program() != closes {
                assert!(started.elapsed() < std::time::Duration::from_secs(10));
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let mut other = Command::new("sort.exe")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        becomes(false);
        drop(other.stdin.take());
        other.wait().unwrap();
        becomes(true);
    }

    /// Set for the program that is asked for a secret in the test below.
    const ASKED: &str = "CCOMEM_TEST_ASKED";

    #[test]
    fn ctrl_c_shows_typing_again() {
        use windows_sys::Win32::System::Console::{GenerateConsoleCtrlEvent, CTRL_C_EVENT};
        const TEST: &str = "ctrl_c_shows_typing_again";
        let long = std::time::Duration::from_secs(20);
        if std::env::var_os(ASKED).is_some() {
            // Who started the tests may have switched Ctrl+C off for all that they start.
            // SAFETY: without a handler the call only changes how this process takes Ctrl+C.
            assert_ne!(unsafe { SetConsoleCtrlHandler(None, 0) }, 0);
            let console = console();
            let _hidden = Hidden::start(console.as_raw_handle()).unwrap();
            std::thread::sleep(long);
            return;
        }
        if std::env::var_os(CHILD).is_some() {
            let console = console();
            let input = console.as_raw_handle();
            let before = mode(input).unwrap();
            let mut asked = Command::new(std::env::current_exe().unwrap())
                .args([TEST, "--nocapture"])
                .env(ASKED, "1")
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            let started = std::time::Instant::now();
            while mode(input) == Some(before) && started.elapsed() < long {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(mode(input), Some(before & !ENABLE_ECHO_INPUT));
            // This process goes on. The console is its own, so nobody else hears of it.
            // SAFETY: both calls take plain numbers, and no handler.
            unsafe {
                assert_ne!(SetConsoleCtrlHandler(None, 1), 0);
                assert_ne!(GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0), 0);
            }
            assert!(!asked.wait().unwrap().success());
            assert!(started.elapsed() < long);
            assert_eq!(mode(input), Some(before));
            println!("told");
            return;
        }
        assert!(child(TEST, b"").contains("told"));
    }
}
