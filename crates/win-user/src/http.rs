//! Requests over HTTP and HTTPS, made by Windows' own HTTP client (WinHTTP).
//!
//! A request here is as plain as a request can be. It goes straight to the
//! host it names, through no proxy. It carries no cookie and no name or
//! password that Windows keeps, it follows no redirect, and it says honestly
//! which program sends it. An HTTPS connection uses TLS 1.2 or newer, and it
//! is made only to a server whose certificate Windows accepts: nothing here
//! can switch that check off.

use crate::{last_error, len32, Error, Result};
use std::ffi::c_void;
use std::fmt;
use std::net::Ipv6Addr;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::core::BOOL;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts, ERROR_WINHTTP_CANNOT_CONNECT,
    ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED, ERROR_WINHTTP_NAME_NOT_RESOLVED,
    ERROR_WINHTTP_SECURE_CERT_CN_INVALID, ERROR_WINHTTP_SECURE_CERT_DATE_INVALID,
    ERROR_WINHTTP_SECURE_CERT_REVOKED, ERROR_WINHTTP_SECURE_CERT_REV_FAILED,
    ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE, ERROR_WINHTTP_SECURE_CHANNEL_ERROR,
    ERROR_WINHTTP_SECURE_FAILURE, ERROR_WINHTTP_SECURE_INVALID_CA,
    ERROR_WINHTTP_SECURE_INVALID_CERT, ERROR_WINHTTP_TIMEOUT, WINHTTP_ACCESS_TYPE_NO_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES,
    WINHTTP_DISABLE_KEEP_ALIVE, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
    WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
    WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};

/// What every request says it comes from: the program's name and version,
/// and nothing that imitates a browser.
const AGENT: &str = concat!("CCOmem/", env!("CARGO_PKG_VERSION"));

/// TLS 1.2 and TLS 1.3, as Windows numbers them where a program says which
/// versions it takes.
const TLS_1_2: u32 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
const TLS_1_3: u32 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;

/// What WinHTTP does by itself and a request here must not do: keep cookies
/// and send them back, follow a redirect, sign in with the name and password
/// of the Windows user, and keep the connection open for a later request.
const SWITCHED_OFF: u32 = WINHTTP_DISABLE_COOKIES
    | WINHTTP_DISABLE_REDIRECTS
    | WINHTTP_DISABLE_AUTHENTICATION
    | WINHTTP_DISABLE_KEEP_ALIVE;

/// How much longer than its limits together a request may take, because
/// Windows looks at its clock only every few seconds.
const SLACK: Duration = Duration::from_secs(5);

/// How often a wait for an answer looks whether it should end.
const LOOK: Duration = Duration::from_millis(100);

/// The headers that a request writes itself. A caller cannot set them.
const OWN_HEADERS: [&str; 6] = [
    "Host",
    "User-Agent",
    "Content-Length",
    "Transfer-Encoding",
    "Connection",
    "Cookie",
];

/// The error numbers that Windows gives when TLS could not be agreed on or
/// the server's certificate was not accepted.
const SECURE_ERRORS: [u32; 10] = [
    ERROR_WINHTTP_SECURE_FAILURE,
    ERROR_WINHTTP_SECURE_CHANNEL_ERROR,
    ERROR_WINHTTP_SECURE_CERT_DATE_INVALID,
    ERROR_WINHTTP_SECURE_CERT_CN_INVALID,
    ERROR_WINHTTP_SECURE_INVALID_CA,
    ERROR_WINHTTP_SECURE_INVALID_CERT,
    ERROR_WINHTTP_SECURE_CERT_REV_FAILED,
    ERROR_WINHTTP_SECURE_CERT_REVOKED,
    ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE,
    ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED,
];

/// Where a request goes. The parts are given one by one, so that nothing
/// here has to take an address apart.
///
/// There is no way to print one for a log: a path can hold a secret.
#[derive(Clone, Copy)]
pub struct Address<'a> {
    /// HTTPS when true, plain HTTP when false.
    pub secure: bool,
    /// A host name, an IPv4 address, or an IPv6 address in square brackets.
    pub host: &'a str,
    /// 1 to 65535.
    pub port: u16,
    /// The path, which starts with a slash, and after it the query if there
    /// is one.
    pub path: &'a str,
}

/// How long the steps of a request may take, and how long its answer may be.
///
/// Windows looks at its clock only every few seconds, so a step can take
/// that much longer than its limit. A limit of no time at all is taken as
/// one millisecond: no step may wait for ever.
///
/// A whole request ends after the four limits together and five seconds
/// more, however the server spreads its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// For finding the host's address.
    pub resolve: Duration,
    /// For connecting to the server.
    pub connect: Duration,
    /// For one piece of the request to go out.
    pub send: Duration,
    /// For the next piece of the answer to come. A server that keeps
    /// sending small pieces is held to the limit of the whole request.
    pub receive: Duration,
    /// The most bytes that the body of an answer may have.
    pub max_body: usize,
}

