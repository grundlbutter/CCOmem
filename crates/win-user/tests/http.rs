//! `request` against a small HTTP server that each test starts on 127.0.0.1.
//! The server notes what came and answers what the test told it to, so a
//! test sees both ends of a request.

use ccomem_win_user::{request, Address, Error, HttpError, Limits, Response, Step};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_CANNOT_CONNECT, ERROR_WINHTTP_INVALID_SERVER_RESPONSE, ERROR_WINHTTP_TIMEOUT,
};

/// What the server does with one connection.
enum Play {
    /// Reads one request, sends these bytes, and closes.
    Answer(Vec<u8>),
    /// Reads one request, sends these bytes, and then says nothing more for
    /// as long as the client stays.
    Stall(Vec<u8>),
    /// Notes the first bytes that come, whatever they are, and closes.
    Peek,
}

/// A server on a port of 127.0.0.1 that Windows picked. It runs in one
/// thread and takes one connection after the other. Dropping it ends the
/// thread and closes the port, also when the test fails.
struct Server {
    port: u16,
    came: Arc<Mutex<Vec<Vec<u8>>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Starts a server that treats its connections as `plays` says, in
    /// order. A connection past the last play is read and closed.
    fn start(plays: Vec<Play>) -> Server {
        Server::start_with(|_| plays)
    }

    /// The same, for plays that name the server's own port.
    fn start_with(plays: impl FnOnce(u16) -> Vec<Play>) -> Server {
        Server::start_on("127.0.0.1:0", plays).unwrap()
    }

    fn start_on(place: &str, plays: impl FnOnce(u16) -> Vec<Play>) -> std::io::Result<Server> {
        let listener = TcpListener::bind(place)?;
        let port = listener.local_addr()?.port();
        let plays = plays(port);
        // The thread looks for the sign to stop between two connections.
        listener.set_nonblocking(true)?;
        let came = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (came, stop) = (Arc::clone(&came), Arc::clone(&stop));
            std::thread::spawn(move || serve(&listener, plays, &came, &stop))
        };
        Ok(Server {
            port,
            came,
            stop,
            thread: Some(thread),
        })
    }

    /// The bytes that came on each connection so far, in order.
    fn came(&self) -> Vec<Vec<u8>> {
        self.came.lock().unwrap().clone()
    }

    /// The connections so far, each read as one request.
    fn requests(&self) -> Vec<Got> {
        self.came().iter().map(|bytes| Got::read(bytes)).collect()
    }

    /// Where a request to this server goes.
    fn at<'a>(&self, path: &'a str) -> Address<'a> {
        Address {
            secure: false,
            host: "127.0.0.1",
            port: self.port,
            path,
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let ended = self.thread.take().map(JoinHandle::join);
        // A second panic would end the whole run, so a test that is failing already only prints.
        if matches!(ended, Some(Err(_))) && !std::thread::panicking() {
            panic!("the test server failed");
        }
    }
}

/// The server's one thread.
fn serve(listener: &TcpListener, plays: Vec<Play>, came: &Mutex<Vec<Vec<u8>>>, stop: &AtomicBool) {
    let mut plays = plays.into_iter();
    while !stop.load(Ordering::Relaxed) {
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            Err(error) => panic!("accept failed: {error}"),
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        match plays.next() {
            Some(Play::Answer(bytes)) => {
                came.lock().unwrap().push(read_request(&mut stream, stop));
                // A client that is gone already is no fault of the server.
                let _client_may_be_gone = stream.write_all(&bytes);
            }
            Some(Play::Stall(bytes)) => {
                came.lock().unwrap().push(read_request(&mut stream, stop));
                let _client_may_be_gone = stream.write_all(&bytes);
                while read_some(&mut stream, stop).is_some_and(|bytes| !bytes.is_empty()) {}
            }
            Some(Play::Peek) => {
                let mut first = read_some(&mut stream, stop).unwrap_or_default();
                // What was sent in one piece may come in two.
                let mut more = [0u8; 4096];
                while let Ok(count @ 1..) = stream.read(&mut more) {
                    first.extend_from_slice(&more[..count]);
                }
                came.lock().unwrap().push(first);
            }
            None => came.lock().unwrap().push(read_request(&mut stream, stop)),
        }
    }
}

/// How long the server waits for a client that says nothing. It is longer
/// than any test waits, so that it is always the client that gives up.
const PATIENCE: Duration = Duration::from_secs(60);

/// Waits for the next bytes of a connection. Empty when the client closed
/// it, and `None` when the server is told to stop or its patience ran out.
fn read_some(stream: &mut TcpStream, stop: &AtomicBool) -> Option<Vec<u8>> {
    let started = Instant::now();
    let mut bytes = [0u8; 16 * 1024];
    while !stop.load(Ordering::Relaxed) && started.elapsed() < PATIENCE {
        match stream.read(&mut bytes) {
            Ok(count) => return Some(bytes[..count].to_vec()),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return Some(Vec::new()),
        }
    }
    None
}

