//! For the tests of the setup program: running the built program the way a person does who
//! types its name at a console.
//!
//! The setup program has no console of its own. Started from a console window it has to find
//! that console by itself, and no pipe of a test shows whether it does. So this makes a
//! console that has no window, starts Windows' own command shell at it with one command, and
//! gives a test what that console was given to show.
//!
//! This is switched on by the feature `testkit` only, and only tests switch it on. The
//! command is made here from a program's path and a few plain words. Anything that the shell
//! could read as more than text is refused before the shell is started.

use std::ffi::{c_void, OsStr, OsString};
use std::fs::File;
use std::io::Read;
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::{ClosePseudoConsole, CreatePseudoConsole, COORD, HPCON};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
    InitializeProcThreadAttributeList, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject, EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

use crate::{last_error, Result, WinError};

/// How wide and how high the console is, in characters. It is wide, so that no line of the
/// setup program is broken in two.
const CONSOLE_SIZE: COORD = COORD { X: 250, Y: 50 };

/// The console counts as quiet when it was given nothing new for this long.
const QUIET: Duration = Duration::from_millis(300);

/// The longest wait for the console to become quiet, and for it to close.
const LONGEST_WAIT: Duration = Duration::from_secs(5);

/// How a program ended that was run at a console, and what the console showed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtConsole {
    /// The exit status of the program, as the shell passed it on.
    pub status: u32,
    /// All that the console was given to show. Among it are the signs that steer a console:
    /// look for a text in it, and do not compare the whole.
    pub shown: String,
}

/// Why a program was not run at a console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleRunError {
    /// A path or a word has a character that the shell could read as more than text. Nothing
    /// was started.
    NotPlain,
    /// The program did not end in time, and the shell that ran it was ended.
    TimedOut,
    /// A Windows call failed.
    Windows(WinError),
}

impl From<WinError> for ConsoleRunError {
    fn from(error: WinError) -> Self {
        ConsoleRunError::Windows(error)
    }
}

/// Runs `program` with `words` at a console without a window, through Windows' own command
/// shell, as a person does who types the line at a console. With `output_file`, the shell
/// sends what the program prints into that file, as a person does with `>`.
///
/// The paths may hold no double quote, none of `% ^ & | < > !` and no control character, and
/// each word only the letters a to z in lower case, digits, `=` and `-`. The shell is started
/// by its full path in Windows' system folder, with that folder as its current folder, and
/// it is told not to run the commands that a person's settings add to every start of it.
pub fn run_at_console(
    program: &Path,
    words: &[&str],
    output_file: Option<&Path>,
    time_limit: Duration,
) -> std::result::Result<AtConsole, ConsoleRunError> {
    let system_folder = system_folder()?;
    let shell = system_folder.join("cmd.exe");
    let command_line =
        command_line(&shell, program, words, output_file).ok_or(ConsoleRunError::NotPlain)?;

    let (input_read, _input_write) = pipe()?;
    let (output_read, output_write) = pipe()?;
    let console = PseudoConsole::new(&input_read, &output_write)?;
    // The console has ends of its own now. With these two closed, reading ends when the
    // console is closed.
    drop((input_read, output_write));
    let shown = Shown::read_from(output_read);

    let mut attribute = ConsoleAttribute::new(&console)?;
    let process = start(&shell, &command_line, &system_folder, &mut attribute)?;
    let status = wait_for(&process, time_limit)?;

    shown.wait_until_quiet();
    drop(console);
    Ok(AtConsole {
        status,
        shown: shown.take_when_closed(),
    })
}

/// The one line that the shell is started with, or nothing when a part of it is not plain.
fn command_line(
    shell: &Path,
    program: &Path,
    words: &[&str],
    output_file: Option<&Path>,
) -> Option<String> {
    // The shell takes the text between the outermost quotes as the command.
    let mut line = format!(
        "\"{}\" /d /c \"\"{}\"",
        plain_path(shell)?,
        plain_path(program)?
    );
    for word in words {
        line.push(' ');
        line.push_str(plain_word(word)?);
    }
    if let Some(file) = output_file {
        line.push_str(&format!(" > \"{}\"", plain_path(file)?));
    }
    line.push('"');
    Some(line)
}