impl Limits {
    /// The longest that a whole request may take.
    fn whole(&self) -> Duration {
        [self.resolve, self.connect, self.send, self.receive]
            .iter()
            .fold(SLACK, |sum, limit| sum.saturating_add(*limit))
    }
}

impl Default for Limits {
    /// 10 seconds to resolve, 10 to connect, 15 to send and 30 to receive,
    /// and a body of at most 64 KiB.
    fn default() -> Limits {
        Limits {
            resolve: Duration::from_secs(10),
            connect: Duration::from_secs(10),
            send: Duration::from_secs(15),
            receive: Duration::from_secs(30),
            max_body: 64 * 1024,
        }
    }
}

/// The answer to a request: its status and its body, as the server sent them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

/// The steps of a request, in the order they are taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Setting the request up in Windows. Nothing has gone to the network.
    Prepare,
    /// Finding the host's address.
    Resolve,
    /// Connecting to the server.
    Connect,
    /// Agreeing on TLS and checking the server's certificate.
    Secure,
    /// Sending the request. A time limit that ran out before the request was
    /// sent is counted here as well, whichever step it ran out in: Windows
    /// has one error number for all of them.
    Send,
    /// Waiting for the answer and reading its status.
    Receive,
    /// Reading the body of the answer.
    Body,
}

impl Step {
    /// A fixed word for the step, fit for a log.
    pub fn word(self) -> &'static str {
        match self {
            Step::Prepare => "prepare",
            Step::Resolve => "resolve",
            Step::Connect => "connect",
            Step::Secure => "secure",
            Step::Send => "send",
            Step::Receive => "receive",
            Step::Body => "body",
        }
    }
}

/// Why a request came to no answer.
///
/// An error holds fixed words and numbers only. It never holds a part of the
/// request: a path and the value of a header can be secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpError {
    /// The request was not made, because this part of it cannot be sent as
    /// it was given: "method", "address" or "header".
    Input { part: &'static str },
    /// A step failed. `error` names the Windows call and carries the error
    /// number that Windows gave for it.
    Failed { step: Step, error: Error },
    /// The body of the answer is longer than the limit. This is the error
    /// "too large".
    TooLarge,
    /// The request was given up because the program is to end. It may have
    /// reached the server.
    Stopped,
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            HttpError::Input { part } => {
                write!(
                    f,
                    "the request was not made: its {part} cannot be sent as given"
                )
            }
            // WinHTTP's error numbers are documented in this form, not in hex.
            HttpError::Failed {
                step,
                error: Error::Windows { call, code },
            } => {
                let step = step.word();
                write!(
                    f,
                    "the request failed at the step \"{step}\": {call} gave the error {code}"
                )
            }
            HttpError::Failed { step, error } => {
                let step = step.word();
                write!(f, "the request failed at the step \"{step}\": {error}")
            }
            HttpError::TooLarge => {
                f.write_str("too large: the body of the answer is over the limit")
            }
            HttpError::Stopped => f.write_str("the request was given up: the program is to end"),
        }
    }
}

impl std::error::Error for HttpError {}

/// A hold on something WinHTTP opened: a session, the name of a server, or
/// a request. Dropping it closes the hold.
struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a call that succeeded, and it is closed only here.
        let _nothing_to_do_if_it_fails = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// The handle that a call answered with. A call that failed answers with
/// none, and says why through Windows' last-error number.
fn opened(call: &'static str, handle: *mut c_void) -> Result<Handle> {
    if handle.is_null() {
        return Err(last_error(call));
    }
    Ok(Handle(handle))
}

/// The result of a call that answers "false" when it failed, and says why
/// through Windows' last-error number.
fn done(call: &'static str, answer: BOOL) -> Result<()> {
    if answer == 0 {
        return Err(last_error(call));
    }
    Ok(())
}

/// Says in which step a Windows call failed.
fn at(step: Step) -> impl Fn(Error) -> HttpError {
    move |error| HttpError::Failed { step, error }
}

/// A text as WinHTTP takes it: 16-bit units, ended by a zero.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// A time limit in milliseconds, as WinHTTP takes it. WinHTTP reads zero as
/// "wait for ever", so the shortest limit is one millisecond.
fn millis(limit: Duration) -> i32 {
    i32::try_from(limit.as_millis()).unwrap_or(i32::MAX).max(1)
}