/// How long a request is when all of it has come: its head, and the body
/// that the head's Content-Length gives. `None` while the head is not whole.
fn whole_length(bytes: &[u8]) -> Option<usize> {
    let head = bytes.windows(4).position(|window| window == b"\r\n\r\n")? + 4;
    let body = String::from_utf8_lossy(&bytes[..head])
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .map_or(0, |(_, value)| value.trim().parse().unwrap());
    Some(head + body)
}

/// Reads one request from a connection, as far as it comes.
fn read_request(stream: &mut TcpStream, stop: &AtomicBool) -> Vec<u8> {
    let mut all = Vec::new();
    while whole_length(&all).is_none_or(|whole| all.len() < whole) {
        match read_some(stream, stop) {
            Some(bytes) if !bytes.is_empty() => all.extend_from_slice(&bytes),
            _ => break,
        }
    }
    all
}

/// One request as the server got it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Got {
    /// The first line, without its line end.
    line: String,
    /// The headers in the order they came, each name as it was written.
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Got {
    fn read(bytes: &[u8]) -> Got {
        let whole = whole_length(bytes).expect("the head of a request did not come whole");
        assert_eq!(bytes.len(), whole, "a request came with a wrong length");
        let head = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let text = std::str::from_utf8(&bytes[..head]).unwrap();
        let mut lines = text.split("\r\n");
        let line = lines.next().unwrap().to_owned();
        let headers = lines
            .map(|header| {
                let (name, value) = header.split_once(':').unwrap();
                // Windows writes one space after the colon. Any more would be part of the value.
                let value = value.strip_prefix(' ').unwrap();
                (name.to_owned(), value.to_owned())
            })
            .collect();
        Got {
            line,
            headers,
            body: bytes[head + 4..].to_vec(),
        }
    }

    /// The values of every header of this name, whatever case it is written in.
    fn header(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(written, _)| written.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
            .collect()
    }

    /// The headers in an order that does not depend on how Windows sorts them.
    fn sorted_headers(&self) -> Vec<(String, String)> {
        let mut headers = self.headers.clone();
        headers.sort();
        headers
    }
}

/// An answer with this status line and body, and the body's length in its head.
fn answer(status: &str, body: &[u8]) -> Play {
    answer_with(status, &[], body)
}

/// The same, with more header lines.
fn answer_with(status: &str, head: &[&str], body: &[u8]) -> Play {
    let mut bytes = format!("HTTP/1.1 {status}\r\n").into_bytes();
    for line in head {
        bytes.extend_from_slice(format!("{line}\r\n").as_bytes());
    }
    bytes.extend_from_slice(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
    bytes.extend_from_slice(body);
    Play::Answer(bytes)
}

/// The version that the workspace manifest declares, three folders up.
fn declared_version() -> &'static str {
    include_str!("../../../Cargo.toml")
        .lines()
        .filter_map(|line| line.trim().strip_prefix("version"))
        .find_map(|rest| rest.trim_start().strip_prefix('='))
        .map(|value| value.trim().trim_matches('"'))
        .unwrap()
}

/// The headers that every request carries without being asked, sorted.
/// With `more`, the headers that a test passed in.
fn headers_with(port: u16, more: &[(&str, &str)]) -> Vec<(String, String)> {
    let host = format!("127.0.0.1:{port}");
    let agent = format!("CCOmem/{}", declared_version());
    let mut headers = vec![
        (String::from("Connection"), String::from("Close")),
        (String::from("Host"), host),
        (String::from("User-Agent"), agent),
    ];
    for (name, value) in more {
        headers.push(((*name).to_owned(), (*value).to_owned()));
    }
    headers.sort();
    headers
}

fn defaults() -> Limits {
    Limits::default()
}

/// A failure that Windows reported for `call`.
fn failed(step: Step, call: &'static str, code: u32) -> HttpError {
    HttpError::Failed {
        step,
        error: Error::Windows { call, code },
    }
}

#[test]
fn a_get_arrives_exactly() {
    let server = Server::start(vec![answer("200 OK", b"fine")]);
    let headers = [
        ("X-One", "1"),
        ("Accept", "application/json"),
        // Two headers of one name are two lines.
        ("X-Twice", "first"),
        ("X-Twice", "second"),
    ];
    let path = "/some/path?x=1&y=2";
    let got = request("GET", &server.at(path), &headers, b"", &defaults());
    assert_eq!(
        got,
        Ok(Response {
            status: 200,
            body: b"fine".to_vec()
        })
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].line, "GET /some/path?x=1&y=2 HTTP/1.1");
    assert_eq!(
        requests[0].sorted_headers(),
        headers_with(server.port, &headers)
    );
    assert_eq!(requests[0].body, b"");
}

