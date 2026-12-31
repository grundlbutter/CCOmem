//! Asking a program on this PC over its named pipe: the client's side of
//! `docs/LOCAL-API.md`, sections 1 and 2.
//!
//! Anybody may make a pipe of any name. So before a byte is sent, [`connect`]
//! asks Windows whether it opened that pipe of this PC and who made it, and
//! lets go of it when that is not who it should be.

use crate::{last_error, Error};
use std::ffi::c_void;
use std::fmt;
#[cfg(any(test, feature = "stand-in"))]
use std::os::windows::ffi::OsStringExt;
#[cfg(any(test, feature = "stand-in"))]
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Wdk::Foundation::{NtQueryObject, OBJECT_INFORMATION_CLASS};
use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING,
    ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_NOT_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
    UNICODE_STRING, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::{
    CreateWellKnownSid, EqualSid, WinBuiltinAdministratorsSid, WinLocalSystemSid,
    OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_MAX_SID_SIZE,
    WELL_KNOWN_SID_TYPE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_READ_ATTRIBUTES, FILE_READ_DATA,
    FILE_WRITE_DATA, OPEN_EXISTING, READ_CONTROL, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    SYNCHRONIZE,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
#[cfg(any(test, feature = "stand-in"))]
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// The rights a pipe is opened with: 0x00120083. They are named one by one
/// because "generic write" would hold the right to make an instance of the
/// pipe, which only the reader has.
const RIGHTS: u32 =
    FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE | READ_CONTROL;

/// The most bytes of a request.
const REQUEST_MOST: usize = 4096;

/// The most bytes of an answer, its kind byte counted: 8 MiB.
const ANSWER_MOST: usize = 8 * 1024 * 1024;

/// How long one request may take, with its answer.
const TIME: Duration = Duration::from_secs(5);

/// How many times a busy pipe is tried, and the pause between two tries.
const BUSY_TRIES: u32 = 20;
const BUSY_PAUSE: Duration = Duration::from_millis(50);

/// Who must be at the other end of a pipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trust {
    /// A program with administrator rights, or a part of Windows: the pipe
    /// belongs to the group Administrators or to LocalSystem. Windows lets
    /// nobody without those rights make such a pipe.
    Administrators,
    /// The program in this file, given by its full path. It is for tests and
    /// for development builds, where the pipe belongs to a plain account. A
    /// released program does not have it.
    #[cfg(any(test, feature = "stand-in"))]
    Program(PathBuf),
}

/// Why a pipe gave no answer. Fixed words and whole numbers only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipeError {
    /// There is no such pipe: the program that makes it does not run.
    Away,
    /// Every place at the pipe is taken.
    Busy,
    /// Somebody else made the pipe. Nothing was sent to them.
    Stranger,
    /// The request is no plain text of 1 to 4096 characters, or the pipe's
    /// name is not a plain one. Nothing was sent.
    Request,
    /// The answer did not come in time.
    Slow,
    /// The other end closed the pipe, or an earlier request on it failed.
    Closed,
    /// The answer has a length that no answer may have.
    Length,
    /// Windows refused a call.
    Windows(Error),
}

impl fmt::Display for PipeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PipeError::Away => "the reader does not run",
            PipeError::Busy => "too many programs ask the reader at once",
            PipeError::Stranger => "another program answered in the reader's place",
            PipeError::Request => "the request cannot be sent to the reader",
            PipeError::Slow => "the reader did not answer in time",
            PipeError::Closed => "the reader closed the connection",
            PipeError::Length => "the reader's answer has a length that no answer may have",
            PipeError::Windows(error) => return error.fmt(f),
        })
    }
}

impl std::error::Error for PipeError {}

impl From<Error> for PipeError {
    fn from(error: Error) -> PipeError {
        PipeError::Windows(error)
    }
}

/// One answer: its kind byte and what follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipeAnswer {
    pub kind: u8,
    pub bytes: Vec<u8>,
}

/// A handle that Windows gave. Dropping it closes it.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a call that succeeded, and it is closed only here.
        let _nothing_to_do_if_it_fails = unsafe { CloseHandle(self.0) };
    }
}

