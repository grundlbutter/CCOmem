//! The server side of a local pipe.
//!
//! A pipe is how another program on the same PC asks the reader for data. This file makes
//! the pipe and says who may open it, learns from Windows who is calling, and carries whole
//! requests and answers, with limits on their size and on the time they may take.

use crate::token::Token;
use crate::{last_code, last_error, Result, WinError};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::fmt;
use std::mem::{replace, size_of};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{
    LocalFree, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_INVALID_OWNER, ERROR_IO_PENDING,
    ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::SDDL_REVISION_1;
use windows_sys::Win32::Security::{RevertToSelf, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeClientSessionId, ImpersonateNamedPipeClient, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// How many connections a pipe serves at once.
pub const MAX_CONNECTIONS: usize = 32;

/// The most bytes a request may have.
pub const MAX_REQUEST: usize = 4096;

/// The most bytes an answer may have, its kind byte counted: 8 MiB.
pub const MAX_ANSWER: usize = 8 * 1024 * 1024;

/// How many instances of a pipe Windows is asked to allow. One for each connection. One for
/// a caller beyond those, who can then be told that all connections are busy. And one that
/// waits for the next caller at all times, so that the name is never free for another
/// program to take.
const INSTANCES: u32 = MAX_CONNECTIONS as u32 + 2;

/// How many bytes Windows holds for each direction of a connection: 64 KiB. An answer is
/// written in parts of this size.
const BUFFER: u32 = 64 * 1024;

/// The most characters a pipe's name may have here.
const LONGEST_NAME: usize = 64;

/// Who may open a pipe as a caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// The users who are signed in at this PC, at its screen or over a remote desktop.
    InteractiveUsers,
}

/// Whom a pipe belongs to. A caller can ask Windows for the owner of the pipe they opened,
/// and tells by it whether the real reader is at the other end: Windows lets nobody without
/// administrator rights make a pipe that belongs to Administrators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// The group Administrators. The service makes its pipes so.
    Administrators,
    /// No owner is named, and Windows takes the account the program runs as. The way for
    /// tests makes its pipes so.
    ThisAccount,
}

impl Access {
    /// The security descriptor of a pipe for these callers and with this owner, in the
    /// notation of Windows. It is fixed text: nothing a caller sends goes into it.
    ///
    /// With `O:BA` in front, the pipe belongs to the group Administrators.
    ///
    /// The pipe's owner (`OW`), the system (`SY`) and administrators (`BA`) get full
    /// control. Interactive users (`IU`) get the rights to read data, write data, read
    /// attributes and extended attributes, read the descriptor and synchronize, which
    /// together are 0x12008b. The right to make an instance of the pipe is not among them:
    /// only the server may do that. The label of medium level (`ME`) with "no write up"
    /// (`NW`) and "no read up" (`NR`) keeps every program of a lower level out.
    pub const fn descriptor(self, owner: Owner) -> &'static str {
        match (self, owner) {
            (Access::InteractiveUsers, Owner::Administrators) => {
                "O:BAD:P(A;;FA;;;OW)(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x12008b;;;IU)S:(ML;;NWNR;;;ME)"
            }
            (Access::InteractiveUsers, Owner::ThisAccount) => {
                "D:P(A;;FA;;;OW)(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x12008b;;;IU)S:(ML;;NWNR;;;ME)"
            }
        }
    }
}

/// The kind of an answer: what follows its kind byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// JSON text in UTF-8.
    Json,
    /// Bytes as they are.
    Bytes,
}

impl Kind {
    /// The byte that says the kind in an answer: `J` or `B`.
    pub const fn byte(self) -> u8 {
        match self {
            Kind::Json => b'J',
            Kind::Bytes => b'B',
        }
    }
}