#[test]
fn a_post_arrives_exactly() {
    let server = Server::start(vec![answer("200 OK", br#"{"ok":true}"#)]);
    let body = br#"{"format":1,"characters":[]}"#;
    let headers = [
        ("Content-Type", "application/json"),
        ("X-CCOmem-Time", "1798700000"),
        ("Authorization", "Bearer made-up"),
        (
            "X-Text",
            "a b  c: d, e=f; \"g\" (h) <i> [j] {k} ~ \\ ^ ` | ' % # ? @ ! $ & * + /",
        ),
    ];
    let got = request("POST", &server.at("/v1/batch"), &headers, body, &defaults());
    assert_eq!(
        got,
        Ok(Response {
            status: 200,
            body: br#"{"ok":true}"#.to_vec()
        })
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].line, "POST /v1/batch HTTP/1.1");
    let length = body.len().to_string();
    let mut sent = headers.to_vec();
    sent.push(("Content-Length", &length));
    assert_eq!(
        requests[0].sorted_headers(),
        headers_with(server.port, &sent)
    );
    assert_eq!(requests[0].body, body);
}

#[test]
fn every_byte_of_a_body_arrives() {
    // Every value a byte can have, many times over: more than one packet holds.
    let body: Vec<u8> = (0..200_000u32).map(|at| (at % 251) as u8).collect();
    assert!((0..=250).all(|value| body.contains(&value)));
    let server = Server::start(vec![answer("200 OK", b"")]);
    let got = request("POST", &server.at("/long"), &[], &body, &defaults());
    assert_eq!(got.map(|answer| answer.status), Ok(200));
    let requests = server.requests();
    assert_eq!(requests[0].header("Content-Length"), ["200000"]);
    assert!(requests[0].body == body, "the body did not arrive as sent");
}

#[test]
fn a_path_arrives_as_it_is_written() {
    // Every kind of character that a path and a query may hold.
    let paths = [
        "/",
        "/.well-known/ccomem.json",
        "/a-b._~c/AZaz09",
        "/sub!$&'()*+,;=:@x",
        "/escaped%20and%2F%2e%2E",
        "/a/%2e%2e/b/%2E/c",
        "/..a/b../.c./...",
        "/double//slash/",
        "/q?a=1&b=2&c=/../d&e=./f?g",
    ];
    let server = Server::start(paths.iter().map(|_| answer("200 OK", b"")).collect());
    for path in paths {
        let got = request("GET", &server.at(path), &[], b"", &defaults());
        assert_eq!(got.map(|answer| answer.status), Ok(200), "{path}");
    }
    let lines: Vec<String> = server.requests().into_iter().map(|got| got.line).collect();
    let expected: Vec<String> = paths
        .iter()
        .map(|path| format!("GET {path} HTTP/1.1"))
        .collect();
    assert_eq!(lines, expected);
}

#[test]
fn the_status_and_the_body_come_back() {
    let every_byte: Vec<u8> = (0..=255).collect();
    let cases: [(&str, u16, &[u8]); 12] = [
        ("200 OK", 200, b"fine"),
        ("200 OK", 200, &every_byte),
        ("200 OK", 200, b""),
        ("201 Created", 201, b"made"),
        (
            "400 Bad Request",
            400,
            br#"{"ok":false,"error":"bad-request"}"#,
        ),
        ("401 Unauthorized", 401, br#"{"ok":false,"error":"clock"}"#),
        ("403 Forbidden", 403, b"no"),
        ("404 Not Found", 404, b"<html>nothing here</html>"),
        ("409 Conflict", 409, b"again"),
        ("429 Too Many Requests", 429, b"slower"),
        ("503 Service Unavailable", 503, b"later"),
        ("599 Made Up", 599, b"odd"),
    ];
    let plays = cases
        .iter()
        .map(|(status, _, body)| answer(status, body))
        .collect();
    let server = Server::start(plays);
    for (line, status, body) in cases {
        let got = request("GET", &server.at("/"), &[], b"", &defaults());
        let expected = Response {
            status,
            body: body.to_vec(),
        };
        assert_eq!(got, Ok(expected), "{line}");
    }
    assert_eq!(server.came().len(), cases.len());
}

#[test]
fn a_missing_body_is_an_empty_body() {
    let server = Server::start(vec![
        Play::Answer(b"HTTP/1.1 204 No Content\r\n\r\n".to_vec()),
        Play::Answer(b"HTTP/1.1 304 Not Modified\r\n\r\n".to_vec()),
    ]);
    for status in [204, 304] {
        let got = request("GET", &server.at("/"), &[], b"", &defaults());
        assert_eq!(
            got,
            Ok(Response {
                status,
                body: Vec::new()
            })
        );
    }
}

#[test]
fn a_body_in_pieces_is_read_whole() {
    let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
        5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
    let to_the_end = b"HTTP/1.1 200 OK\r\n\r\nuntil the connection closes";
    let server = Server::start(vec![
        Play::Answer(chunked.to_vec()),
        Play::Answer(to_the_end.to_vec()),
    ]);
    let body = |got: Result<Response, HttpError>| got.map(|answer| answer.body);
    let first = request("GET", &server.at("/"), &[], b"", &defaults());
    assert_eq!(body(first), Ok(b"hello world".to_vec()));
    let second = request("GET", &server.at("/"), &[], b"", &defaults());
    assert_eq!(body(second), Ok(b"until the connection closes".to_vec()));
}

#[test]
fn the_length_of_the_body_is_sent() {
    let server = Server::start((0..5).map(|_| answer("200 OK", b"")).collect());
    let cases: [(&str, &[u8], &[&str]); 5] = [
        ("POST", b"", &["0"]),
        ("POST", b"x", &["1"]),
        ("POST", b"{}", &["2"]),
        ("PUT", &[0u8; 70_000], &["70000"]),
        // A request that has no body and needs none says nothing of a length.
        ("GET", b"", &[]),
    ];
    for (method, body, _) in cases {
        let got = request(method, &server.at("/"), &[], body, &defaults());
        assert_eq!(got.map(|answer| answer.status), Ok(200));
    }
    let requests = server.requests();
    assert_eq!(requests.len(), cases.len());
    for (got, (method, body, length)) in requests.iter().zip(cases) {
        assert!(got.line.starts_with(method));
        assert_eq!(got.header("Content-Length"), length, "{method}");
        assert_eq!(got.body, body, "{method}");
        // The length is said in one way only.
        assert_eq!(got.header("Transfer-Encoding"), [""; 0]);
    }
}

#[test]
fn a_body_up_to_the_limit_is_read() {
    let limit = defaults().max_body;
    assert_eq!(limit, 64 * 1024);
    let at_the_limit: Vec<u8> = (0..limit).map(|at| (at % 253) as u8).collect();
    let server = Server::start(vec![answer("200 OK", &at_the_limit)]);
    let got = request("GET", &server.at("/"), &[], b"", &defaults()).unwrap();
    assert_eq!(got.status, 200);
    assert!(got.body == at_the_limit, "the body did not come back whole");
}

#[test]
fn one_byte_over_the_limit_is_too_large() {
    let over = vec![b'x'; defaults().max_body + 1];
    let server = Server::start(vec![answer("200 OK", &over)]);
    let got = request("GET", &server.at("/"), &[], b"", &defaults());
    assert_eq!(got, Err(HttpError::TooLarge));
}

#[test]
fn the_limit_is_the_one_that_was_given() {
    for max_body in [0, 1, 10, 9_000, 100_000] {
        let limits = Limits {
            max_body,
            ..defaults()
        };
        let fits = vec![b'x'; max_body];
        let over = vec![b'x'; max_body + 1];
        let server = Server::start(vec![answer("200 OK", &fits), answer("200 OK", &over)]);
        let got = request("GET", &server.at("/"), &[], b"", &limits);
        assert_eq!(got.map(|answer| answer.body.len()), Ok(max_body));
        let got = request("GET", &server.at("/"), &[], b"", &limits);
        assert_eq!(got, Err(HttpError::TooLarge), "a limit of {max_body}");
    }
}

#[test]
fn a_body_of_unknown_length_is_limited_too() {
    // Neither answer says how long it is: one comes in pieces, one runs
    // until the connection closes.
    let mut chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    for _ in 0..100 {
        chunked.extend_from_slice(b"400\r\n");
        chunked.extend_from_slice(&[b'x'; 0x400]);
        chunked.extend_from_slice(b"\r\n");
    }
    chunked.extend_from_slice(b"0\r\n\r\n");
    let mut to_the_end = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
    to_the_end.extend_from_slice(&[b'x'; 100_000]);
    let server = Server::start(vec![Play::Answer(chunked), Play::Answer(to_the_end)]);
    for _ in 0..2 {
        let got = request("GET", &server.at("/"), &[], b"", &defaults());
        assert_eq!(got, Err(HttpError::TooLarge));
    }
}

#[test]
fn a_redirect_is_returned_and_not_followed() {
    let statuses = [
        (301, "301 Moved Permanently"),
        (302, "302 Found"),
        (303, "303 See Other"),
        (307, "307 Temporary Redirect"),
        (308, "308 Permanent Redirect"),
    ];
    for (status, line) in statuses {
        // The last two answers are what a client that follows would get.
        let server = Server::start_with(|port| {
            let elsewhere = format!("Location: http://127.0.0.1:{port}/elsewhere");
            vec![
                answer_with(line, &[&elsewhere], b"moved"),
                answer_with(line, &[&elsewhere], b"moved"),
                answer("200 OK", b"followed"),
                answer("200 OK", b"followed"),
            ]
        });
        for (before, method) in ["GET", "POST"].into_iter().enumerate() {
            let got = request(method, &server.at("/start"), &[], b"", &defaults());
            let expected = Response {
                status,
                body: b"moved".to_vec(),
            };
            assert_eq!(got, Ok(expected), "{method} {line}");
            // Following happens inside the call, so by now it would have happened.
            assert_eq!(server.came().len(), before + 1, "{method} {line}");
        }
        let lines: Vec<String> = server.requests().into_iter().map(|got| got.line).collect();
        assert_eq!(lines, ["GET /start HTTP/1.1", "POST /start HTTP/1.1"]);
    }
}

#[test]
fn a_relative_redirect_is_not_followed() {
    let server = Server::start(vec![
        answer_with("302 Found", &["Location: /elsewhere"], b"moved"),
        answer("200 OK", b"followed"),
    ]);
    let got = request("POST", &server.at("/start"), &[], b"{}", &defaults());
    assert_eq!(got.map(|answer| answer.status), Ok(302));
    assert_eq!(server.came().len(), 1);
}

#[test]
fn a_silent_server_hits_the_receive_limit() {
    let server = Server::start(vec![Play::Stall(Vec::new())]);
    let limits = Limits {
        receive: Duration::from_millis(200),
        ..defaults()
    };
    let started = Instant::now();
    let got = request("GET", &server.at("/quiet"), &[], b"", &limits);
    let took = started.elapsed();
    let refused = got.unwrap_err();
    assert_eq!(
        refused,
        failed(
            Step::Receive,
            "WinHttpReceiveResponse",
            ERROR_WINHTTP_TIMEOUT
        )
    );
    assert!(took >= limits.receive, "gave up after {took:?}");
    // Windows looks at its limits only every few seconds. It still gave up
    // long before the 30 seconds that are the limit when none is given.
    assert!(took < Duration::from_secs(20), "gave up after {took:?}");
    assert_eq!(defaults().receive, Duration::from_secs(30));
    // The request itself had arrived, once.
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].line, "GET /quiet HTTP/1.1");
}

#[test]
fn a_stalled_body_hits_the_receive_limit() {
    let begun = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nonly ten b";
    let server = Server::start(vec![Play::Stall(begun.to_vec())]);
    let limits = Limits {
        receive: Duration::from_millis(200),
        ..defaults()
    };
    let started = Instant::now();
    let got = request("GET", &server.at("/"), &[], b"", &limits);
    let took = started.elapsed();
    let refused = got.unwrap_err();
    assert_eq!(
        refused,
        failed(Step::Body, "WinHttpReadData", ERROR_WINHTTP_TIMEOUT)
    );
    assert!(took >= limits.receive, "gave up after {took:?}");
    assert!(took < Duration::from_secs(20), "gave up after {took:?}");
}

/// A port of 127.0.0.1 on which nothing listens. It is the far end of a
/// connection that this value keeps open, so Windows gives the port to no
/// server of another test meanwhile.
struct ClosedPort {
    port: u16,
    _listener: TcpListener,
    _far_end: TcpStream,
}

fn closed_port() -> ClosedPort {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let far_end = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    ClosedPort {
        port: far_end.local_addr().unwrap().port(),
        _listener: listener,
        _far_end: far_end,
    }
}

#[test]
fn a_closed_port_is_a_connect_error() {
    let closed = closed_port();
    let address = Address {
        secure: false,
        host: "127.0.0.1",
        port: closed.port,
        path: "/",
    };
    let got = request("GET", &address, &[], b"", &defaults());
    assert_eq!(
        got,
        Err(failed(
            Step::Connect,
            "WinHttpSendRequest",
            ERROR_WINHTTP_CANNOT_CONNECT
        ))
    );
}

#[test]
fn the_user_agent_is_exact() {
    let server = Server::start(vec![answer("200 OK", b""), answer("200 OK", b"")]);
    request("GET", &server.at("/"), &[], b"", &defaults()).unwrap();
    request("POST", &server.at("/"), &[], b"{}", &defaults()).unwrap();
    let agent = format!("CCOmem/{}", declared_version());
    // The version is numbers with dots, so the agent is the name, a slash and those.
    assert!(declared_version()
        .split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())));
    for got in server.requests() {
        assert_eq!(got.header("User-Agent"), [agent.as_str()]);
    }
}

