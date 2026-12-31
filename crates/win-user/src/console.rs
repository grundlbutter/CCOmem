//! Reading what a person types: whether anybody can type at all, one line,
//! and one line that is not shown on the screen.

use crate::{last_error, Error, Result};
use std::io::{BufRead, Read};
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetStdHandle, SetConsoleMode, CONSOLE_MODE, ENABLE_ECHO_INPUT, STD_INPUT_HANDLE,
};

/// The program's input. Windows owns the handle, so nobody closes it here.
fn input() -> Option<HANDLE> {
    // SAFETY: the call takes one number and no memory.
    let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then_some(handle)
}

/// How a console treats what is typed. `None` when this is no console.
fn mode(input: HANDLE) -> Option<CONSOLE_MODE> {
    let mut mode = 0;
    // SAFETY: the call refuses a handle that is no console, and `mode` is a place for one number.
    (unsafe { GetConsoleMode(input, &mut mode) } != 0).then_some(mode)
}

/// Whether the program's input is a console, so that a person can type. A
/// file, a pipe and no input at all are none.
pub fn input_is_console() -> bool {
    input().and_then(mode).is_some()
}

/// A console that does not show what is typed. Dropping this puts it back to
/// how it was.
struct Hidden {
    input: HANDLE,
    before: CONSOLE_MODE,
}

impl Hidden {
    /// Switches the showing off. `None` when the input is no console: then
    /// nothing shows what comes.
    fn start(input: HANDLE) -> Result<Option<Hidden>> {
        let Some(before) = mode(input) else {
            return Ok(None);
        };
        // SAFETY: the handle is a console, and the call takes no memory.
        if unsafe { SetConsoleMode(input, before & !ENABLE_ECHO_INPUT) } == 0 {
            return Err(last_error("SetConsoleMode"));
        }
        Ok(Some(Hidden { input, before }))
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        // SAFETY: the handle is the console whose mode was changed, and the call takes no memory.
        let _nothing_to_do_if_it_fails = unsafe { SetConsoleMode(self.input, self.before) };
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

    #[test]
    fn a_console_hides_and_shows_again() {
        if std::env::var_os(CHILD).is_some() {
            let console = std::fs::File::options()
                .read(true)
                .write(true)
                .open("CONIN$")
                .unwrap();
            let input = console.as_raw_handle();
            let before = mode(input).unwrap();
            assert_ne!(before & ENABLE_ECHO_INPUT, 0);
            let hidden = Hidden::start(input).unwrap().unwrap();
            assert_eq!(mode(input), Some(before & !ENABLE_ECHO_INPUT));
            drop(hidden);
            assert_eq!(mode(input), Some(before));
            println!("told");
            return;
        }
        assert!(child("a_console_hides_and_shows_again", b"").contains("told"));
    }
}