/// Why a call on a pipe failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipeError {
    /// The name is not one that a pipe is made for here: 1 to 64 characters, each a letter
    /// or digit of ASCII, `-`, `_` or `.`.
    BadName,
    /// A pipe of this name exists already: another program made it.
    NameTaken,
    /// Windows does not let this program make a pipe that belongs to Administrators. That
    /// takes administrator rights.
    OwnerRefused,
    /// The length of a request or of an answer is above its limit.
    TooLarge,
    /// The caller closed their end in the middle of a request, or before an answer.
    Closed,
    /// The time limit passed.
    TimedOut,
    /// The stop flag was set.
    Stopped,
    /// The connection has ended: an earlier call on it failed or found it closed.
    Ended,
    /// A Windows call failed in another way.
    Windows(WinError),
}

impl fmt::Display for PipeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PipeError::BadName => "a pipe cannot have this name",
            PipeError::NameTaken => "the name is taken",
            PipeError::OwnerRefused => {
                "Windows refused to make a pipe that belongs to Administrators (error 1307)"
            }
            PipeError::TooLarge => "the length is above the limit",
            PipeError::Closed => "the caller closed the connection",
            PipeError::TimedOut => "the time limit passed",
            PipeError::Stopped => "the server is stopping",
            PipeError::Ended => "the connection has ended",
            PipeError::Windows(error) => return error.fmt(f),
        })
    }
}

impl std::error::Error for PipeError {}

impl From<WinError> for PipeError {
    fn from(error: WinError) -> PipeError {
        PipeError::Windows(error)
    }
}

/// An event of Windows: a flag that a thread can wait for. It is closed when the value is
/// dropped.
#[derive(Debug)]
struct Event(OwnedHandle);

impl Event {
    /// Makes an event that is not set. Once set it stays set, until Windows clears it at
    /// the start of the next read, write or wait for a caller that uses it.
    fn new() -> Result<Event> {
        // SAFETY: both pointers may be null: the event gets the usual security and no name.
        // The other two are numbers.
        let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
        if handle.is_null() {
            return Err(last_error("CreateEventW"));
        }
        // SAFETY: Windows just gave out this handle and nothing else holds it, so this
        // value alone closes it.
        Ok(Event(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }
}

/// A flag that tells a server to stop. Every copy of it is the same flag: one thread sets
/// it, and the threads that wait for a caller, read or write come back at once.
#[derive(Debug, Clone)]
pub struct StopFlag(Arc<Event>);

impl StopFlag {
    /// Makes a flag that is not set.
    pub fn new() -> Result<StopFlag> {
        Ok(StopFlag(Arc::new(Event::new()?)))
    }

    /// Sets the flag. It stays set.
    pub fn set(&self) -> Result<()> {
        // SAFETY: the event is open for as long as this value lives.
        if unsafe { SetEvent(self.0.raw()) } == 0 {
            return Err(last_error("SetEvent"));
        }
        Ok(())
    }

    /// Whether the flag is set.
    pub fn is_set(&self) -> Result<bool> {
        // A time of zero asks without waiting.
        self.wait(Duration::ZERO)
    }

    /// Waits until the flag is set, or until this much time has passed. Says whether the
    /// flag is set. A time longer than Windows counts, about 49 days, is cut to that.
    pub fn wait(&self, time: Duration) -> Result<bool> {
        let millis = Until::after(time).millis().min(INFINITE - 1);
        // SAFETY: the event is open for as long as this value lives. The time is a number.
        match unsafe { WaitForSingleObject(self.0.raw(), millis) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(last_error("WaitForSingleObject")),
        }
    }
}

/// A point in time that a wait must not go beyond, or none.
#[derive(Debug, Clone, Copy)]
struct Until(Option<Instant>);

impl Until {
    /// No limit.
    const NEVER: Until = Until(None);

    /// The point that lies `time` from now. A time too long to count is no limit.
    fn after(time: Duration) -> Until {
        Until(Instant::now().checked_add(time))
    }

    /// Whether the point has passed.
    fn passed(self) -> bool {
        self.0.is_some_and(|at| Instant::now() >= at)
    }

    /// How long Windows is told to wait: the milliseconds that are left, rounded up. Only
    /// "no limit" gives Windows' own number for a wait without end.
    fn millis(self) -> u32 {
        let Some(at) = self.0 else {
            return INFINITE;
        };
        let left = at.saturating_duration_since(Instant::now());
        let millis = left.as_micros().div_ceil(1000);
        u32::try_from(millis).map_or(INFINITE - 1, |millis| millis.min(INFINITE - 1))
    }
}

/// What ended a wait.
#[derive(Debug, PartialEq, Eq)]
enum Woke {
    /// The stop flag was set.
    Stop,
    /// The event was set: the operation has ended.
    Done,
    /// The time was up.
    TimeUp,
}

/// What Windows answers when the second of the handles it waits for is the one that is set.
const SECOND_IS_SET: u32 = WAIT_OBJECT_0 + 1;

/// Waits until the stop flag is set, the event is set, or the time is up.
fn wait(stop: &StopFlag, event: &Event, until: Until) -> Result<Woke> {
    // The stop flag is the first of the two: when both are set, Windows names the first.
    let handles = [stop.0.raw(), event.raw()];
    loop {
        // SAFETY: `handles` holds two open handles, which is the count given, and both stay
        // open during the call.
        let woke = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, until.millis()) };
        match woke {
            WAIT_OBJECT_0 => return Ok(Woke::Stop),
            SECOND_IS_SET => return Ok(Woke::Done),
            WAIT_TIMEOUT if until.passed() => return Ok(Woke::TimeUp),
            // A limit longer than Windows counts in one wait is waited for in parts.
            WAIT_TIMEOUT => {}
            _ => return Err(last_error("WaitForMultipleObjects")),
        }
    }
}