#[test]
fn no_cookie_is_sent_back() {
    let cookies = [
        "Set-Cookie: session=made-up; Path=/",
        "Set-Cookie: other=1; Max-Age=3600",
    ];
    let server = Server::start(vec![
        answer_with("200 OK", &cookies, b"first"),
        answer("200 OK", b"second"),
    ]);
    let first = request("GET", &server.at("/same"), &[], b"", &defaults());
    assert_eq!(first.map(|answer| answer.body), Ok(b"first".to_vec()));
    let second = request("GET", &server.at("/same"), &[], b"", &defaults());
    assert_eq!(second.map(|answer| answer.body), Ok(b"second".to_vec()));
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    for got in &requests {
        assert_eq!(got.header("Cookie"), [""; 0]);
        assert_eq!(got.sorted_headers(), headers_with(server.port, &[]));
    }
}

#[test]
fn no_windows_sign_in_is_sent() {
    // An answer that asks for the kind of sign-in that Windows can do by
    // itself, with the name and password of the person at the PC.
    let asks = ["WWW-Authenticate: Negotiate", "WWW-Authenticate: NTLM"];
    let server = Server::start(vec![
        answer_with("401 Unauthorized", &asks, b"who are you"),
        answer("200 OK", b"signed in"),
    ]);
    let got = request("GET", &server.at("/guarded"), &[], b"", &defaults());
    let expected = Response {
        status: 401,
        body: b"who are you".to_vec(),
    };
    assert_eq!(got, Ok(expected));
    // A sign-in would be a second request, made inside the call.
    assert_eq!(server.came().len(), 1);
}