/// A path as text, when the shell reads all of it as text between double quotes.
fn plain_path(path: &Path) -> Option<&str> {
    let text = path.to_str()?;
    let plain = |character: char| !character.is_control() && !"\"%^&|<>!".contains(character);
    (!text.is_empty() && text.chars().all(plain)).then_some(text)
}

/// A word, when it is made of nothing but small letters, digits, `=` and `-`.
fn plain_word(word: &str) -> Option<&str> {
    let plain =
        |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"=-".contains(&byte);
    (!word.is_empty() && word.bytes().all(plain)).then_some(word)
}

/// Windows' system folder, where its own programs are.
fn system_folder() -> Result<PathBuf> {
    let mut text = [0u16; 260];
    // SAFETY: `text` may be written and is as long as the length given.
    let length = unsafe { GetSystemDirectoryW(text.as_mut_ptr(), text.len() as u32) } as usize;
    // Zero is a failure. A number that is not smaller than the room says the name did not fit.
    match text.get(..length) {
        Some(name) if length > 0 && length < text.len() => {
            Ok(PathBuf::from(OsString::from_wide(name)))
        }
        _ => Err(last_error("GetSystemDirectoryW")),
    }
}

/// A text as Windows takes it: UTF-16, with a zero at its end.
fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// The two ends of a new pipe: what is written into the second can be read from the first.
fn pipe() -> Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    // SAFETY: the two places are each for one handle. No settings of its own are given.
    let made = unsafe { CreatePipe(&mut read, &mut write, null(), 0) };
    if made == 0 {
        return Err(last_error("CreatePipe"));
    }
    // SAFETY: Windows just gave out these two handles and nothing else holds them, so these
    // two values alone close them.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    })
}

/// A console without a window. It is closed when the value is dropped, and Windows then ends
/// what still runs at it.
struct PseudoConsole(HPCON);

impl PseudoConsole {
    /// Makes a console that reads what is typed from `input` and writes what it shows to
    /// `output`.
    fn new(input: &OwnedHandle, output: &OwnedHandle) -> Result<PseudoConsole> {
        let mut console: HPCON = 0;
        // SAFETY: the two pipe ends are open for as long as they are borrowed, and Windows
        // makes handles of its own from them. `console` is a place for one handle.
        let result = unsafe {
            CreatePseudoConsole(
                CONSOLE_SIZE,
                input.as_raw_handle(),
                output.as_raw_handle(),
                0,
                &mut console,
            )
        };
        // This call answers with zero when it worked, and with its error number otherwise.
        if result != 0 {
            return Err(WinError {
                call: "CreatePseudoConsole",
                code: result as u32,
            });
        }
        Ok(PseudoConsole(console))
    }
}

impl Drop for PseudoConsole {
    fn drop(&mut self) {
        // SAFETY: the handle came from `CreatePseudoConsole` and is closed once, here.
        unsafe { ClosePseudoConsole(self.0) };
    }
}

/// The list of extra settings for a new process. It holds one: the console to run at. The
/// list is deleted when the value is dropped.
struct ConsoleAttribute {
    /// The memory that Windows keeps the list in. Whole words, so that it is aligned.
    memory: Vec<usize>,
}