/// Allows TLS 1.2 and TLS 1.3 and nothing older. `set` tells Windows which
/// versions a session may use. A Windows that does not know TLS 1.3 refuses
/// the two together, and is then given TLS 1.2 alone.
fn only_new_tls(mut set: impl FnMut(u32) -> Result<()>) -> Result<()> {
    set(TLS_1_2 | TLS_1_3).or_else(|_| set(TLS_1_2))
}

/// The step in which sending failed. Windows finds the host, connects and
/// agrees on TLS inside the one call that sends, and its error number says
/// how far it got.
fn step_of_send(error: &Error) -> Step {
    match *error {
        Error::Windows { code, .. } if code == ERROR_WINHTTP_NAME_NOT_RESOLVED => Step::Resolve,
        Error::Windows { code, .. } if code == ERROR_WINHTTP_CANNOT_CONNECT => Step::Connect,
        Error::Windows { code, .. } if SECURE_ERRORS.contains(&code) => Step::Secure,
        _ => Step::Send,
    }
}

/// Whether a method can be sent: 1 to 16 capital letters.
fn method_fits(method: &str) -> bool {
    (1..=16).contains(&method.len()) && method.bytes().all(|byte| byte.is_ascii_uppercase())
}

/// Whether a host is a name or an address and nothing more: letters, digits,
/// dots and dashes, or an IPv6 address in square brackets. So no host can
/// bring a port, a path or a user part with it.
fn host_fits(host: &str) -> bool {
    let inside = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'));
    match inside {
        Some(address) => address.parse::<Ipv6Addr>().is_ok(),
        None => {
            let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-';
            (1..=253).contains(&host.len()) && host.bytes().all(plain)
        }
    }
}

/// Whether a path, with its query, reaches the server exactly as it is
/// written. It starts with a slash and holds only characters that WinHTTP
/// sends as they are. A part that is `.` or `..` is refused: WinHTTP would
/// work it out and ask for another path.
fn path_fits(path: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?%".contains(&byte);
    let before_query = path.split_once('?').map_or(path, |(before, _)| before);
    path.starts_with('/')
        && path.bytes().all(plain)
        && before_query
            .split('/')
            .all(|part| part != "." && part != "..")
}

/// Whether a header can be sent as it is written. Its name is letters,
/// digits and dashes, and not the name of a header that a request writes
/// itself. Its value is one line of plain text that neither starts nor ends
/// with a space.
fn header_fits(name: &str, value: &str) -> bool {
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
    let own = OWN_HEADERS.iter().any(|own| own.eq_ignore_ascii_case(name));
    let line = value.bytes().all(|byte| (0x20..=0x7e).contains(&byte));
    let edges = !value.starts_with(' ') && !value.ends_with(' ');
    !name.is_empty() && name.bytes().all(word) && !own && line && edges
}

/// A status as an answer has it: a number of three digits.
fn status_number(number: u32) -> Option<u16> {
    u16::try_from(number)
        .ok()
        .filter(|status| (100..=999).contains(status))
}

/// The headers as WinHTTP takes them: one to a line.
fn header_lines(headers: &[(&str, &str)]) -> String {
    headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect()
}

/// Sets one option of a session or of a request to a number.
fn set_number(handle: &Handle, option: u32, value: u32) -> Result<()> {
    const CALL: &str = "WinHttpSetOption";
    let length = len32(CALL, size_of::<u32>())?;
    // SAFETY: the handle is open, and `value` is readable for the length given.
    let answer =
        unsafe { WinHttpSetOption(handle.0, option, std::ptr::from_ref(&value).cast(), length) };
    done(CALL, answer)
}

/// Opens a session that goes through no proxy, keeps to the time limits and
/// takes no TLS older than 1.2.
fn open_session(limits: &Limits) -> Result<Handle> {
    let agent = wide(AGENT);
    // SAFETY: `agent` ends with a zero, and a null pointer stands for "no proxy" and for "no list of hosts".
    let session = unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            0,
        )
    };
    let session = opened("WinHttpOpen", session)?;
    // SAFETY: the session is open, and the call takes nothing but numbers.
    let answer = unsafe {
        WinHttpSetTimeouts(
            session.0,
            millis(limits.resolve),
            millis(limits.connect),
            millis(limits.send),
            millis(limits.receive),
        )
    };
    done("WinHttpSetTimeouts", answer)?;
    only_new_tls(|versions| set_number(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, versions))?;
    Ok(session)
}

/// Names the server that a request will go to. Nothing is sent yet.
fn connect(session: &Handle, host: &str, port: u16) -> Result<Handle> {
    let host = wide(host);
    // SAFETY: the session is open, and `host` ends with a zero.
    let connection = unsafe { WinHttpConnect(session.0, host.as_ptr(), port, 0) };
    opened("WinHttpConnect", connection)
}

