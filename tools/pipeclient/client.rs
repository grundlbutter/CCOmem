//! The test's side of a pipe: a caller.
//!
//! It opens a pipe with the rights and the impersonation level that `docs/LOCAL-API.md`,
//! section 1, names, and speaks the framing of section 2. It does not check who is at the
//! other end, as a real client must: the test made the pipe itself. It is test code: a test
//! file takes it in with `#[path]`.

// Each test file uses a part of this.
#![allow(dead_code)]

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, RawHandle};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The rights a client opens a pipe with, as the document writes them: "synchronize", and
/// the rights to read data, to write data and to read attributes.
pub const RIGHTS: u32 = 0x0010_0000 | 0x0001 | 0x0002 | 0x0080;

/// "Generic read": Windows' short word for every right that reading takes.
pub const GENERIC_READ: u32 = 0x8000_0000;

/// "Generic write": Windows' short word for every right that writing takes. One of them is
/// the right to make an instance of the pipe.
pub const GENERIC_WRITE: u32 = 0x4000_0000;

/// The right to read the security descriptor.
pub const READ_CONTROL: u32 = 0x0002_0000;

/// Identification level: the other end can learn who the caller is and nothing more.
/// (`SECURITY_IDENTIFICATION`. The standard library adds `SECURITY_SQOS_PRESENT`.)
pub const IDENTIFICATION: u32 = 0x0001_0000;

/// Anonymous level: the other end cannot learn who the caller is. (`SECURITY_ANONYMOUS`)
pub const ANONYMOUS: u32 = 0;

/// Added to a level: who the caller is, is looked up anew at each write, and not once when
/// the pipe is opened. (`SECURITY_CONTEXT_TRACKING`)
pub const CONTEXT_TRACKING: u32 = 0x0004_0000;

/// Windows' error code for "all instances of the pipe are busy".
pub const ALL_BUSY: i32 = 231;

/// The most bytes an answer may have, its kind byte counted.
const MAX_ANSWER: usize = 8 * 1024 * 1024;

/// A name for a pipe that no other test uses, in this run or in one that runs beside it:
/// the id of this test program and a counter are in it.
pub fn unique_name() -> String {
    static MADE: AtomicU32 = AtomicU32::new(0);
    let number = MADE.fetch_add(1, Ordering::Relaxed);
    format!("ccomem-test-{}-{number}", std::process::id())
}

/// One open connection to a pipe, seen from the caller's side. Dropping it closes it.
#[derive(Debug)]
pub struct Client(File);

impl Client {
    /// Opens the pipe exactly as the document says.
    pub fn open(name: &str) -> Client {
        Client::open_with(name, RIGHTS, Some(IDENTIFICATION)).expect("open the pipe")
    }

    /// Opens the pipe with the rights given. `level` is the impersonation level asked for;
    /// with `None`, none is asked for, as a program does that never thought about it.
    ///
    /// Between two callers there is a moment in which no instance of the pipe waits for
    /// one. Windows then answers "all instances are busy", and this tries again for a while,
    /// as a caller should.
    pub fn open_with(name: &str, rights: u32, level: Option<u32>) -> io::Result<Client> {
        let give_up = Instant::now() + Duration::from_secs(5);
        loop {
            match Client::open_once(name, rights, level) {
                Err(error)
                    if error.raw_os_error() == Some(ALL_BUSY) && Instant::now() < give_up =>
                {
                    sleep(Duration::from_millis(1));
                }
                opened => return opened,
            }
        }
    }

    /// Opens the pipe, or says at once why Windows did not.
    pub fn open_once(name: &str, rights: u32, level: Option<u32>) -> io::Result<Client> {
        let mut options = OpenOptions::new();
        options.access_mode(rights);
        if let Some(level) = level {
            options.security_qos_flags(level);
        }
        options.open(format!(r"\\.\pipe\{name}")).map(Client)
    }

    /// Sends one request: its length, then its bytes.
    pub fn send(&mut self, request: &[u8]) {
        let length = u32::try_from(request.len()).expect("a request's length");
        self.send_raw(&length.to_le_bytes());
        self.send_raw(request);
    }

    /// Sends bytes as they are, with no length before them.
    pub fn send_raw(&mut self, bytes: &[u8]) {
        self.try_send_raw(bytes).expect("write to the pipe");
    }

    /// Sends bytes as they are, and says whether Windows took them.
    pub fn try_send_raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }

    /// Reads one answer: its kind byte, and what follows it. An error when the other end
    /// has closed the connection.
    pub fn receive(&mut self) -> io::Result<(u8, Vec<u8>)> {
        let mut length = [0; 4];
        self.0.read_exact(&mut length)?;
        let length = u32::from_le_bytes(length) as usize;
        if length == 0 || length > MAX_ANSWER {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                format!("an answer of {length} bytes"),
            ));
        }
        let mut answer = vec![0; length];
        self.0.read_exact(&mut answer)?;
        let rest = answer.split_off(1);
        Ok((answer[0], rest))
    }

    /// Sends one request and reads its answer.
    pub fn ask(&mut self, request: &str) -> (u8, Vec<u8>) {
        self.send(request.as_bytes());
        self.receive().expect("an answer")
    }

    /// Sends one request and reads its answer, which must be JSON. Gives back the text.
    pub fn ask_json(&mut self, request: &str) -> String {
        let (kind, text) = self.ask(request);
        assert_eq!(kind, b'J', "the answer to {request:?} is not JSON");
        String::from_utf8(text).expect("JSON is UTF-8")
    }

    /// Whether the other end has closed the connection: the next read finds no answer.
    pub fn is_closed(&mut self) -> bool {
        self.receive().is_err()
    }

    /// Waits until the other end has hung up, without reading: a caller that reads would
    /// take what the other end still tries to send. One byte is sent every few
    /// milliseconds until Windows refuses it. Says whether that happened within the time.
    pub fn hung_up_within(&mut self, time: Duration) -> bool {
        let give_up = Instant::now() + time;
        while Instant::now() < give_up {
            if self.try_send_raw(&[0]).is_err() {
                return true;
            }
            sleep(Duration::from_millis(5));
        }
        false
    }

    /// The handle of the client's end, for a Windows call of the test's own.
    pub fn handle(&self) -> RawHandle {
        self.0.as_raw_handle()
    }
}