/// An open pipe whose other end was checked.
pub struct Pipe {
    handle: Handle,
    /// What Windows signals when a read or a write is over.
    over: Handle,
    time: Duration,
    /// Whether a request failed. What the pipe holds after that could be the
    /// answer to the wrong request.
    broken: bool,
}

/// Opens the pipe of this name on this PC, and checks who made it. `name` is
/// the plain name, without what Windows wants in front of it.
pub fn connect(name: &str, trust: &Trust) -> Result<Pipe, PipeError> {
    let mut tries = 1;
    let handle = loop {
        match open(name, RIGHTS) {
            Err(PipeError::Busy) if tries < BUSY_TRIES => {
                tries += 1;
                std::thread::sleep(BUSY_PAUSE);
            }
            other => break other?,
        }
    };
    if !is_pipe_here(&handle, name)? {
        return Err(PipeError::Stranger);
    }
    let trusted = match trust {
        Trust::Administrators => belongs_to_administrators(&handle)?,
        #[cfg(any(test, feature = "stand-in"))]
        Trust::Program(path) => is_program(&handle, path)?,
    };
    if !trusted {
        return Err(PipeError::Stranger);
    }
    // SAFETY: the call takes no pointer that is not null, and makes an event that only this process knows.
    let over = unsafe { CreateEventW(null(), 1, 0, null()) };
    if over.is_null() {
        return Err(last_error("CreateEventW").into());
    }
    Ok(Pipe {
        handle,
        over: Handle(over),
        time: TIME,
        broken: false,
    })
}

/// Opens a pipe with exactly these rights. The other end may learn who this
/// program runs as, and cannot act in its name.
fn open(name: &str, rights: u32) -> Result<Handle, PipeError> {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
    // Nothing else can reach another PC or a file.
    if name.is_empty() || name.len() > 200 || !name.bytes().all(plain) {
        return Err(PipeError::Request);
    }
    let path: Vec<u16> = format!(r"\\.\pipe\{name}")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let flags = SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION | FILE_FLAG_OVERLAPPED;
    // SAFETY: `path` ends with a zero, and the pointers that are null may be null.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            rights,
            0,
            null(),
            OPEN_EXISTING,
            flags,
            null_mut(),
        )
    };
    if handle != INVALID_HANDLE_VALUE {
        return Ok(Handle(handle));
    }
    Err(match last_error("CreateFileW") {
        Error::Windows { code, .. } if code == ERROR_FILE_NOT_FOUND => PipeError::Away,
        Error::Windows { code, .. } if code == ERROR_PIPE_BUSY => PipeError::Busy,
        other => other.into(),
    })
}

/// The class of `NtQueryObject` that gives an object's name.
const OBJECT_NAME: OBJECT_INFORMATION_CLASS = 1;

/// The process at the other end of a pipe. `None` when this is no pipe, or
/// Windows names no process.
fn server_of(pipe: &Handle) -> Option<u32> {
    let mut id = 0;
    // SAFETY: the handle is open, and `id` is a place for one number.
    let told = unsafe { GetNamedPipeServerProcessId(pipe.0, &mut id) };
    (told != 0 && id != 0).then_some(id)
}

/// Whether what was opened is the pipe of this name on this PC. A program can
/// change, for the sign-in session it runs in, what the start of a pipe's path
/// leads to. The object's own name in the kernel does not change with that.
fn is_pipe_here(opened: &Handle, name: &str) -> Result<bool, Error> {
    if server_of(opened).is_none() {
        return Ok(false);
    }
    // Room for the longest name of a pipe, with what stands before it, aligned as Windows wants it.
    let mut room = [0u64; 512];
    let mut length = 0;
    // SAFETY: the handle is open, and `room` is writable for the size given.
    let status = unsafe {
        NtQueryObject(
            opened.0,
            OBJECT_NAME,
            room.as_mut_ptr().cast(),
            size_of_val(&room) as u32,
            &mut length,
        )
    };
    if status < 0 {
        return Err(Error::Windows {
            call: "NtQueryObject",
            code: status as u32,
        });
    }
    // SAFETY: the call succeeded, so `room` begins with a `UNICODE_STRING`, for which it is large and aligned enough.
    let told = unsafe { &*room.as_ptr().cast::<UNICODE_STRING>() };
    if told.Buffer.is_null() {
        return Ok(false);
    }
    // SAFETY: the text lies in `room`, which is still there, and has `Length` bytes.
    let text = unsafe { std::slice::from_raw_parts(told.Buffer, usize::from(told.Length) / 2) };
    let wanted = format!(r"\Device\NamedPipe\{name}");
    Ok(String::from_utf16_lossy(text).eq_ignore_ascii_case(&wanted))
}