/// Sets up a request to that server, with everything switched off that a
/// request here must not do. Nothing is sent yet.
fn open_request(connection: &Handle, method: &str, path: &str, secure: bool) -> Result<Handle> {
    let (method, path) = (wide(method), wide(path));
    let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
    // SAFETY: the connection is open, `method` and `path` end with a zero, and a null pointer stands for each part that is left to Windows.
    let request = unsafe {
        WinHttpOpenRequest(
            connection.0,
            method.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            flags,
        )
    };
    let request = opened("WinHttpOpenRequest", request)?;
    set_number(&request, WINHTTP_OPTION_DISABLE_FEATURE, SWITCHED_OFF)?;
    Ok(request)
}

/// Adds the caller's headers to a request.
fn add_headers(request: &Handle, headers: &[(&str, &str)]) -> Result<()> {
    const CALL: &str = "WinHttpAddRequestHeaders";
    // The call refuses a text of no headers.
    if headers.is_empty() {
        return Ok(());
    }
    let lines = wide(&header_lines(headers));
    let length = len32(CALL, lines.len() - 1)?;
    // SAFETY: the request is open, and `lines` holds `length` units and a zero after them.
    let answer = unsafe {
        WinHttpAddRequestHeaders(request.0, lines.as_ptr(), length, WINHTTP_ADDREQ_FLAG_ADD)
    };
    done(CALL, answer)
}

/// Connects to the server and sends the request with its body. The body's
/// length goes out as `Content-Length`.
fn send(request: &Handle, body: &[u8]) -> Result<()> {
    const CALL: &str = "WinHttpSendRequest";
    let length = len32(CALL, body.len())?;
    // A request without a body is given no pointer at all.
    let start = if body.is_empty() {
        null()
    } else {
        body.as_ptr().cast()
    };
    // SAFETY: the request is open, and `start` is readable for `length` bytes, or null when there are none.
    let answer = unsafe { WinHttpSendRequest(request.0, null(), 0, start, length, length, 0) };
    done(CALL, answer)
}

/// Waits for the head of the answer.
fn receive(request: &Handle) -> Result<()> {
    // SAFETY: the request is open and was sent, and the second value is one the call wants to be null.
    let answer = unsafe { WinHttpReceiveResponse(request.0, null_mut()) };
    done("WinHttpReceiveResponse", answer)
}

/// The status of the answer, once its head has come.
fn status(request: &Handle) -> Result<u16> {
    const CALL: &str = "WinHttpQueryHeaders";
    let mut status = 0u32;
    let asked = len32(CALL, size_of::<u32>())?;
    let mut length = asked;
    // SAFETY: the request is open, `status` is a place for the one number asked for, and `length` says how long that place is.
    let answer = unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            std::ptr::from_mut(&mut status).cast(),
            &mut length,
            null_mut(),
        )
    };
    done(CALL, answer)?;
    if length != asked {
        return Err(Error::Answer { call: CALL });
    }
    status_number(status).ok_or(Error::Answer { call: CALL })
}

/// Reads the next bytes of the body into `piece`, and says how many came.
/// Zero means that the body has ended.
fn read(request: &Handle, piece: &mut [u8]) -> Result<usize> {
    const CALL: &str = "WinHttpReadData";
    let length = len32(CALL, piece.len())?;
    let mut count = 0;
    // SAFETY: the request is open, `piece` is writable for the length given, and `count` is a place for one number.
    let answer =
        unsafe { WinHttpReadData(request.0, piece.as_mut_ptr().cast(), length, &mut count) };
    done(CALL, answer)?;
    if count > length {
        return Err(Error::Answer { call: CALL });
    }
    Ok(count as usize)
}

/// How far a request has come, and whether it is still waited for. The
/// thread that makes the request and the one that waits for it share this.
struct Progress(Mutex<(Step, bool)>);

impl Progress {
    /// Both sides only ever put whole values in, so a lock that a panic left
    /// behind is still good.
    fn lock(&self) -> MutexGuard<'_, (Step, bool)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Goes on to a step, unless nobody waits for the answer any more. So a
    /// request that was given up before it was sent is never sent.
    fn enter(&self, step: Step) -> std::result::Result<(), HttpError> {
        let mut now = self.lock();
        if now.1 {
            return Err(HttpError::Stopped);
        }
        now.0 = step;
        Ok(())
    }

    /// Gives the request up, and says how far it had come.
    fn give_up(&self) -> Step {
        let mut now = self.lock();
        now.1 = true;
        now.0
    }
}

/// The error for a request that took longer than all its limits together.
fn out_of_time(step: Step) -> HttpError {
    let call = match step {
        Step::Prepare => "WinHttpOpen",
        Step::Resolve | Step::Connect | Step::Secure | Step::Send => "WinHttpSendRequest",
        Step::Receive => "WinHttpReceiveResponse",
        Step::Body => "WinHttpReadData",
    };
    let code = ERROR_WINHTTP_TIMEOUT;
    at(step)(Error::Windows { call, code })
}

