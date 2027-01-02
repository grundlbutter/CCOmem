//! The test's side of the stand-in game: start one, tell it what to do, and remove it again.
//!
//! A test file takes this in with `#[path]` and gives `StandIn::start` the stand-in that
//! Cargo built for its crate (see `main.rs`, next to this file).

// Each test file uses a part of this.
#![allow(dead_code)]

use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::sleep;
use std::time::Duration;

/// Tells Windows to open no console window for a program.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Two blocks can only touch when their size is a multiple of this.
pub const STEP: usize = 65536;

/// How many stand-ins this test program has started.
static STARTED: AtomicU32 = AtomicU32::new(0);

/// What `StandIn::protect` can make of a block.
#[derive(Debug, Clone, Copy)]
pub enum Protect {
    /// It cannot be read any more.
    None,
    /// It can be read and no longer written.
    Read,
}

/// A stand-in game that a test started. Dropping it ends the program and removes its files,
/// also when the test fails.
pub struct StandIn {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    path: PathBuf,
    // Last, so that the folder is removed after the program has ended.
    _folder: Folder,
}

impl StandIn {
    /// Copies the built stand-in into a new folder under the temporary folder, under the
    /// file name `name`, and starts it there.
    pub fn start(built: &Path, name: &str) -> StandIn {
        let folder = Folder::new();
        let path = folder.0.join(name);
        fs::copy(built, &path).expect("copy the stand-in");
        let mut child = Command::new(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("start the stand-in");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().expect("the stand-in's output"));
        let mut stand_in = StandIn {
            child,
            stdin,
            stdout,
            path,
            _folder: folder,
        };
        // It has started for certain once it has answered.
        stand_in.image();
        stand_in
    }

    /// The process id of the stand-in.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The file the stand-in was started from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A new block that can be read and written. Answers its address.
    pub fn alloc(&mut self, bytes: usize) -> u64 {
        self.address(&format!("alloc {bytes}"))
    }

    /// A new block that starts exactly `offset` bytes from the start of the stand-in's own
    /// program image. The offset is a multiple of 64 KiB.
    pub fn place(&mut self, offset: u64, bytes: usize) -> u64 {
        self.address(&format!("place {offset:x} {bytes}"))
    }

    /// Two new blocks of the same size, the second starting where the first ends.
    pub fn alloc_touching(&mut self, bytes: usize) -> (u64, u64) {
        assert_eq!(bytes % STEP, 0, "blocks that touch are multiples of 64 KiB");
        // The stand-in puts a block right after the one before it when that address is
        // free. Mostly it is; where not, the next pair is tried.
        for _ in 0..64 {
            let first = self.alloc(bytes);
            let second = self.alloc(bytes);
            if second == first + bytes as u64 {
                return (first, second);
            }
        }
        panic!("the stand-in found no place for two blocks that touch");
    }

    /// Puts bytes into blocks of the stand-in.
    pub fn write(&mut self, address: u64, bytes: &[u8]) {
        let mut line = format!("write {address:x} ");
        line.reserve(bytes.len() * 2);
        for byte in bytes {
            line.push(char::from_digit(u32::from(byte >> 4), 16).expect("a digit"));
            line.push(char::from_digit(u32::from(byte & 15), 16).expect("a digit"));
        }
        self.done(&line);
    }

    /// Makes the block that starts at `address` unreadable, or read-only.
    pub fn protect(&mut self, address: u64, protect: Protect) {
        let word = match protect {
            Protect::None => "none",
            Protect::Read => "read",
        };
        self.done(&format!("protect {address:x} {word}"));
    }

    /// From now on Windows refuses these rights to whoever opens the stand-in, unless they
    /// have the right to debug programs switched on.
    pub fn refuse(&mut self, rights: u32) {
        self.done(&format!("refuse {rights:x}"));
    }

    /// The address where the stand-in's own program image starts.
    pub fn image(&mut self) -> u64 {
        self.address("image")
    }

    /// Makes the header of that image, in memory, say this time stamp and this size of image.
    pub fn header(&mut self, stamp: u32, size: u32) {
        self.done(&format!("header {stamp:x} {size:x}"));
    }

    /// Sends one line and gives back the answer, without looking at it.
    pub fn ask(&mut self, line: &str) -> String {
        let stdin = self.stdin.as_mut().expect("the stand-in's input is open");
        writeln!(stdin, "{line}").expect("write to the stand-in");
        stdin.flush().expect("write to the stand-in");
        let mut answer = String::new();
        self.stdout
            .read_line(&mut answer)
            .expect("read from the stand-in");
        assert!(
            answer.ends_with('\n'),
            "the stand-in ended without an answer"
        );
        answer.trim_end().to_string()
    }

    /// Closes the stand-in's standard input, as happens when the test that started it ends.
    pub fn close_input(&mut self) {
        self.stdin = None;
    }

    /// Whether the stand-in has ended by itself within the time given.
    pub fn ended_within(&mut self, time: Duration) -> bool {
        for _ in 0..time.as_millis() / 10 {
            if self
                .child
                .try_wait()
                .expect("ask about the stand-in")
                .is_some()
            {
                return true;
            }
            sleep(Duration::from_millis(10));
        }
        false
    }

    /// Ends the stand-in now and waits until it is gone.
    pub fn kill(&mut self) {
        // It may have ended already; then there is nothing to end.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn address(&mut self, line: &str) -> u64 {
        let answer = self.ask(line);
        u64::from_str_radix(&answer, 16)
            .unwrap_or_else(|_| panic!("the stand-in answered {answer:?} to {line:?}"))
    }

    fn done(&mut self, line: &str) {
        let answer = self.ask(line);
        let shown = line.get(..60).unwrap_or(line);
        assert_eq!(answer, "ok", "the stand-in's answer to {shown:?}");
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        self.kill();
    }
}

/// A new, empty folder under the temporary folder, removed with all it holds when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        loop {
            let name = format!(
                "ccomem-fakegame-{}-{}",
                std::process::id(),
                STARTED.fetch_add(1, Ordering::Relaxed)
            );
            let folder = std::env::temp_dir().join(name);
            match fs::create_dir(&folder) {
                Ok(()) => return Folder(folder),
                // Left behind by a run that was cut off. It is not this run's to remove.
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("make a folder for the stand-in: {error}"),
            }
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Windows lets go of a program's file a moment after the program has ended.
        let mut removed = fs::remove_dir_all(&self.0);
        for _ in 0..500 {
            if removed.is_ok() {
                return;
            }
            sleep(Duration::from_millis(10));
            removed = fs::remove_dir_all(&self.0);
        }
        // A test that passed must not leave files behind. One that is failing already
        // keeps its own message.
        if !std::thread::panicking() {
            panic!("the stand-in's folder could not be removed: {removed:?}");
        }
    }
}