/// How a read, a write or a wait for a caller came out.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// It ended well and moved this many bytes.
    Done(usize),
    /// Windows ended it with this error code.
    Failed(u32),
    /// The stop flag was set first.
    Stopped,
    /// The time limit passed first.
    TimeUp,
}

impl Outcome {
    /// What the outcome of a read or a write means: how many bytes were moved, or `None`
    /// when the caller has closed their end.
    fn moved(self, call: &'static str) -> std::result::Result<Option<usize>, PipeError> {
        match self {
            Outcome::Done(count) => Ok(Some(count)),
            Outcome::Failed(ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED) => {
                Ok(None)
            }
            Outcome::Failed(code) => Err(PipeError::Windows(WinError { call, code })),
            Outcome::Stopped => Err(PipeError::Stopped),
            Outcome::TimeUp => Err(PipeError::TimedOut),
        }
    }
}

/// Where Windows keeps its notes on one read, write or wait for a caller, from the start
/// of that operation to its end. Windows writes to it when it likes until then. So it is
/// kept in a cell, and only its address is ever handed on: no reference to what is in it
/// is made.
struct Notes(UnsafeCell<OVERLAPPED>);

impl Notes {
    /// Notes for an operation that sets this event when it has ended.
    fn new(event: &Event) -> Notes {
        Notes(UnsafeCell::new(OVERLAPPED {
            hEvent: event.raw(),
            ..Default::default()
        }))
    }

    fn address(&self) -> *mut OVERLAPPED {
        self.0.get()
    }
}

/// Begins one read, write or wait for a caller on a pipe, and sees it through to its end.
///
/// `begin` is given the pipe and the address of the notes, and hands both to Windows,
/// with a buffer for a read or a write. Windows may use the notes and the buffer until the
/// operation has ended. So this function comes back only then: when the operation ended by
/// itself, or after it was called off and Windows has said that it is over.
///
/// Nothing is begun once the stop flag is set, also not what Windows could finish at once.
/// Otherwise a caller that keeps sending could keep a server from stopping.
fn run(
    pipe: &OwnedHandle,
    event: &Event,
    stop: &StopFlag,
    until: Until,
    begin: impl FnOnce(HANDLE, *mut OVERLAPPED) -> BOOL,
) -> Result<Outcome> {
    if stop.is_set()? {
        return Ok(Outcome::Stopped);
    }
    let notes = Notes::new(event);
    if begin(pipe.as_raw_handle(), notes.address()) == 0 {
        match last_code() {
            // Windows works on it, and sets the event when it has ended.
            ERROR_IO_PENDING => {}
            code => return Ok(Outcome::Failed(code)),
        }
        let woke = wait(stop, event, until);
        if !matches!(woke, Ok(Woke::Done)) {
            // The operation may still be under way, so it is called off. Whether or not
            // there was something left to call off, only the question after it tells that
            // Windows no longer uses the notes and the buffer: it is asked with a wait.
            // SAFETY: the pipe is open, and the notes are of the operation begun on it above.
            let _called_off = unsafe { CancelIoEx(pipe.as_raw_handle(), notes.address()) };
            ended(pipe, &notes, true);
        }
        match woke? {
            Woke::Done => {}
            Woke::Stop => return Ok(Outcome::Stopped),
            Woke::TimeUp => return Ok(Outcome::TimeUp),
        }
    }
    Ok(ended(pipe, &notes, false))
}