/// Reads the body of the answer. It asks for one byte more than the limit
/// at most: that byte is enough to know that the body is too long.
fn read_body(
    request: &Handle,
    max_body: usize,
    progress: &Progress,
) -> std::result::Result<Vec<u8>, HttpError> {
    let mut body = Vec::new();
    let mut piece = [0u8; 8192];
    while body.len() <= max_body {
        progress.enter(Step::Body)?;
        let wanted = (max_body - body.len()).saturating_add(1).min(piece.len());
        let count = read(request, &mut piece[..wanted]).map_err(at(Step::Body))?;
        if count == 0 {
            return Ok(body);
        }
        body.extend_from_slice(&piece[..count]);
    }
    Err(HttpError::TooLarge)
}

/// One request with everything it needs, so that a thread can own it.
struct Job {
    method: String,
    secure: bool,
    host: String,
    port: u16,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    limits: Limits,
}

impl Job {
    /// Makes the request, from the first step to the last.
    fn make(&self, progress: &Progress) -> std::result::Result<Response, HttpError> {
        let prepare = at(Step::Prepare);
        // The three are closed in the opposite order: the request first, the session last.
        let session = open_session(&self.limits).map_err(&prepare)?;
        let connection = connect(&session, &self.host, self.port).map_err(&prepare)?;
        let request =
            open_request(&connection, &self.method, &self.path, self.secure).map_err(&prepare)?;
        let headers = self.headers.iter();
        let headers: Vec<(&str, &str)> = headers
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        add_headers(&request, &headers).map_err(&prepare)?;
        progress.enter(Step::Send)?;
        send(&request, &self.body).map_err(|error| HttpError::Failed {
            step: step_of_send(&error),
            error,
        })?;
        progress.enter(Step::Receive)?;
        receive(&request).map_err(at(Step::Receive))?;
        let status = status(&request).map_err(at(Step::Receive))?;
        let body = read_body(&request, self.limits.max_body, progress)?;
        Ok(Response { status, body })
    }
}

/// Sends one request and waits for its answer.
///
/// - The request goes to `address` and nowhere else: through no proxy, and
///   a redirect is not followed. An answer with a status in the 300s comes
///   back as it is.
/// - `https` is TLS 1.2 or newer, to a server whose certificate Windows
///   accepts. Any other certificate is an error.
/// - It carries the headers given, and of its own `Host`, `Connection`,
///   `User-Agent` (the program's name and version) and, where there is a body
///   or the method is one that sends one, `Content-Length`. It carries no
///   cookie, and none of the names and passwords that Windows keeps.
/// - The answer's body is read up to `limits.max_body`. One byte more is
///   the error [`HttpError::TooLarge`].
///
/// What cannot be sent exactly as it is given is refused before anything
/// goes to the network: see [`HttpError::Input`]. A body of 4 GiB or more is
/// not sent either, which is a failure of the step of sending.
///
/// The status of an answer always has three digits. A body that the server
/// cut short of the length it announced may come back as far as it came: on
/// the Windows this was tried on, no error is reported for it.
pub fn request(
    method: &str,
    address: &Address<'_>,
    headers: &[(&str, &str)],
    body: &[u8],
    limits: &Limits,
) -> std::result::Result<Response, HttpError> {
    request_unless(method, address, headers, body, limits, &|| false)
}