/// Memory that Windows allocated for the caller. Dropping this frees it.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the pointer is what the call allocated or null, and it is freed only here.
        let _nothing_to_do_if_it_fails = unsafe { LocalFree(self.0) };
    }
}

/// Whether the pipe belongs to the group Administrators or to LocalSystem.
fn belongs_to_administrators(pipe: &Handle) -> Result<bool, Error> {
    let mut owner: PSID = null_mut();
    let mut descriptor = Descriptor(null_mut());
    // SAFETY: the pipe is open with the right to read its descriptor, and the two pointers are places for what the call writes.
    let status = unsafe {
        GetSecurityInfo(
            pipe.0,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor.0,
        )
    };
    if status != 0 {
        return Err(Error::Windows {
            call: "GetSecurityInfo",
            code: status,
        });
    }
    if owner.is_null() {
        return Ok(false);
    }
    for kind in [WinLocalSystemSid, WinBuiltinAdministratorsSid] {
        let known = well_known(kind)?;
        // SAFETY: `owner` points into the descriptor, which is still held, and `known` holds a whole identifier.
        if unsafe { EqualSid(owner, known.as_ptr() as PSID) } != 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The space of one security identifier, aligned as Windows wants it.
type Sid = [u32; SECURITY_MAX_SID_SIZE as usize / 4];

/// An identifier that is the same on every Windows, made by Windows itself.
fn well_known(kind: WELL_KNOWN_SID_TYPE) -> Result<Sid, Error> {
    let mut sid: Sid = [0; SECURITY_MAX_SID_SIZE as usize / 4];
    let mut length = SECURITY_MAX_SID_SIZE;
    // SAFETY: `sid` is writable for `length` bytes, the most any identifier has.
    let made = unsafe {
        CreateWellKnownSid(
            kind,
            null_mut(),
            sid.as_mut_ptr() as *mut c_void,
            &mut length,
        )
    };
    if made == 0 {
        return Err(last_error("CreateWellKnownSid"));
    }
    Ok(sid)
}

/// Whether the program that made the pipe is the one in this file.
#[cfg(any(test, feature = "stand-in"))]
fn is_program(pipe: &Handle, path: &Path) -> Result<bool, Error> {
    let Some(id) = server_of(pipe) else {
        return Ok(false);
    };
    // SAFETY: the call takes plain numbers only.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };
    if process.is_null() {
        return Err(last_error("OpenProcess"));
    }
    let process = Handle(process);
    let mut name = vec![0u16; 32768];
    let mut length = name.len() as u32;
    // SAFETY: the process is open, and `name` is writable for the `length` units given.
    let told = unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            name.as_mut_ptr(),
            &mut length,
        )
    };
    if told == 0 {
        return Err(last_error("QueryFullProcessImageNameW"));
    }
    name.truncate(length as usize);
    let name = std::ffi::OsString::from_wide(&name);
    // Windows writes the path in one form: with backslashes, and nothing to be left out.
    let wanted = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let (Some(name), Some(wanted)) = (name.to_str(), wanted.to_str()) else {
        return Ok(false);
    };
    Ok(path.is_absolute() && name.to_lowercase() == wanted.to_lowercase())
}

impl Pipe {
    /// Sends one request and waits for its answer, five seconds at most.
    /// After a failure the pipe is of no more use, and says so.
    pub fn ask(&mut self, request: &str) -> Result<PipeAnswer, PipeError> {
        if self.broken {
            return Err(PipeError::Closed);
        }
        let plain = request.bytes().all(|byte| (b' '..=b'~').contains(&byte));
        if !plain || !(1..=REQUEST_MOST).contains(&request.len()) {
            return Err(PipeError::Request);
        }
        let answer = self.ask_once(request);
        self.broken = answer.is_err();
        answer
    }