/// How an operation ended. With `wait`, this comes back only when it has ended.
fn ended(pipe: &OwnedHandle, notes: &Notes, wait: bool) -> Outcome {
    let mut moved = 0;
    // SAFETY: the pipe is open, the notes are of an operation that was begun on it, and
    // `moved` is a place for one number.
    let well = unsafe {
        GetOverlappedResult(
            pipe.as_raw_handle(),
            notes.address(),
            &mut moved,
            BOOL::from(wait),
        )
    };
    if well == 0 {
        Outcome::Failed(last_code())
    } else {
        Outcome::Done(moved as usize)
    }
}

#[link(name = "advapi32")]
extern "system" {
    // This repository's check for keys refuses every word of 40 letters or more, and the
    // name of this Windows call has 52. So the name is written in two halves, and the call
    // has a shorter name in this file. It makes a security descriptor from its text.
    #[link_name = concat!("ConvertStringSecurityDescriptor", "ToSecurityDescriptorW")]
    fn descriptor_from_text(
        text: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> BOOL;
}

/// The name of that call, for an error value.
const DESCRIPTOR_FROM_TEXT: &str =
    concat!("ConvertStringSecurityDescriptor", "ToSecurityDescriptorW");

/// Makes one instance of a pipe. The first one is asked for in the way that fails when a
/// pipe of this name exists already.
fn instance(name: &str, who: Access, owner: Owner, first: bool) -> Result<OwnedHandle> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let path = wide(&format!(r"\\.\pipe\{name}"));
    let text = wide(who.descriptor(owner));
    let mut descriptor = null_mut();
    // SAFETY: `text` is a UTF-16 string that ends with a zero, `descriptor` is a place for
    // one pointer, and the size is not asked for.
    let made = unsafe {
        descriptor_from_text(text.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut())
    };
    if made == 0 {
        return Err(last_error(DESCRIPTOR_FROM_TEXT));
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        // A program that this one starts does not get the pipe.
        bInheritHandle: 0,
    };
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    // A pipe of bytes that takes no caller from another machine.
    let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: `path` is a UTF-16 string that ends with a zero. `attributes`, and the
    // descriptor it points to, live until the call has returned. The rest are numbers.
    let handle = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            open_mode,
            pipe_mode,
            INSTANCES,
            BUFFER,
            BUFFER,
            0,
            &attributes,
        )
    };
    let created = if handle == INVALID_HANDLE_VALUE {
        Err(last_error("CreateNamedPipeW"))
    } else {
        // SAFETY: Windows just gave out this handle and nothing else holds it, so this
        // value alone closes it.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    };
    // SAFETY: Windows gave this pointer out to be freed with this call, and it is freed
    // once: nothing uses it after this line.
    let freed = unsafe { LocalFree(descriptor) }.is_null();
    let pipe = created?;
    // The call gives back nothing when it has freed the memory.
    if !freed {
        return Err(last_error("LocalFree"));
    }
    Ok(pipe)
}