/// The same as [`request`], but it ends early with [`HttpError::Stopped`]
/// when `stop` says so. `stop` is asked about ten times a second.
///
/// The Windows calls that a request is made of wait for as long as they
/// like, and Windows forbids closing a request from outside while one of
/// them runs. So a thread of its own makes them. When the request is given
/// up, that thread sends nothing any more, closes what it opened as soon as
/// its last call comes back, and ends.
pub fn request_unless(
    method: &str,
    address: &Address<'_>,
    headers: &[(&str, &str)],
    body: &[u8],
    limits: &Limits,
    stop: &dyn Fn() -> bool,
) -> std::result::Result<Response, HttpError> {
    if !method_fits(method) {
        return Err(HttpError::Input { part: "method" });
    }
    if !host_fits(address.host) || address.port == 0 || !path_fits(address.path) {
        return Err(HttpError::Input { part: "address" });
    }
    if !headers.iter().all(|(name, value)| header_fits(name, value)) {
        return Err(HttpError::Input { part: "header" });
    }
    let started = Instant::now();
    let own = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
    let job = Job {
        method: method.to_owned(),
        secure: address.secure,
        host: address.host.to_owned(),
        port: address.port,
        path: address.path.to_owned(),
        headers: headers.iter().map(own).collect(),
        body: body.to_vec(),
        limits: *limits,
    };
    let progress = Arc::new(Progress(Mutex::new((Step::Prepare, false))));
    let (pass_on, answer) = channel();
    let shared = Arc::clone(&progress);
    let work = move || {
        let _nobody_may_wait = pass_on.send(job.make(&shared));
    };
    if let Err(error) = std::thread::Builder::new().spawn(work) {
        let code = error.raw_os_error().unwrap_or(0) as u32;
        let call = "CreateThread";
        return Err(at(Step::Prepare)(Error::Windows { call, code }));
    }
    let whole = limits.whole();
    loop {
        if stop() {
            progress.give_up();
            return Err(HttpError::Stopped);
        }
        let left = whole.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(out_of_time(progress.give_up()));
        }
        match answer.recv_timeout(left.min(LOOK)) {
            Ok(done) => return done,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                let call = "CreateThread";
                return Err(at(progress.give_up())(Error::Answer { call }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_limits_are_as_documented() {
        let limits = Limits::default();
        assert_eq!(limits.resolve, Duration::from_secs(10));
        assert_eq!(limits.connect, Duration::from_secs(10));
        assert_eq!(limits.send, Duration::from_secs(15));
        assert_eq!(limits.receive, Duration::from_secs(30));
        assert_eq!(limits.max_body, 65_536);
    }

    #[test]
    fn a_time_limit_is_never_no_limit() {
        // Windows reads 0 and -1 as "wait for ever".
        assert_eq!(millis(Duration::ZERO), 1);
        assert_eq!(millis(Duration::from_nanos(1)), 1);
        assert_eq!(millis(Duration::from_micros(999)), 1);
        assert_eq!(millis(Duration::from_millis(1)), 1);
        assert_eq!(millis(Duration::from_millis(1_500)), 1_500);
        assert_eq!(millis(Duration::from_secs(30)), 30_000);
        let most = i32::MAX as u64;
        assert_eq!(millis(Duration::from_millis(most)), i32::MAX);
        assert_eq!(millis(Duration::from_millis(most + 1)), i32::MAX);
        assert_eq!(millis(Duration::MAX), i32::MAX);
    }

    /// Runs `only_new_tls` over a Windows that takes a choice when `takes`
    /// says so. Gives what came out, and every choice that was tried.
    fn chosen(takes: impl Fn(u32) -> bool) -> (Result<()>, Vec<u32>) {
        let mut tried = Vec::new();
        let done = only_new_tls(|protocols| {
            tried.push(protocols);
            if takes(protocols) {
                Ok(())
            } else {
                Err(Error::Windows {
                    call: "WinHttpSetOption",
                    code: protocols,
                })
            }
        });
        (done, tried)
    }

    #[test]
    fn only_tls_1_2_and_1_3_are_allowed() {
        // The two numbers are the ones Windows documents for these versions.
        assert_eq!((TLS_1_2, TLS_1_3), (0x0800, 0x2000));
        assert_eq!(chosen(|_| true), (Ok(()), vec![0x2800]));
    }

    #[test]
    fn without_tls_1_3_it_is_tls_1_2_alone() {
        let (done, tried) = chosen(|protocols| protocols & TLS_1_3 == 0);
        assert_eq!(done, Ok(()));
        assert_eq!(tried, [0x2800, 0x0800]);
    }

    #[test]
    fn nothing_weaker_is_tried_after_a_refusal() {
        let (done, tried) = chosen(|_| false);
        // The refusal of the last choice is the one reported.
        let refused = Error::Windows {
            call: "WinHttpSetOption",
            code: 0x0800,
        };
        assert_eq!(done, Err(refused));
        assert_eq!(tried, [0x2800, 0x0800]);
    }

    #[test]
    fn what_a_request_must_not_do_is_off() {
        // The numbers as the WinHTTP documentation lists them: cookies,
        // redirects, signing in as the Windows user, and kept connections.
        assert_eq!(SWITCHED_OFF, 1 | 2 | 4 | 8);
    }

    #[test]
    fn a_failed_send_names_the_step() {
        let step = |code| {
            step_of_send(&Error::Windows {
                call: "WinHttpSendRequest",
                code,
            })
        };
        // The numbers as the WinHTTP documentation lists them.
        assert_eq!(step(12007), Step::Resolve);
        assert_eq!(step(12029), Step::Connect);
        for code in [
            12037, 12038, 12044, 12045, 12057, 12157, 12169, 12170, 12175, 12179,
        ] {
            assert_eq!(step(code), Step::Secure, "{code}");
        }
        // A time limit, a connection that broke, and numbers that name no step.
        for code in [12002, 12030, 12152, 0, 5, 87, u32::MAX] {
            assert_eq!(step(code), Step::Send, "{code}");
        }
        let call = "WinHttpSendRequest";
        assert_eq!(step_of_send(&Error::Input { call }), Step::Send);
        assert_eq!(step_of_send(&Error::Answer { call }), Step::Send);
    }

    #[test]
    fn a_method_is_capital_letters() {
        let sixteen = "A".repeat(16);
        for method in [
            "GET", "POST", "PUT", "DELETE", "HEAD", "PATCH", "X", &sixteen,
        ] {
            assert!(method_fits(method), "{method:?}");
        }
        let seventeen = "A".repeat(17);
        let refused = [
            "", "get", "Get", "GET ", " GET", "GE T", "GET\r\n", "GET\0", "GET/", "G3T", "G-T",
            "G\u{c9}T", &seventeen,
        ];
        for method in refused {
            assert!(!method_fits(method), "{method:?}");
        }
    }

    #[test]
    fn a_host_is_a_name_or_an_address() {
        let longest = "a".repeat(253);
        let capitals = "example.com".to_ascii_uppercase();
        let fits = [
            "example.com",
            "cco.ccoverwatch.com",
            &capitals,
            "localhost",
            "a",
            "a-b.example.com",
            "xn--bcher-kva.example.com",
            "127.0.0.1",
            "[::1]",
            "[0::1]",
            "[::ffff:127.0.0.1]",
            &longest,
        ];
        for host in fits {
            assert!(host_fits(host), "{host:?}");
        }
        let too_long = "a".repeat(254);
        let refused = [
            "",
            "example.com:443",
            "127.0.0.1:80",
            "::1",
            "[::1",
            "::1]",
            "[]",
            "[",
            "]",
            "[::1]x",
            "x[::1]",
            "[::1]:80",
            "[[::1]]",
            "[example.com]",
            "[127.0.0.1]",
            "[::1%1]",
            "[:::1]",
            "exa mple.com",
            " example.com",
            "example.com ",
            "example.com/",
            "example.com/a",
            "example.com?a",
            "example.com#a",
            "alpha@example.com",
            "example.com\\a",
            "example%2ecom",
            "a_b.example.com",
            "b\u{fc}cher.example.com",
            "example.com\0",
            "example.com\r\nX-More: 1",
            "example.com\t",
            &too_long,
        ];
        for host in refused {
            assert!(!host_fits(host), "{host:?}");
        }
    }

    #[test]
    fn a_path_is_what_arrives_as_it_is_written() {
        let fits = [
            "/",
            "/a",
            "/a/b.c",
            "/.well-known/ccomem.json",
            "/a-b._~c/AZaz09",
            "/sub!$&'()*+,;=:@x",
            "/escaped%20and%2F",
            "/a//b",
            "/a/",
            "/q?a=1&b=2",
            "/q?x=/../y&z=/./",
            "/a?b?c",
            "/?",
            "/..a/b../.c./...",
        ];
        for path in fits {
            assert!(path_fits(path), "{path:?}");
        }
        let refused = [
            "",
            "a",
            "a/b",
            "?a",
            "*",
            "/a b",
            "/a\tb",
            "/a\r\nX-More: 1",
            "/a\nb",
            "/a\0",
            "/a\u{7f}",
            "/caf\u{e9}",
            "/a#b",
            "/#",
            "/q?a#b",
            // Windows would write each of these in another way.
            "/a\\b",
            "/a\"b",
            "/<a>",
            "/{a}",
            "/a|b",
            "/a^b",
            "/a`b",
            "/[a]",
            // Windows would work these out and send another path.
            "/.",
            "/..",
            "/a/.",
            "/a/..",
            "/./a",
            "/../a",
            "/a/./b",
            "/a/../b",
            "/a/..?x=1",
            "/a/.?x=1",
        ];
        for path in refused {
            assert!(!path_fits(path), "{path:?}");
        }
    }

    #[test]
    fn a_header_is_a_name_and_one_plain_line() {
        let every_visible: String = (0x21..=0x7eu8).map(char::from).collect();
        let fits = [
            ("X-One", "1"),
            ("x", "a b  c"),
            ("Content-Type", "application/json"),
            ("Authorization", "Bearer made-up"),
            ("X-Empty", ""),
            ("x-09-AZ", "v"),
            ("X-All", &every_visible),
            // Like the names below, but not the same.
            ("X-Host", "a"),
            ("Cookie2", "a"),
            ("Content-Length-Was", "1"),
        ];
        for (name, value) in fits {
            assert!(header_fits(name, value), "{name:?}: {value:?}");
        }
        let bad_names = [
            "", "X One", " X", "X ", "X:One", "X\r\nY", "X\nY", "X\0", "X\tY", "X\u{e9}", "X(One)",
            "X/One", "X=1", "\"X\"", "X,Y", "X;Y", "[X]", "{X}", "<X>", "X@Y", "X?Y", "X\\Y",
            "X_One", "X.One", "X!", "X~", "X%20",
        ];
        for name in bad_names {
            assert!(!header_fits(name, "v"), "{name:?}");
        }
        let bad_values = [
            "a\r\nb",
            "a\nb",
            "a\rb",
            "a\0b",
            "a\tb",
            " a",
            "a ",
            " ",
            "caf\u{e9}",
            "a\u{7f}b",
        ];
        for value in bad_values {
            assert!(!header_fits("X-One", value), "{value:?}");
        }
    }

    #[test]
    fn own_headers_of_a_request_are_refused() {
        let own = [
            "Host",
            "User-Agent",
            "Content-Length",
            "Transfer-Encoding",
            "Connection",
            "Cookie",
        ];
        for name in own {
            assert!(!header_fits(name, "v"), "{name}");
            assert!(!header_fits(&name.to_ascii_lowercase(), "v"), "{name}");
            assert!(!header_fits(&name.to_ascii_uppercase(), "v"), "{name}");
        }
    }

    #[test]
    fn a_status_has_three_digits() {
        for number in [100, 200, 204, 302, 404, 599, 999] {
            assert_eq!(status_number(number), u16::try_from(number).ok());
        }
        for number in [0, 1, 99, 1000, 65_535, 65_536, 65_736, u32::MAX] {
            assert_eq!(status_number(number), None, "{number}");
        }
    }

    #[test]
    fn headers_are_written_one_to_a_line() {
        assert_eq!(header_lines(&[]), "");
        assert_eq!(header_lines(&[("X-One", "1")]), "X-One: 1\r\n");
        let three = [("X-One", "1"), ("X-Empty", ""), ("X-Two", "a b: c")];
        assert_eq!(
            header_lines(&three),
            "X-One: 1\r\nX-Empty: \r\nX-Two: a b: c\r\n"
        );
    }

    #[test]
    fn the_agent_is_the_name_and_the_version() {
        assert_eq!(AGENT, format!("CCOmem/{}", env!("CARGO_PKG_VERSION")));
        assert!(!AGENT.contains(' '));
        for browser in ["Mozilla", "Chrome", "Safari", "Gecko", "Edg", "Trident"] {
            assert!(!AGENT.contains(browser), "{browser}");
        }
    }

    #[test]
    fn every_step_has_a_word_of_its_own() {
        let steps = [
            (Step::Prepare, "prepare"),
            (Step::Resolve, "resolve"),
            (Step::Connect, "connect"),
            (Step::Secure, "secure"),
            (Step::Send, "send"),
            (Step::Receive, "receive"),
            (Step::Body, "body"),
        ];
        for (step, word) in steps {
            assert_eq!(step.word(), word);
        }
    }

    #[test]
    fn an_error_says_in_words_what_happened() {
        let refused = HttpError::Failed {
            step: Step::Connect,
            error: Error::Windows {
                call: "WinHttpSendRequest",
                code: 12029,
            },
        };
        assert_eq!(
            refused.to_string(),
            "the request failed at the step \"connect\": WinHttpSendRequest gave the error 12029"
        );
        let odd = HttpError::Failed {
            step: Step::Receive,
            error: Error::Answer {
                call: "WinHttpQueryHeaders",
            },
        };
        assert_eq!(
            odd.to_string(),
            "the request failed at the step \"receive\": \
             WinHttpQueryHeaders answered in a form it does not promise"
        );
        assert_eq!(
            HttpError::Input { part: "header" }.to_string(),
            "the request was not made: its header cannot be sent as given"
        );
        assert_eq!(
            HttpError::TooLarge.to_string(),
            "too large: the body of the answer is over the limit"
        );
    }

    #[test]
    fn an_error_holds_no_part_of_a_request() {
        // A value that is `'static` borrows nothing from what was passed in,
        // and one that is `Copy` owns no text of its own. So an error has no
        // place for a path or for the value of a header.
        fn holds_only_fixed_words<T: Copy + 'static>() {}
        holds_only_fixed_words::<HttpError>();
    }

    #[test]
    fn no_flag_that_ignores_a_certificate() {
        // The two names are put together here, so that this test does not
        // hold them itself.
        let source = include_str!("http.rs");
        for (start, end) in [("SECURITY_FLAG_", "IGNORE"), ("OPTION_SECURITY_", "FLAGS")] {
            let name = format!("{start}{end}");
            assert!(!source.contains(&name), "{name}");
        }
        // That the search can find a name at all.
        assert!(source.contains(&format!("{}{}", "WINHTTP_FLAG_", "SECURE")));
    }
}