#[test]
fn a_request_goes_out_once() {
    // The server takes the request and closes without a word. Sending it
    // again would be a second connection.
    let server = Server::start(vec![Play::Answer(Vec::new())]);
    let got = request("POST", &server.at("/v1/batch"), &[], b"{}", &defaults());
    assert_eq!(
        got,
        Err(failed(
            Step::Receive,
            "WinHttpReceiveResponse",
            ERROR_WINHTTP_INVALID_SERVER_RESPONSE
        ))
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].body, b"{}");
}

#[test]
fn what_is_no_http_answer_is_an_error() {
    let answers: [&[u8]; 12] = [
        b"\r\n\r\n",
        b"hello\r\n\r\n",
        b"200 OK\r\n\r\n",
        b"<html>200</html>",
        b"HTTP/1.1\r\n\r\n",
        b"HTTP/1.1 \r\n\r\n",
        b"HTTP/1.1 OK\r\n\r\n",
        // A status has three digits.
        b"HTTP/1.1 0 Zero\r\n\r\n",
        b"HTTP/1.1 99 Low\r\n\r\n",
        b"HTTP/1.1 1000 High\r\n\r\n",
        // How a TLS server says no, and bytes that are no text at all.
        b"\x15\x03\x03\x00\x02\x02\x28",
        b"\x00\xff\xfe\x00\r\n\r\n\x00",
    ];
    let plays = answers
        .iter()
        .map(|bytes| Play::Answer(bytes.to_vec()))
        .collect();
    let server = Server::start(plays);
    for bytes in answers {
        let got = request("GET", &server.at("/"), &[], b"", &defaults());
        // The server may answer before it has read the whole request. Windows then finds out
        // while it still sends.
        let refused = matches!(
            got,
            Err(HttpError::Failed {
                step: Step::Send | Step::Receive,
                ..
            })
        );
        assert!(refused, "{:?} gave {got:?}", String::from_utf8_lossy(bytes));
    }
    assert_eq!(server.came().len(), answers.len());
}