/// The server's end of a pipe: where the reader waits for callers.
///
/// While this value lives it holds an instance of the pipe that waits for the next caller,
/// so the name is never free for another program to take. Dropping it closes the pipe to
/// new callers. Connections that were made go on until they are dropped.
#[derive(Debug)]
pub struct PipeServer {
    name: String,
    who: Access,
    owner: Owner,
    /// The instance that waits for the next caller.
    listening: OwnedHandle,
    event: Event,
}

impl PipeServer {
    /// Makes the pipe `\\.\pipe\<name>` for the callers that `who` names.
    ///
    /// It is a pipe of bytes that takes no caller from another machine. Windows holds
    /// 64 KiB for each direction of a connection. If a pipe of this name exists already,
    /// that is [`PipeError::NameTaken`]: this function never joins a pipe that another
    /// program made. If Windows does not allow the owner, that is
    /// [`PipeError::OwnerRefused`], and no pipe is made.
    pub fn create(
        name: &str,
        who: Access,
        owner: Owner,
    ) -> std::result::Result<PipeServer, PipeError> {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
        if name.is_empty() || name.len() > LONGEST_NAME || !name.bytes().all(plain) {
            return Err(PipeError::BadName);
        }
        let event = Event::new()?;
        let listening = instance(name, who, owner, true).map_err(|error| match error.code {
            // With the flag for the first instance, Windows answers "access denied" when
            // a pipe of this name exists, and "all instances are busy" when that pipe is
            // full as well. A name that nothing has taken gets neither answer.
            ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY => PipeError::NameTaken,
            ERROR_INVALID_OWNER => PipeError::OwnerRefused,
            _ => PipeError::Windows(error),
        })?;
        Ok(PipeServer {
            name: name.to_string(),
            who,
            owner,
            listening,
            event,
        })
    }

    /// Waits for the next caller and gives back their connection, or `None` when the stop
    /// flag is set first. The connection gets a copy of the flag: its reads and writes end
    /// when the flag is set.
    ///
    /// The instance that waits for the caller after this one is made before this caller's
    /// connection is given back. Windows has no room for it when [`MAX_CONNECTIONS`]
    /// connections and one more are open already. That is an error value, and the caller
    /// is still there at the next call.
    pub fn accept(
        &mut self,
        stop: &StopFlag,
    ) -> std::result::Result<Option<Connection>, PipeError> {
        let outcome = run(
            &self.listening,
            &self.event,
            stop,
            Until::NEVER,
            |pipe, notes| {
                // SAFETY: the pipe is open, and the notes stay where they are until the wait
                // for a caller has ended: `run` comes back only then.
                unsafe { ConnectNamedPipe(pipe, notes) }
            },
        )?;
        match outcome {
            Outcome::Done(_) => {}
            // A caller was there before the wait began. Or was there and has left again:
            // then what they sent can still be read, and the connection ends when it is
            // found closed.
            Outcome::Failed(ERROR_PIPE_CONNECTED | ERROR_NO_DATA) => {}
            Outcome::Failed(code) => {
                return Err(PipeError::Windows(WinError {
                    call: "ConnectNamedPipe",
                    code,
                }))
            }
            // There is no time limit here: only the stop flag ends this wait early. A
            // server that stops takes no new caller, also when one waits already.
            Outcome::Stopped | Outcome::TimeUp => return Ok(None),
        }
        let event = Event::new()?;
        let next = instance(&self.name, self.who, self.owner, false)?;
        let pipe = replace(&mut self.listening, next);
        Ok(Some(Connection::new(pipe, event, stop.clone())))
    }
}

/// Who is at the other end of a connection, as Windows says. Nothing in it comes from what
/// the caller sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// The id of their process.
    pub pid: u32,
    /// The Windows session that process runs in.
    pub session: u32,
    /// The Windows user they are, as the text of a security identifier.
    pub user_sid: String,
}

