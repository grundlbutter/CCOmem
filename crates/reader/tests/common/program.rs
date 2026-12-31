//! The built program, started as a person or another program would start it. Whoever takes this
//! in has `game` beside it.

#![allow(dead_code)]

use super::game::driver::CREATE_NO_WINDOW;
use super::game::Folder;
use ccomem_win_read::is_elevated;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdout, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

pub fn program() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ccomem-reader"));
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    command
}

/// A running reader. Dropping it ends the program, also when a test fails.
pub struct Running {
    pub child: Child,
    pub out: BufReader<ChildStdout>,
    log: Arc<Mutex<String>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Running {
    pub fn start(pid: u32, folder: &Folder, more: &[&str]) -> Running {
        let mut child = program()
            .args(["console", "--stand-in", &pid.to_string(), "--data"])
            .arg(&folder.0)
            .args(more)
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let errors = BufReader::new(child.stderr.take().unwrap());
        let log = Arc::new(Mutex::default());
        let to: Arc<Mutex<String>> = Arc::clone(&log);
        // It ends when the program does.
        spawn(move || {
            for line in errors.lines().map_while(Result::ok) {
                to.lock().unwrap().push_str(&format!("{line}\n"));
            }
        });
        Running { child, out, log }
    }

    /// What it has written into its log so far.
    pub fn log(&self) -> String {
        self.log.lock().unwrap().clone()
    }

    /// The name in the next line of its output, which must start with these words.
    pub fn name(&mut self, words: &str) -> String {
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let name = line.trim_end().strip_prefix(words);
        name.unwrap_or_else(|| panic!("it printed {line:?}"))
            .to_string()
    }

    /// Closes its standard input. Gives back its exit status and how long it took to end.
    pub fn close(&mut self) -> (Option<i32>, Duration) {
        let started = Instant::now();
        drop(self.child.stdin.take());
        while started.elapsed() < Duration::from_secs(10) {
            if let Some(status) = self.child.try_wait().unwrap() {
                return (status.code(), started.elapsed());
            }
            sleep(Duration::from_millis(10));
        }
        panic!("it did not end");
    }
}

/// Runs the program with nothing on its standard input until it ends by itself.
pub fn run(arguments: &[&str]) -> (Option<i32>, String) {
    let mut command = program();
    let Output {
        status,
        stdout,
        stderr,
    } = command
        .stdin(Stdio::null())
        .args(arguments)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(stderr).unwrap(), "");
    (status.code(), String::from_utf8(stdout).unwrap())
}

/// A test program with administrator rights cannot start the way for tests: the program
/// refuses it. Then that is what is tested, and this says that there is no more to do.
pub fn refused_as_administrator() -> bool {
    if !is_elevated().unwrap() {
        return false;
    }
    let (status, said) = run(&["console", "--stand-in", "1", "--data", "."]);
    assert_eq!(status, Some(1));
    assert!(said.contains("administrator rights"), "{said}");
    true
}