#[test]
fn an_unusual_answer_is_read_as_it_says() {
    let cases: [(&[u8], u16, &[u8]); 5] = [
        // An answer in the older form of HTTP, which ends where the connection ends.
        (b"HTTP/1.0 200 OK\r\n\r\nold", 200, b"old"),
        // "Go on" is no answer yet. The one after it is.
        (
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
            200,
            b"ok",
        ),
        // A body that is said to be packed is passed on as it came.
        (
            b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 3\r\n\r\nabc",
            200,
            b"abc",
        ),
        // What comes after the length that the answer gave is not part of it.
        (
            b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcdef",
            200,
            b"abc",
        ),
        (
            b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 4\r\n\r\noops",
            500,
            b"oops",
        ),
    ];
    let plays = cases
        .iter()
        .map(|(bytes, _, _)| Play::Answer(bytes.to_vec()))
        .collect();
    let server = Server::start(plays);
    for (bytes, status, body) in cases {
        let got = request("GET", &server.at("/"), &[], b"", &defaults());
        let expected = Response {
            status,
            body: body.to_vec(),
        };
        assert_eq!(got, Ok(expected), "{:?}", String::from_utf8_lossy(bytes));
    }
}

#[test]
fn a_body_cut_short_is_only_what_came() {
    let cut = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\ncut short";
    let server = Server::start(vec![Play::Answer(cut.to_vec())]);
    // Windows may say that the rest is missing, or say nothing. It never
    // makes a rest up.
    match request("GET", &server.at("/"), &[], b"", &defaults()) {
        Ok(answer) => assert_eq!((answer.status, answer.body), (200, b"cut short".to_vec())),
        Err(error) => assert!(
            matches!(
                error,
                HttpError::Failed {
                    step: Step::Body,
                    ..
                }
            ),
            "{error:?}"
        ),
    }
}