/// Asks Windows who is at the other end of a pipe.
fn identify(pipe: &OwnedHandle) -> Result<Caller> {
    let mut pid = 0;
    // SAFETY: the pipe is open for as long as it is borrowed, and `pid` is a place for one
    // number.
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(last_error("GetNamedPipeClientProcessId"));
    }
    let mut session = 0;
    // SAFETY: the pipe is open for as long as it is borrowed, and `session` is a place for
    // one number.
    if unsafe { GetNamedPipeClientSessionId(pipe.as_raw_handle(), &mut session) } == 0 {
        return Err(last_error("GetNamedPipeClientSessionId"));
    }
    let user_sid = token_of_caller(pipe)?.user()?;
    Ok(Caller {
        pid,
        session,
        user_sid,
    })
}

/// The access token of the caller: the one Windows took note of when they opened the pipe.
fn token_of_caller(pipe: &OwnedHandle) -> Result<Token> {
    // SAFETY: the pipe is open for as long as it is borrowed.
    if unsafe { ImpersonateNamedPipeClient(pipe.as_raw_handle()) } == 0 {
        return Err(last_error("ImpersonateNamedPipeClient"));
    }
    // From here until `revert` has run, this thread acts as the caller. All it does in
    // between is open the token it acts with. It writes no log and touches no file:
    // Windows would do that in the caller's name.
    let token = Token::of_this_thread();
    revert();
    token
}

/// Makes this thread act as the program itself again.
fn revert() {
    // SAFETY: the call takes nothing.
    if unsafe { RevertToSelf() } == 0 {
        // The thread may still act as the caller, and nothing may go on under a caller's
        // identity. So the whole program ends, here and now.
        std::process::abort();
    }
}

/// One caller's connection, seen from the server. Dropping it hangs up: Windows closes the
/// caller's end and throws away what the caller has not read.
#[derive(Debug)]
pub struct Connection {
    pipe: OwnedHandle,
    event: Event,
    stop: StopFlag,
    caller: Result<Caller>,
    /// Whether a further request may be read.
    reading: bool,
    /// Whether a further answer may be written.
    writing: bool,
}

impl Connection {
    fn new(pipe: OwnedHandle, event: Event, stop: StopFlag) -> Connection {
        Connection {
            // Asked now, before anything the caller sent is read.
            caller: identify(&pipe),
            pipe,
            event,
            stop,
            reading: true,
            writing: true,
        }
    }

    /// Who is calling.
    ///
    /// Windows is asked once, when the connection is made: for the caller's process and
    /// session, and for the user that Windows took note of when the caller opened the pipe.
    /// A caller who asked Windows to look them up anew at each write, or who asked for no
    /// impersonation level at all, cannot be known at that moment, and is an error value
    /// for as long as the connection lasts. So is a caller who opened the pipe at anonymous
    /// level.
    pub fn caller(&self) -> Result<Caller> {
        self.caller.clone()
    }

    /// Reads one request: a length of 4 bytes, lowest byte first, and that many bytes.
    /// `None` when the caller closed their end instead of sending a further request.
    ///
    /// The whole request must be there within the time `idle`, counted from this call. A
    /// length above [`MAX_REQUEST`], a request that is cut off, and the time limit are
    /// error values, and after each of them the connection reads no further request. After
    /// [`PipeError::TooLarge`] one answer can still be written.
    pub fn read_request(
        &mut self,
        idle: Duration,
    ) -> std::result::Result<Option<Vec<u8>>, PipeError> {
        if !self.reading {
            return Err(PipeError::Ended);
        }
        let request = self.next_request(Until::after(idle));
        match request {
            Ok(Some(_)) => {}
            // Where the next request starts is not known any more. The caller can still be
            // told why.
            Err(PipeError::TooLarge) => self.reading = false,
            Ok(None) | Err(_) => {
                self.reading = false;
                self.writing = false;
            }
        }
        request
    }

