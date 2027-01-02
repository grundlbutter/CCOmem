//! The app's real way to send a request, against a small HTTP server that
//! each test starts on 127.0.0.1. The server notes what came and answers
//! what the test told it to.

use ccomem_app::address::{site_address, upload_address, Address, Site};
use ccomem_app::outside::Stop;
use ccomem_app::web::{Step, Web, WebError, WinHttp, WinHttpUntil};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What the server does with one connection.
enum Play {
    /// Reads one request, sends these bytes, and closes.
    Answer(Vec<u8>),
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
        Server::start_on("127.0.0.1:0", plays).unwrap()
    }

    fn start_on(place: &str, plays: Vec<Play>) -> std::io::Result<Server> {
        let listener = TcpListener::bind(place)?;
        let port = listener.local_addr()?.port();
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

    /// This server as a site that is developed on this PC, at `path`.
    fn site(&self, path: &str) -> Site {
        site_address(&format!("http://127.0.0.1:{}{path}", self.port)).unwrap()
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

/// Waits for the next bytes of a connection. Empty when the client closed
/// it, and `None` when the server is told to stop or a minute went by.
fn read_some(stream: &mut TcpStream, stop: &AtomicBool) -> Option<Vec<u8>> {
    let started = Instant::now();
    let mut bytes = [0u8; 16 * 1024];
    while !stop.load(Ordering::Relaxed) && started.elapsed() < Duration::from_secs(60) {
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
struct Got {
    /// The first line, without its line end.
    line: String,
    /// The headers, each name as it was written.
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
                let (name, value) = header.split_once(": ").unwrap();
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
}

/// An answer with this status line and body, and the body's length in its head.
fn answer(status: &str, body: &[u8]) -> Play {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    let mut bytes = head.into_bytes();
    bytes.extend_from_slice(body);
    Play::Answer(bytes)
}

/// Sends a request with no header and no body through the real web.
fn get(address: &Address) -> Result<(u16, Vec<u8>), WebError> {
    WinHttp.send("GET", address, &[], b"")
}

#[test]
fn a_get_reaches_the_site_and_is_answered() {
    let found = br#"{"format":1,"name":"Example","upload":"https://upload.example.com"}"#;
    let server = Server::start(vec![answer("200 OK", found)]);
    let address = server.site("").at("/.well-known/ccomem.json").unwrap();
    let headers = [("Accept", "application/json")];
    let got = WinHttp.send("GET", &address, &headers, b"");
    assert_eq!(got, Ok((200, found.to_vec())));
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].line, "GET /.well-known/ccomem.json HTTP/1.1");
    let host = format!("127.0.0.1:{}", server.port);
    assert_eq!(requests[0].header("Host"), [host.as_str()]);
    assert_eq!(requests[0].header("Accept"), ["application/json"]);
    // The program says honestly what it is.
    let agent = format!("CCOmem/{}", ccomem_app::version());
    assert_eq!(requests[0].header("User-Agent"), [agent.as_str()]);
    assert_eq!(requests[0].body, b"");
}

#[test]
fn a_site_at_a_path_is_asked_under_it() {
    let server = Server::start(vec![answer("200 OK", b"{}")]);
    let address = server.site("/dev/").at("/.well-known/ccomem.json").unwrap();
    assert_eq!(get(&address), Ok((200, b"{}".to_vec())));
    assert_eq!(
        server.requests()[0].line,
        "GET /dev/.well-known/ccomem.json HTTP/1.1"
    );
}

#[test]
fn a_post_reaches_the_upload_door_whole() {
    // A door that says no. That is an answer too, and it comes back whole.
    let refusal = br#"{"ok":false,"error":"clock","now":1798700000}"#;
    let server = Server::start(vec![answer("401 Unauthorized", refusal)]);
    let site = server.site("");
    let named = format!("http://127.0.0.1:{}", server.port);
    let door = upload_address(&named, &site).unwrap();
    let address = door.at("/v1/batch").unwrap();
    let headers = [
        ("Content-Type", "application/json"),
        ("X-CCOmem-Key", "made-up-key-id"),
        ("X-CCOmem-Time", "1798700000"),
        ("X-CCOmem-Number", "1798700000123"),
        ("X-CCOmem-Body", "made-up-hash"),
        ("X-CCOmem-Sig", "made-up-signature"),
    ];
    let body = br#"{"format":1,"characters":[{"name":"Alpha"}]}"#;
    let got = WinHttp.send("POST", &address, &headers, body);
    assert_eq!(got, Ok((401, refusal.to_vec())));
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].line, "POST /v1/batch HTTP/1.1");
    for (name, value) in headers {
        assert_eq!(requests[0].header(name), [value], "{name}");
    }
    let length = body.len().to_string();
    assert_eq!(requests[0].header("Content-Length"), [length.as_str()]);
    assert_eq!(requests[0].body, body);
}