#[test]
fn an_answer_at_the_edge_keeps_its_form() {
    // Answers at the edge of what HTTP allows. Windows may read one of them
    // or refuse it. Whichever it does, nothing breaks, a status has three
    // digits, and a body is within the limit.
    let answers: [&[u8]; 19] = [
        // A plain one, so that at least one answer is read.
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
        b"HTTP/1.1 200\r\n\r\n",
        b"HTTP/1.1 200 \r\n\r\n",
        b"HTTP/1.1 999 Top\r\nContent-Length: 0\r\n\r\n",
        b"HTTP/1.1 101 Switching Protocols\r\n\r\n",
        b"HTTP/1.1 99999 Higher\r\n\r\n",
        b"HTTP/1.1 4294967496 Wraps To 200\r\n\r\n",
        b"HTTP/1.1 -200 Minus\r\n\r\n",
        b"HTTP/1.1 2x0 Mixed\r\n\r\n",
        b"HTTP/9.9 200 OK\r\n\r\n",
        b"HTP/1.1 200 OK\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nContent-Length: -5\r\n\r\nhello",
        b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999999999999\r\n\r\nhello",
        b"HTTP/1.1 200 OK\r\nContent-Length: 5",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nhello\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel",
        b"HTTP/1.1 200 OK\r\nX-Long: a\r\n b\r\nContent-Length: 0\r\n\r\n",
        b"HTTP/1.1 200 OK\nContent-Length: 2\n\nok",
    ];
    let limits = Limits {
        max_body: 16,
        ..defaults()
    };
    let plays = answers
        .iter()
        .map(|bytes| Play::Answer(bytes.to_vec()))
        .collect();
    let server = Server::start(plays);
    let mut read = 0;
    for bytes in answers {
        if let Ok(answer) = request("GET", &server.at("/"), &[], b"", &limits) {
            let shown = String::from_utf8_lossy(bytes);
            assert!((100..=999).contains(&answer.status), "{shown:?}");
            assert!(answer.body.len() <= limits.max_body, "{shown:?}");
            read += 1;
        }
    }
    assert!((1..answers.len()).contains(&read), "{read} were read");
}