    fn ask_once(&self, request: &str) -> Result<PipeAnswer, PipeError> {
        let until = Instant::now() + self.time;
        let mut message = (request.len() as u32).to_le_bytes().to_vec();
        message.extend_from_slice(request.as_bytes());
        let mut written = 0;
        while let Some(rest) = message.get(written..).filter(|rest| !rest.is_empty()) {
            written += self.write(rest, until)?;
        }
        let mut length = [0u8; 4];
        self.fill(&mut length, until)?;
        let length = u32::from_le_bytes(length) as usize;
        if !(1..=ANSWER_MOST).contains(&length) {
            return Err(PipeError::Length);
        }
        let mut kind = [0u8; 1];
        self.fill(&mut kind, until)?;
        // The room grows with what really comes, not with what the length claims.
        let (mut bytes, mut piece) = (Vec::new(), vec![0u8; 64 * 1024]);
        while bytes.len() < length - 1 {
            let most = piece.len().min(length - 1 - bytes.len());
            let count = self.read(&mut piece[..most], until)?;
            bytes.extend_from_slice(&piece[..count]);
        }
        Ok(PipeAnswer {
            kind: kind[0],
            bytes,
        })
    }

    /// Reads until all of `into` is filled.
    fn fill(&self, into: &mut [u8], until: Instant) -> Result<(), PipeError> {
        let mut done = 0;
        while done < into.len() {
            done += self.read(&mut into[done..], until)?;
        }
        Ok(())
    }

    /// Reads what is there, at most as much as fits into `into`.
    fn read(&self, into: &mut [u8], until: Instant) -> Result<usize, PipeError> {
        let length = into.len().min(u32::MAX as usize) as u32;
        let to = into.as_mut_ptr();
        self.wait_for("ReadFile", until, |state| {
            // SAFETY: the pipe is open, `to` is writable for `length` bytes, and `wait_for` returns only when Windows is done with both pointers.
            unsafe { ReadFile(self.handle.0, to, length, null_mut(), state) }
        })
    }

    /// Writes the start of `from`, and gives how much of it was taken.
    fn write(&self, from: &[u8], until: Instant) -> Result<usize, PipeError> {
        let length = from.len().min(u32::MAX as usize) as u32;
        let from = from.as_ptr();
        self.wait_for("WriteFile", until, |state| {
            // SAFETY: the pipe is open, `from` is readable for `length` bytes, and `wait_for` returns only when Windows is done with both pointers.
            unsafe { WriteFile(self.handle.0, from, length, null_mut(), state) }
        })
    }

    /// Starts a read or a write and waits until it is over, or until the time
    /// is up and it was called off. Gives the number of bytes.
    fn wait_for(
        &self,
        call: &'static str,
        until: Instant,
        start: impl FnOnce(*mut OVERLAPPED) -> i32,
    ) -> Result<usize, PipeError> {
        let mut state = OVERLAPPED {
            hEvent: self.over.0,
            ..Default::default()
        };
        if start(&mut state) == 0 {
            match last_error(call) {
                Error::Windows { code, .. } if code == ERROR_IO_PENDING => {}
                error => return Err(ended(error)),
            }
        }
        let left = until.saturating_duration_since(Instant::now());
        let left = left.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        // SAFETY: the event is open as long as the pipe is.
        let waited = unsafe { WaitForSingleObject(self.over.0, left) };
        let error = last_error("WaitForSingleObject");
        if waited != WAIT_OBJECT_0 {
            // SAFETY: the pipe is open, and `state` is the one the call was started with.
            let _it_may_be_over_by_now = unsafe { CancelIoEx(self.handle.0, &state) };
        }
        let mut count = 0;
        // SAFETY: the pipe is open and `state` is the one the call was started with. The call waits, so nothing uses `state` or the buffer after it.
        let done = unsafe { GetOverlappedResult(self.handle.0, &state, &mut count, 1) };
        match (waited, done) {
            (WAIT_OBJECT_0, 0) => Err(ended(last_error(call))),
            (WAIT_OBJECT_0, _) => Ok(count as usize),
            (WAIT_TIMEOUT, _) => Err(PipeError::Slow),
            _ => Err(error.into()),
        }
    }
}