#[test]
fn this_pc_answers_under_its_three_names() {
    // The name, and where a server for it listens. "localhost" stands for
    // both of the addresses, and Windows tries one after the other.
    let names = [
        ("127.0.0.1", "127.0.0.1:0"),
        ("localhost", "127.0.0.1:0"),
        ("[::1]", "[::1]:0"),
    ];
    for (host, place) in names {
        // Not every PC has the address [::1]. Where it is missing there is nothing to ask.
        let Ok(server) = Server::start_on(place, vec![answer("200 OK", b"here")]) else {
            eprintln!("this PC has no {place}, so no request went to {host}");
            continue;
        };
        let named = format!("http://{host}:{}", server.port);
        let site = site_address(&named).unwrap();
        let door = upload_address(&named, &site).unwrap();
        let got = WinHttp.send("POST", &door.at("/v1/batch").unwrap(), &[], b"{}");
        assert_eq!(got, Ok((200, b"here".to_vec())), "{host}");
        // The host that the server saw is here the host line that gets signed.
        let requests = server.requests();
        assert_eq!(requests.len(), 1, "{host}");
        let host_line = door.host_line();
        assert_eq!(requests[0].header("Host"), [host_line.as_str()], "{host}");
    }
}

#[test]
fn an_https_address_is_spoken_to_in_tls() {
    // The server is no TLS server. It only notes how the client starts, and
    // closes. Windows may then try again, so the server does this many times.
    let server = Server::start((0..4).map(|_| Play::Peek).collect());
    let site = site_address(&format!("https://127.0.0.1:{}", server.port)).unwrap();
    let address = site.at("/.well-known/ccomem.json").unwrap();
    assert!(address.secure());
    let got = get(&address);
    assert!(matches!(got, Err(WebError::Failed { .. })), "{got:?}");
    let came = server.came();
    assert!(!came.is_empty());
    for first in came {
        // A TLS connection starts with a record of the kind "handshake".
        assert_eq!(first[..2], [0x16, 0x03]);
        for plain in ["GET", "HTTP/1.1", "well-known", "CCOmem"] {
            let found = first.windows(plain.len()).any(|w| w == plain.as_bytes());
            assert!(!found, "{plain} was sent in the open");
        }
    }
}

#[test]
fn a_closed_port_is_a_failed_connect_step() {
    // The far end of a connection of this test: a port on which nothing
    // listens, and which Windows gives to nobody else meanwhile.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let far_end = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let port = far_end.local_addr().unwrap().port();
    let site = site_address(&format!("http://127.0.0.1:{port}")).unwrap();
    let got = get(&site.at("/.well-known/ccomem.json").unwrap());
    // 12029 is the number of WinHTTP for "cannot connect".
    let expected = WebError::Failed {
        step: Step::Connect,
        code: 12029,
    };
    assert_eq!(got, Err(expected));
}

#[test]
fn an_answer_over_64_kib_is_too_large() {
    let most = vec![b'x'; 64 * 1024];
    let over = vec![b'x'; 64 * 1024 + 1];
    let server = Server::start(vec![answer("200 OK", &most), answer("200 OK", &over)]);
    let address = server.site("").at("/v1/builds.json").unwrap();
    assert_eq!(get(&address).map(|(_, body)| body.len()), Ok(64 * 1024));
    assert_eq!(get(&address), Err(WebError::TooLarge));
}

#[test]
fn what_cannot_be_sent_is_not_sent() {
    let server = Server::start(vec![answer("200 OK", b"")]);
    let address = server.site("").at("/v1/batch").unwrap();
    let split = [("X-One", "1\r\nX-More: 1")];
    assert_eq!(
        WinHttp.send("get", &address, &[], b""),
        Err(WebError::NotSent)
    );
    assert_eq!(
        WinHttp.send("POST", &address, &split, b"{}"),
        Err(WebError::NotSent)
    );
    assert_eq!(server.came().len(), 0);
    // The server is there, and counts.
    assert_eq!(get(&address), Ok((200, Vec::new())));
    assert_eq!(server.came().len(), 1);
}

/// Somebody who wants the program to end after a moment.
struct Soon(Instant);

impl Stop for Soon {
    fn asked(&self) -> bool {
        self.0.elapsed() > Duration::from_millis(300)
    }
}

#[test]
fn a_stop_ends_the_wait_for_an_answer() {
    // Windows takes the connection, and nobody ever answers on it.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let site = site_address(&format!("http://127.0.0.1:{port}")).unwrap();
    let soon = Soon(Instant::now());
    let answer = WinHttpUntil(&soon).send("GET", &site.at("/quiet").unwrap(), &[], b"");
    assert_eq!(answer, Err(WebError::Stopped));
    assert!(soon.0.elapsed() < Duration::from_secs(5));
}

/// Somebody gave up a while ago, and the site has to hear of it all the same.
#[test]
fn the_end_of_a_link_is_sent_after_a_stop() {
    struct Now;
    impl Stop for Now {
        fn asked(&self) -> bool {
            true
        }
    }
    let server = Server::start(vec![answer("200 OK", b"{}")]);
    let site = site_address(&format!("http://127.0.0.1:{}", server.port)).unwrap();
    let to = site.at("/end").unwrap();
    let web = WinHttpUntil(&Now);
    assert_eq!(web.send("POST", &to, &[], b"{}"), Err(WebError::Stopped));
    let told = web.send_to_the_end("POST", &to, &[], b"{}");
    assert_eq!(told, Ok((200, b"{}".to_vec())));
}