/// The TLS versions that a client's first message names, oldest first.
/// The message's own version field is the newest one the client takes when
/// there is no list, and a list names every version it takes.
fn offered_versions(hello: &[u8]) -> Vec<u16> {
    let number = |at: usize| usize::from(u16::from_be_bytes([hello[at], hello[at + 1]]));
    // A record of the kind "handshake", holding a message of the kind "client hello".
    assert_eq!((hello[0], hello[1], hello[5]), (0x16, 0x03, 0x01));
    let mut versions = vec![number(9) as u16];
    // Past the two heads, the version and 32 random bytes come three lists of varying length.
    let mut at = 43;
    at += 1 + usize::from(hello[at]);
    at += 2 + number(at);
    at += 1 + usize::from(hello[at]);
    let end = at + 2 + number(at);
    at += 2;
    while at < end {
        let (kind, length) = (number(at), number(at + 2));
        // Number 43 is the list of versions.
        if kind == 43 {
            let list = &hello[at + 5..at + 5 + usize::from(hello[at + 4])];
            versions = list
                .chunks(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect();
        }
        at += 4 + length;
    }
    versions.sort_unstable();
    versions
}

#[test]
fn https_speaks_tls_1_2_or_newer_only() {
    // The server is no TLS server. It only notes how the client starts, and
    // closes. Windows may then try again, so the server does this many times.
    let server = Server::start((0..4).map(|_| Play::Peek).collect());
    let address = Address {
        secure: true,
        ..server.at("/made-up-path")
    };
    let headers = [("X-Made-Up", "made-up-value")];
    let got = request("POST", &address, &headers, b"made-up-body", &defaults());
    // Which error number Windows gives for a server like this one is not
    // promised. That the request was never sent is what counts.
    let unsent = matches!(
        got,
        Err(HttpError::Failed {
            step: Step::Connect | Step::Secure | Step::Send,
            error: Error::Windows {
                call: "WinHttpSendRequest",
                ..
            },
        })
    );
    assert!(unsent, "{got:?}");
    let came = server.came();
    assert!(!came.is_empty());
    const TLS_1_2: u16 = 0x0303;
    const TLS_1_3: u16 = 0x0304;
    for first in &came {
        // Nothing of the request is readable in what was sent.
        for plain in ["made-up", "POST", "HTTP/1.1", "CCOmem"] {
            let found = first.windows(plain.len()).any(|w| w == plain.as_bytes());
            assert!(!found, "{plain} was sent in the open");
        }
        let versions = offered_versions(first);
        assert!(versions.contains(&TLS_1_2), "{versions:04x?}");
        assert!(
            versions.iter().all(|&v| v == TLS_1_2 || v == TLS_1_3),
            "{versions:04x?}"
        );
    }
}

#[test]
fn a_request_reaches_the_ipv6_loopback_too() {
    // Not every PC has this address. Where it is missing there is nothing to ask.
    let Ok(server) = Server::start_on("[::1]:0", |_| vec![answer("200 OK", b"six")]) else {
        eprintln!("this PC has no [::1], so the request to it was not made");
        return;
    };
    let address = Address {
        host: "[::1]",
        ..server.at("/six")
    };
    let got = request("GET", &address, &[], b"", &defaults());
    assert_eq!(got.map(|answer| answer.body), Ok(b"six".to_vec()));
    let host = format!("[::1]:{}", server.port);
    assert_eq!(server.requests()[0].header("Host"), [host.as_str()]);
}

#[test]
fn what_cannot_be_sent_reaches_no_server() {
    let server = Server::start(vec![answer("200 OK", b"")]);
    let fine = server.at("/fine");
    let input = |part| Err(HttpError::Input { part });
    let ask = |method: &str, address: &Address, headers: &[(&str, &str)]| {
        request(method, address, headers, b"", &defaults())
    };
    // Each of these would put a line of its own into the request.
    assert_eq!(
        ask("GET / HTTP/1.1\r\nX-More: 1", &fine, &[]),
        input("method")
    );
    let split_path = server.at("/a HTTP/1.1\r\nX-More: 1\r\n\r\nGET /b");
    assert_eq!(ask("GET", &split_path, &[]), input("address"));
    let split_host = Address {
        host: "127.0.0.1\r\nX-More: 1",
        ..fine
    };
    assert_eq!(ask("GET", &split_host, &[]), input("address"));
    assert_eq!(
        ask("GET", &fine, &[("X-One", "1\r\nX-More: 1")]),
        input("header")
    );
    assert_eq!(
        ask("GET", &fine, &[("X-One\r\nX-More", "1")]),
        input("header")
    );
    assert_eq!(
        ask("GET", &fine, &[("X-One: 1\r\nX-More", "1")]),
        input("header")
    );
    // These would replace what the request says about itself.
    assert_eq!(
        ask("GET", &fine, &[("User-Agent", "Mozilla/5.0")]),
        input("header")
    );
    assert_eq!(
        ask("GET", &fine, &[("Host", "example.com")]),
        input("header")
    );
    assert_eq!(
        ask("GET", &fine, &[("Content-Length", "99")]),
        input("header")
    );
    assert_eq!(ask("GET", &fine, &[("Cookie", "a=b")]), input("header"));
    // And one that is fine, to show that the server is there and counts.
    assert_eq!(ask("GET", &fine, &[]).map(|answer| answer.status), Ok(200));
    assert_eq!(server.came().len(), 1);
    assert_eq!(server.requests()[0].line, "GET /fine HTTP/1.1");
}

#[test]
fn an_error_holds_nothing_of_the_request() {
    let secret = "made-up-secret";
    let path = format!("/hook/{secret}");
    let headers = [("Authorization", secret)];
    let body = secret.as_bytes();
    let quick = Limits {
        receive: Duration::from_millis(200),
        max_body: 4,
        ..defaults()
    };
    let server = Server::start(vec![
        Play::Answer(Vec::new()),
        answer("200 OK", secret.as_bytes()),
        Play::Stall(Vec::new()),
    ]);
    let closed_port = closed_port();
    let closed = Address {
        port: closed_port.port,
        ..server.at(&path)
    };
    let unfit = format!("{path} with a space");
    let errors = [
        // No answer, an answer over the limit, and no answer in time.
        request("POST", &server.at(&path), &headers, body, &quick),
        request("POST", &server.at(&path), &headers, body, &quick),
        request("POST", &server.at(&path), &headers, body, &quick),
        request("POST", &closed, &headers, body, &quick),
        request("POST", &server.at(&unfit), &headers, body, &quick),
        request(
            "POST",
            &server.at(&path),
            &[("X-Bad\n", secret)],
            body,
            &quick,
        ),
        request(secret, &server.at(&path), &headers, body, &quick),
    ];
    let kinds: Vec<&str> = errors
        .iter()
        .map(|error| match error {
            Err(HttpError::Input { .. }) => "input",
            Err(HttpError::Failed { .. }) => "failed",
            Err(HttpError::TooLarge) => "too large",
            Err(HttpError::Stopped) => "stopped",
            Ok(_) => "an answer",
        })
        .collect();
    let expected = [
        "failed",
        "too large",
        "failed",
        "failed",
        "input",
        "input",
        "input",
    ];
    assert_eq!(kinds, expected);
    for error in errors {
        let error = error.unwrap_err();
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(!text.contains("made-up"), "{text}");
            assert!(!text.contains("hook"), "{text}");
        }
    }
}