/// The error of a read or a write, where some numbers only say that the
/// other end is gone.
fn ended(error: Error) -> PipeError {
    match error {
        Error::Windows { code, .. }
            if [ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_NOT_CONNECTED].contains(&code) =>
        {
            PipeError::Closed
        }
        other => other.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver};
    use std::thread::JoinHandle;
    use windows_sys::Win32::Security::{
        GetTokenInformation, InitializeSecurityDescriptor, SetSecurityDescriptorOwner, TokenUser,
        SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // SAFETY: a handle belongs to the whole process, and any thread of it may use it.
    unsafe impl Send for Handle {}

    /// The account that this test runs as, as Windows' `TOKEN_USER`.
    fn who_i_am() -> Vec<u64> {
        let mut token = null_mut();
        // SAFETY: the process is this one, and `token` is a place for one handle.
        let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
        assert_ne!(opened, 0);
        let token = Handle(token);
        let mut user = vec![0u64; 64];
        let mut length = 0;
        // SAFETY: the token is open, and `user` is writable for the length given.
        let told = unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                user.as_mut_ptr() as *mut c_void,
                512,
                &mut length,
            )
        };
        assert_ne!(told, 0);
        user
    }

    /// Makes a pipe with one place. It belongs to the plain account of the
    /// person, also where the tests run with administrator rights.
    fn make(name: &str) -> Handle {
        let user = who_i_am();
        let mut descriptor = SECURITY_DESCRIPTOR::default();
        let its_place = &mut descriptor as *mut SECURITY_DESCRIPTOR as PSECURITY_DESCRIPTOR;
        // SAFETY: `user` holds a `TOKEN_USER` whose identifier lies in the same memory.
        let owner = unsafe { (*(user.as_ptr() as *const TOKEN_USER)).User.Sid };
        // SAFETY: the descriptor is writable, and the owner's identifier lives until this function ends.
        unsafe {
            assert_ne!(InitializeSecurityDescriptor(its_place, 1), 0);
            assert_ne!(SetSecurityDescriptorOwner(its_place, owner, 0), 0);
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: its_place,
            bInheritHandle: 0,
        };
        let path: Vec<u16> = format!(r"\\.\pipe\{name}")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        // SAFETY: `path` ends with a zero, and the attributes and what they point to live until the call is over.
        let handle = unsafe {
            CreateNamedPipeW(
                path.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                0,
                1,
                65536,
                65536,
                0,
                &attributes,
            )
        };
        assert_ne!(handle, INVALID_HANDLE_VALUE);
        Handle(handle)
    }

    /// Reads until `count` bytes came or the client left.
    fn read_exactly(pipe: &Handle, count: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; count];
        let mut done = 0;
        while done < count {
            let mut more = 0;
            let (to, room) = (bytes[done..].as_mut_ptr(), (count - done) as u32);
            // SAFETY: the pipe is open, and `to` is writable for `room` bytes.
            if unsafe { ReadFile(pipe.0, to, room, &mut more, null_mut()) } == 0 || more == 0 {
                break;
            }
            done += more as usize;
        }
        bytes.truncate(done);
        bytes
    }

    /// A pipe server with one thread. For each request it writes the next of
    /// the replies it was given; when it has none left it leaves, or stays
    /// silent until the client leaves.
    struct Server {
        name: String,
        heard: Receiver<Vec<u8>>,
        thread: Option<JoinHandle<()>>,
    }

    impl Server {
        fn start(replies: Vec<Vec<u8>>, stays: bool) -> Server {
            let random: String = crate::random(8)
                .unwrap()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            let name = format!("ccomem-test-{random}");
            let pipe = make(&name);
            let (tell, heard) = channel();
            let thread = std::thread::spawn(move || {
                // SAFETY: the pipe is open and was made for calls that wait.
                let _a_client_may_be_there = unsafe { ConnectNamedPipe(pipe.0, null_mut()) };
                for reply in replies {
                    let length = read_exactly(&pipe, 4);
                    let Ok(four) = <[u8; 4]>::try_from(length) else {
                        return;
                    };
                    let request = read_exactly(&pipe, u32::from_le_bytes(four) as usize);
                    let _the_test_may_be_over = tell.send(request);
                    for piece in reply.chunks(50_000) {
                        let mut count = 0;
                        // SAFETY: the pipe is open, and `piece` is readable for its length.
                        let _the_client_may_be_gone = unsafe {
                            WriteFile(
                                pipe.0,
                                piece.as_ptr(),
                                piece.len() as u32,
                                &mut count,
                                null_mut(),
                            )
                        };
                    }
                }
                // Whatever still comes is noted; the read ends when the client leaves.
                let more = if stays {
                    read_exactly(&pipe, 100)
                } else {
                    Vec::new()
                };
                if !more.is_empty() {
                    let _the_test_may_be_over = tell.send(more);
                }
            });
            Server {
                name,
                heard,
                thread: Some(thread),
            }
        }

        fn connect(&self) -> Result<Pipe, PipeError> {
            connect(&self.name, &me())
        }

        /// Everything the server heard. Every client must have left.
        fn heard(mut self) -> Vec<Vec<u8>> {
            self.end();
            self.heard.try_iter().collect()
        }

        fn end(&mut self) {
            // A server that still waits for a client gets one that leaves at once.
            drop(open(&self.name, FILE_READ_DATA));
            if let Some(thread) = self.thread.take() {
                thread.join().unwrap();
            }
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            if self.thread.is_some() && !std::thread::panicking() {
                self.end();
            }
        }
    }

    /// The trust in this test's own program, which is also the server.
    fn me() -> Trust {
        Trust::Program(std::env::current_exe().unwrap())
    }

    fn reply(kind: u8, bytes: &[u8]) -> Vec<u8> {
        let mut reply = (bytes.len() as u32 + 1).to_le_bytes().to_vec();
        reply.push(kind);
        reply.extend_from_slice(bytes);
        reply
    }

    fn answer(kind: u8, bytes: &[u8]) -> Result<PipeAnswer, PipeError> {
        let bytes = bytes.to_vec();
        Ok(PipeAnswer { kind, bytes })
    }

    #[test]
    fn the_rights_are_the_documented_ones() {
        assert_eq!(RIGHTS, 0x0012_0083);
    }

    #[test]
    fn requests_and_answers_are_framed() {
        let long: Vec<u8> = (0..300_000u32).map(|n| n as u8).collect();
        let replies = vec![reply(b'J', b"{}"), reply(b'B', &long), reply(b'J', b"")];
        let server = Server::start(replies, true);
        let mut pipe = server.connect().unwrap();
        assert_eq!(pipe.ask("info"), answer(b'J', b"{}"));
        assert_eq!(pipe.ask("skip 7"), answer(b'B', &long));
        assert_eq!(pipe.ask(&"x".repeat(4096)), answer(b'J', b""));
        drop(pipe);
        let expected = [b"info".to_vec(), b"skip 7".to_vec(), vec![b'x'; 4096]];
        assert_eq!(server.heard(), expected);
    }

    #[test]
    fn an_unfit_request_is_not_sent() {
        let server = Server::start(vec![reply(b'J', b"{}")], true);
        let mut pipe = server.connect().unwrap();
        for request in ["", "a\nb", "\u{e9}", "a\0", &"x".repeat(4097)] {
            assert_eq!(pipe.ask(request), Err(PipeError::Request));
        }
        // The pipe is as good as before.
        assert_eq!(pipe.ask("info"), answer(b'J', b"{}"));
        drop(pipe);
        assert_eq!(server.heard(), [b"info"]);
    }

    #[test]
    fn a_length_out_of_bounds_is_refused() {
        for length in [0, 8 * 1024 * 1024 + 1, u32::MAX] {
            let server = Server::start(vec![length.to_le_bytes().to_vec()], true);
            let mut pipe = server.connect().unwrap();
            assert_eq!(pipe.ask("book"), Err(PipeError::Length));
            // What follows could be anything, so the pipe is done.
            assert_eq!(pipe.ask("info"), Err(PipeError::Closed));
        }
    }

    #[test]
    fn an_answer_that_breaks_off_is_an_error() {
        let whole = reply(b'J', b"{\"ok\": true}");
        for length in [0, 3, 4, 5, whole.len() - 1] {
            let server = Server::start(vec![whole[..length].to_vec()], false);
            let mut pipe = server.connect().unwrap();
            assert_eq!(pipe.ask("info"), Err(PipeError::Closed));
        }
    }

    #[test]
    fn a_silent_server_is_not_waited_for() {
        let server = Server::start(vec![reply(b'J', b"{}")[..3].to_vec()], true);
        let mut pipe = server.connect().unwrap();
        assert_eq!(pipe.time, Duration::from_secs(5));
        pipe.time = Duration::from_millis(100);
        let started = Instant::now();
        assert_eq!(pipe.ask("info"), Err(PipeError::Slow));
        // It was waited for. Windows measures a wait with a clock that is up to 16 ms coarse, so
        // the wait can seem a little shorter than it was asked to be.
        assert!(started.elapsed() >= Duration::from_millis(80));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(pipe.ask("info"), Err(PipeError::Closed));
    }

    #[test]
    fn a_pipe_that_is_not_there_is_away() {
        let error = connect("ccomem-test-none", &me()).err();
        assert_eq!(error, Some(PipeError::Away));
        for name in ["", r"a\b", "a/b", r"..\x", "a b", "\u{e9}"] {
            let error = connect(name, &me()).err();
            assert_eq!(error, Some(PipeError::Request), "{name:?}");
        }
    }

    #[test]
    fn only_the_named_program_is_trusted() {
        let mine = std::env::current_exe().unwrap();
        let capitals = PathBuf::from(mine.to_str().unwrap().to_uppercase());
        let server = Server::start(vec![reply(b'J', b"{}")], true);
        let mut pipe = connect(&server.name, &Trust::Program(capitals)).unwrap();
        assert_eq!(pipe.ask("info"), answer(b'J', b"{}"));

        // The same file, written another way.
        let slashes = PathBuf::from(mine.to_str().unwrap().replace('\\', "/"));
        let server = Server::start(vec![reply(b'J', b"{}")], true);
        let mut pipe = connect(&server.name, &Trust::Program(slashes)).unwrap();
        assert_eq!(pipe.ask("info"), answer(b'J', b"{}"));

        let name_only = PathBuf::from(mine.file_name().unwrap());
        for other in [mine.with_file_name("other.exe"), name_only] {
            let server = Server::start(Vec::new(), true);
            let error = connect(&server.name, &Trust::Program(other)).err();
            assert_eq!(error, Some(PipeError::Stranger));
            assert_eq!(server.heard(), [[0u8; 0]; 0]);
        }
    }

    #[test]
    fn a_plain_accounts_pipe_is_a_stranger() {
        let server = Server::start(Vec::new(), true);
        let error = connect(&server.name, &Trust::Administrators).err();
        assert_eq!(error, Some(PipeError::Stranger));
        // Not one byte was sent to it.
        assert_eq!(server.heard(), [[0u8; 0]; 0]);
    }

    #[test]
    fn only_the_pipe_of_that_name_is_taken() {
        let server = Server::start(Vec::new(), true);
        let pipe = open(&server.name, RIGHTS).unwrap();
        assert_eq!(is_pipe_here(&pipe, &server.name), Ok(true));
        assert_eq!(is_pipe_here(&pipe, &server.name.to_uppercase()), Ok(true));
        let shorter = &server.name[..server.name.len() - 1];
        for other in ["ccomem-data", "", shorter, &format!("{}0", server.name)] {
            assert_eq!(is_pipe_here(&pipe, other), Ok(false), "{other}");
        }
    }

    #[test]
    fn a_file_is_no_pipe() {
        use std::os::windows::io::IntoRawHandle;
        // This test's own program: a plain file that is there and may be read.
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let file = Handle(file.into_raw_handle());
        for name in ["ccomem-data", ""] {
            assert_eq!(is_pipe_here(&file, name), Ok(false));
        }
    }

    #[test]
    fn a_pipe_of_windows_itself_is_trusted() {
        // The service manager's pipe. It is opened to read its descriptor, and nothing is sent.
        match open("ntsvcs", READ_CONTROL) {
            Ok(pipe) => assert_eq!(belongs_to_administrators(&pipe), Ok(true)),
            Err(error) => println!("not tested, it cannot be opened here: {error}"),
        }
    }
}