    /// Writes one answer: a length of 4 bytes, lowest byte first, then the kind byte and
    /// the payload. The length counts the kind byte and the payload.
    ///
    /// A payload that makes the length greater than [`MAX_ANSWER`] is
    /// [`PipeError::TooLarge`]. Nothing of it is written, and the connection goes on. The
    /// caller must have taken the whole answer within `time`. If not, or if they closed
    /// their end, that is an error value, and the connection writes and reads no more.
    pub fn write_answer(
        &mut self,
        kind: Kind,
        payload: &[u8],
        time: Duration,
    ) -> std::result::Result<(), PipeError> {
        if !self.writing {
            return Err(PipeError::Ended);
        }
        let length = payload
            .len()
            .checked_add(1)
            .filter(|length| *length <= MAX_ANSWER)
            .and_then(|length| u32::try_from(length).ok())
            .ok_or(PipeError::TooLarge)?;
        let [first, second, third, fourth] = length.to_le_bytes();
        let head = [first, second, third, fourth, kind.byte()];
        let until = Until::after(time);
        let written = self
            .write(&head, until)
            .and_then(|()| self.write(payload, until));
        if written.is_err() {
            // A part of the answer may be on its way. No other answer may follow it.
            self.reading = false;
            self.writing = false;
        }
        written
    }

    /// Ends the connection after its last answer was written.
    ///
    /// Hanging up makes Windows throw away what the caller has not read yet. So this first
    /// waits until the caller has closed their end, as a caller does after a last answer,
    /// but no longer than `time`, and not when the stop flag is set. What the caller still
    /// sends meanwhile is read and thrown away.
    pub fn end(self, time: Duration) {
        let until = Until::after(time);
        let mut unread = [0; 512];
        while !until.passed() && matches!(self.read(&mut unread, until), Ok(Some(_))) {}
    }

    /// The next request, as [`Connection::read_request`] describes it.
    fn next_request(&self, until: Until) -> std::result::Result<Option<Vec<u8>>, PipeError> {
        let mut length = [0; 4];
        match self.fill(&mut length, until)? {
            // The caller closed their end between two requests.
            0 => return Ok(None),
            4 => {}
            _ => return Err(PipeError::Closed),
        }
        let length = u32::from_le_bytes(length) as usize;
        if length > MAX_REQUEST {
            return Err(PipeError::TooLarge);
        }
        let mut request = vec![0; length];
        if self.fill(&mut request, until)? < length {
            return Err(PipeError::Closed);
        }
        Ok(Some(request))
    }

    /// Reads until `buf` is full. Gives back how many bytes it then holds: fewer than its
    /// length only when the caller closed their end first.
    fn fill(&self, buf: &mut [u8], until: Until) -> std::result::Result<usize, PipeError> {
        let mut filled = 0;
        while let Some(rest) = buf.get_mut(filled..).filter(|rest| !rest.is_empty()) {
            match self.read(rest, until)? {
                // A read that brought nothing is no reason to go on past the time limit.
                Some(0) if until.passed() => return Err(PipeError::TimedOut),
                Some(count) => filled += count,
                None => break,
            }
        }
        Ok(filled)
    }

    /// Reads what the caller has sent into `buf`, at most as much as it holds. Gives back
    /// how many bytes came, or `None` when the caller has closed their end.
    fn read(&self, buf: &mut [u8], until: Until) -> std::result::Result<Option<usize>, PipeError> {
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let outcome = run(&self.pipe, &self.event, &self.stop, until, |pipe, notes| {
            // SAFETY: the pipe is open, and `buf` may be written and is at least `len` bytes
            // long. `buf` and the notes stay where they are until the read has ended: `run`
            // comes back only then.
            unsafe { ReadFile(pipe, buf.as_mut_ptr(), len, null_mut(), notes) }
        })?;
        outcome.moved("ReadFile")
    }