impl ConsoleAttribute {
    fn new(console: &PseudoConsole) -> Result<ConsoleAttribute> {
        let mut size = 0;
        // SAFETY: with no list given, the call only writes into `size` how many bytes a list
        // for one setting needs. It is meant to answer "not enough room" here.
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
        if size == 0 {
            return Err(last_error("InitializeProcThreadAttributeList"));
        }

        let mut memory = vec![0_usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: `memory` may be written, is aligned, and is at least `size` bytes long.
        let made = unsafe {
            InitializeProcThreadAttributeList(memory.as_mut_ptr().cast(), 1, 0, &mut size)
        };
        if made == 0 {
            return Err(last_error("InitializeProcThreadAttributeList"));
        }
        // From here on the list is deleted when `attribute` is dropped.
        let mut attribute = ConsoleAttribute { memory };

        // SAFETY: the list was just made with room for one setting. The value of this setting
        // is the console's handle itself, and it has the size given.
        let set = unsafe {
            UpdateProcThreadAttribute(
                attribute.list(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console.0 as *const c_void,
                size_of::<HPCON>(),
                null_mut(),
                null(),
            )
        };
        if set == 0 {
            return Err(last_error("UpdateProcThreadAttribute"));
        }
        Ok(attribute)
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.memory.as_mut_ptr().cast()
    }
}

impl Drop for ConsoleAttribute {
    fn drop(&mut self) {
        // SAFETY: the list was made in `new` and is deleted once, here.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

/// Starts the shell at the console of `attribute` with one command line, in `folder`.
fn start(
    shell: &Path,
    command_line: &str,
    folder: &Path,
    attribute: &mut ConsoleAttribute,
) -> Result<OwnedHandle> {
    let shell = wide(shell.as_os_str());
    let mut command_line = wide(OsStr::new(command_line));
    let folder = wide(folder.as_os_str());

    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    // The shell is told that its three standard handles are given, and it is given none. So
    // it takes the console's, and never the ones of the test that starts it.
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.lpAttributeList = attribute.list();
    let mut process = PROCESS_INFORMATION::default();

    // SAFETY: the three texts are UTF-16 and end with a zero, and the command line may be
    // written to. The startup data is as long as it says, and its list lives longer than
    // this call. `process` is a place for the answer. No handle is passed on.
    let created = unsafe {
        CreateProcessW(
            shell.as_ptr(),
            command_line.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT,
            null(),
            folder.as_ptr(),
            &startup.StartupInfo,
            &mut process,
        )
    };
    if created == 0 {
        return Err(last_error("CreateProcessW"));
    }
    // SAFETY: Windows just gave out these two handles and nothing else holds them, so these
    // two values alone close them.
    let (process, _thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(process.hProcess),
            OwnedHandle::from_raw_handle(process.hThread),
        )
    };
    Ok(process)
}

/// Waits for a process to end and gives its exit status. A process that does not end in time
/// is ended.
fn wait_for(
    process: &OwnedHandle,
    time_limit: Duration,
) -> std::result::Result<u32, ConsoleRunError> {
    let milliseconds = u32::try_from(time_limit.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: the process handle is open for as long as it is borrowed.
    let waited = unsafe { WaitForSingleObject(process.as_raw_handle(), milliseconds) };
    if waited == WAIT_TIMEOUT {
        // SAFETY: the process handle is open for as long as it is borrowed.
        let ended = unsafe { TerminateProcess(process.as_raw_handle(), 1) };
        return Err(if ended == 0 {
            ConsoleRunError::Windows(last_error("TerminateProcess"))
        } else {
            ConsoleRunError::TimedOut
        });
    }
    if waited != WAIT_OBJECT_0 {
        return Err(last_error("WaitForSingleObject").into());
    }

    let mut status = 0;
    // SAFETY: the process handle is open, and `status` is a place for one number.
    let got = unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut status) };
    if got == 0 {
        return Err(last_error("GetExitCodeProcess").into());
    }
    Ok(status)
}

/// What a console was given to show, gathered by a thread of its own while the console lives.
struct Shown {
    bytes: Arc<Mutex<Vec<u8>>>,
    closed: Arc<AtomicBool>,
}

impl Shown {
    /// Starts to read all that the console writes into the other end of `pipe`.
    fn read_from(pipe: OwnedHandle) -> Shown {
        let shown = Shown {
            bytes: Arc::new(Mutex::new(Vec::new())),
            closed: Arc::new(AtomicBool::new(false)),
        };
        let (bytes, closed) = (Arc::clone(&shown.bytes), Arc::clone(&shown.closed));
        thread::spawn(move || {
            let mut pipe = File::from(pipe);
            let mut buffer = [0_u8; 4096];
            // Reading ends when the console is closed: then the pipe has no writer left.
            while let Ok(count @ 1..) = pipe.read(&mut buffer) {
                if let (Ok(mut bytes), Some(read)) = (bytes.lock(), buffer.get(..count)) {
                    bytes.extend_from_slice(read);
                }
            }
            closed.store(true, Ordering::SeqCst);
        });
        shown
    }

    fn length(&self) -> usize {
        self.bytes.lock().map(|bytes| bytes.len()).unwrap_or(0)
    }

    /// Waits until the console was given nothing new for a while. A console shows what a
    /// program printed a moment after the program has ended.
    fn wait_until_quiet(&self) {
        let start = Instant::now();
        let (mut length, mut since) = (self.length(), Instant::now());
        while since.elapsed() < QUIET && start.elapsed() < LONGEST_WAIT {
            thread::sleep(Duration::from_millis(20));
            if self.length() != length {
                (length, since) = (self.length(), Instant::now());
            }
        }
    }

    /// Waits until the console is closed and gives all that it showed.
    fn take_when_closed(self) -> String {
        let start = Instant::now();
        while !self.closed.load(Ordering::SeqCst) && start.elapsed() < LONGEST_WAIT {
            thread::sleep(Duration::from_millis(20));
        }
        match self.bytes.lock() {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(_) => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{command_line, plain_path, plain_word};

    #[test]
    fn the_command_is_one_quoted_line() {
        let line = command_line(
            Path::new(r"X:\System\cmd.exe"),
            Path::new(r"X:\Work Folder\ccomem-setup.exe"),
            &["plan", "start=windows"],
            None,
        );

        assert_eq!(
            line.as_deref(),
            Some(
                r#""X:\System\cmd.exe" /d /c ""X:\Work Folder\ccomem-setup.exe" plan start=windows""#
            )
        );
    }

    #[test]
    fn the_shell_sends_the_lines_into_a_file() {
        let line = command_line(
            Path::new(r"X:\System\cmd.exe"),
            Path::new(r"X:\Work\ccomem-setup.exe"),
            &["version"],
            Some(Path::new(r"X:\Work\said.txt")),
        );

        assert_eq!(
            line.as_deref(),
            Some(
                r#""X:\System\cmd.exe" /d /c ""X:\Work\ccomem-setup.exe" version > "X:\Work\said.txt"""#
            )
        );
    }

    #[test]
    fn a_path_a_shell_misreads_is_refused() {
        for path in [
            "",
            "X:\\Work\\a\"b.exe",
            "X:\\Work\\%TEMP%\\a.exe",
            "X:\\Work\\a&b.exe",
            "X:\\Work\\a|b.exe",
            "X:\\Work\\a^b.exe",
            "X:\\Work\\a<b.exe",
            "X:\\Work\\a>b.exe",
            "X:\\Work\\a!b.exe",
            "X:\\Work\\a\nb.exe",
            "X:\\Work\\a\u{0}b.exe",
        ] {
            assert_eq!(plain_path(Path::new(path)), None, "{path:?}");
            let shell = Path::new(r"X:\System\cmd.exe");
            let good = Path::new(r"X:\Work\ccomem-setup.exe");
            assert_eq!(command_line(Path::new(path), good, &[], None), None);
            assert_eq!(command_line(shell, Path::new(path), &[], None), None);
            assert_eq!(command_line(shell, good, &[], Some(Path::new(path))), None);
        }
        assert!(plain_path(Path::new(r"X:\Work Folder (2)\a-b_c.exe")).is_some());
    }

    #[test]
    fn a_word_that_is_not_plain_is_refused() {
        for word in [
            "", " ", "a b", "A", "version&", "a\"b", "%a%", "a>b", "a|b", "a^b", "a.b", "a/b",
            "a\\b", "\u{e9}",
        ] {
            assert_eq!(plain_word(word), None, "{word:?}");
            assert_eq!(
                command_line(
                    Path::new(r"X:\System\cmd.exe"),
                    Path::new(r"X:\Work\ccomem-setup.exe"),
                    &["version", word],
                    None
                ),
                None,
                "{word:?}"
            );
        }
        for word in [
            "version",
            "start=windows",
            "--no-service",
            "service=auto",
            "7",
        ] {
            assert_eq!(plain_word(word), Some(word));
        }
    }
}