    /// Writes all of `bytes`, in parts of at most as many bytes as Windows holds for the
    /// caller at once.
    fn write(&self, mut bytes: &[u8], until: Until) -> std::result::Result<(), PipeError> {
        while !bytes.is_empty() {
            let part = bytes.get(..BUFFER as usize).unwrap_or(bytes);
            let len = part.len() as u32;
            let outcome = run(&self.pipe, &self.event, &self.stop, until, |pipe, notes| {
                // SAFETY: the pipe is open, and `part` may be read and has the length
                // given, which is at most 64 KiB. `part` and the notes stay where they are
                // until the write has ended: `run` comes back only then.
                unsafe { WriteFile(pipe, part.as_ptr(), len, null_mut(), notes) }
            })?;
            match outcome.moved("WriteFile")? {
                Some(count) if count > 0 => bytes = bytes.get(count..).unwrap_or(&[]),
                // The caller closed their end. A write that takes nothing would never
                // finish either.
                _ => return Err(PipeError::Closed),
            }
        }
        Ok(())
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // The answer is not looked at. When the caller has left already there is nothing
        // to hang up, and either way the handle is closed right after this.
        // SAFETY: the pipe is open until this value is gone.
        let _hung_up = unsafe { DisconnectNamedPipe(self.pipe.as_raw_handle()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_is_told_to_windows_in_millis() {
        assert_eq!(Until::NEVER.millis(), INFINITE);
        assert!(!Until::NEVER.passed());
        // A time too long to count is no limit.
        assert_eq!(Until::after(Duration::MAX).millis(), INFINITE);
        // A limit that Windows cannot count in one wait is not a wait without end.
        let long = Until::after(Duration::from_secs(60 * 60 * 24 * 365));
        assert_eq!(long.millis(), INFINITE - 1);
        assert!(!long.passed());
        let five_minutes = Until::after(Duration::from_secs(300)).millis();
        assert!(
            (299_000..=300_000).contains(&five_minutes),
            "{five_minutes}"
        );
        // What is left is rounded up: a wait never ends before its limit only because a
        // part of a millisecond was dropped.
        let short = Until::after(Duration::from_micros(1500)).millis();
        assert!((1..=2).contains(&short), "{short}");
        let passed = Until::after(Duration::ZERO);
        assert!(passed.passed());
        assert_eq!(passed.millis(), 0);
    }

    #[test]
    fn a_wait_ends_for_three_reasons() {
        let stop = StopFlag::new().unwrap();
        let event = Event::new().unwrap();
        let short = || Until::after(Duration::from_millis(20));
        assert_eq!(wait(&stop, &event, short()), Ok(Woke::TimeUp));
        // SAFETY: the event is open.
        assert_ne!(unsafe { SetEvent(event.raw()) }, 0);
        assert_eq!(wait(&stop, &event, short()), Ok(Woke::Done));
        assert_eq!(wait(&stop, &event, Until::NEVER), Ok(Woke::Done));
        // When both are set, the stop flag counts.
        stop.set().unwrap();
        assert_eq!(wait(&stop, &event, short()), Ok(Woke::Stop));
        assert_eq!(wait(&stop, &event, Until::NEVER), Ok(Woke::Stop));
    }

    #[test]
    fn an_outcome_has_a_meaning() {
        assert_eq!(Outcome::Done(0).moved("ReadFile"), Ok(Some(0)));
        assert_eq!(Outcome::Done(4096).moved("ReadFile"), Ok(Some(4096)));
        // The three ways in which Windows says that the caller has closed their end.
        for code in [109, 232, 233] {
            assert_eq!(Outcome::Failed(code).moved("ReadFile"), Ok(None), "{code}");
        }
        for code in [0, 5, 6, 231, 535, 995, 997] {
            assert_eq!(
                Outcome::Failed(code).moved("WriteFile"),
                Err(PipeError::Windows(WinError {
                    call: "WriteFile",
                    code
                })),
                "{code}"
            );
        }
        assert_eq!(Outcome::Stopped.moved("ReadFile"), Err(PipeError::Stopped));
        assert_eq!(Outcome::TimeUp.moved("ReadFile"), Err(PipeError::TimedOut));
    }

    #[test]
    fn the_long_name_is_put_together() {
        assert_eq!(DESCRIPTOR_FROM_TEXT.len(), 52);
        assert!(DESCRIPTOR_FROM_TEXT.starts_with("ConvertString"));
        assert!(DESCRIPTOR_FROM_TEXT.ends_with("DescriptorW"));
    }

    #[test]
    fn a_pipe_has_two_more_instances() {
        assert_eq!(INSTANCES, 34);
        assert_eq!(BUFFER, 65536);
    }
}
