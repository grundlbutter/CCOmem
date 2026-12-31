//! The program's end of the hand-over (PROTOCOL 3.6): a listener on
//! `127.0.0.1` that takes one request, the one that brings the code from the
//! person's browser, and holds it open until the program knows where the
//! browser should go next.
//!
//! Everything on this PC can reach the port, web pages in a browser
//! included. So every request but the right one gets a bare 404, wrong
//! requests can neither end the attempt nor keep the right one waiting, and
//! nothing that came is ever shown or logged.

use crate::address::Page;
use crate::proto::code_normal;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The most bytes of one request that are read.
const REQUEST_MOST: usize = 8 * 1024;

/// The most header lines of one request.
const HEADERS_MOST: usize = 64;

/// The most connections that are looked after at one time. When one more
/// comes, the oldest is dropped.
const CONNECTIONS_MOST: usize = 64;

/// The most 404 answers in one second. A wrong request beyond that is closed
/// without an answer.
const REFUSALS_MOST: usize = 5;

/// How long the thread rests between two looks at its connections.
const REST: Duration = Duration::from_millis(5);

/// How long an answered connection is kept for the other side to close it.
/// Closing at once could take back the answer before it was read.
const LINGER: Duration = Duration::from_millis(500);

/// The page after a failed attempt. It is the same for every reason.
const FAILED_PAGE: &str = "<!doctype html><meta charset=\"utf-8\"><title>CCOmem</title>\
<p>Linking did not work. Look at the program.</p>";

/// How long the listener waits for what.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// For the right request, from the start.
    pub whole: Duration,
    /// For one request to come whole.
    pub request: Duration,
    /// For the program's answer to the request it holds.
    pub hold: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            whole: Duration::from_secs(5 * 60),
            request: Duration::from_secs(2),
            hold: Duration::from_secs(30),
        }
    }
}

/// What the browser gets for the request that was held open.
pub enum Answer {
    /// The way back: the browser goes on to this page of the site.
    GoTo(Page),
    /// The fixed page that says linking did not work.
    Failed,
}

/// What the listener's thread and the program both see.
#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    requests: AtomicU64,
    code: OnceLock<String>,
}

/// A listener that waits for the one hand-over. Dropping it closes the port.
pub struct Listener {
    port: u16,
    shared: Arc<Shared>,
    answer: Sender<Answer>,
    answered: Receiver<bool>,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    /// Listens on a port of `127.0.0.1` that Windows picks. `path` and
    /// `state` are the two values that the right request must bring.
    pub fn start(path: &str, state: &str, limits: Limits) -> std::io::Result<Listener> {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.set_nonblocking(true)?;
        let port = socket.local_addr()?.port();
        let shared = Arc::new(Shared::default());
        let (answer, answers) = channel();
        let (tell, answered) = channel();
        let work = Work {
            socket,
            wanted: Wanted {
                target: format!("/cb/{path}"),
                host: format!("127.0.0.1:{port}"),
                state: state.to_owned(),
            },
            limits,
            shared: Arc::clone(&shared),
            answers,
            tell,
            waiting: Vec::new(),
            closing: Vec::new(),
            refusals: Vec::new(),
        };
        let thread = std::thread::Builder::new().spawn(move || work.run())?;
        Ok(Listener {
            port,
            shared,
            answer,
            answered,
            thread: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// How many connections have sent anything so far.
    pub fn requests(&self) -> u64 {
        self.shared.requests.load(Ordering::Relaxed)
    }

    /// The code, once the right request has brought it.
    pub fn code(&self) -> Option<&str> {
        self.shared.code.get().map(String::as_str)
    }

    /// Answers the request that is held open, and ends the listener.
    /// `false` when no browser is waiting for the answer any more.
    pub fn answer(self, answer: Answer) -> bool {
        // The thread answers at once, or it has ended and nothing will come.
        self.answer.send(answer).is_ok() && self.answered.recv() == Ok(true)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _it_only_had_to_end = thread.join();
        }
    }
}

/// What the right request looks like.
struct Wanted {
    target: String,
    host: String,
    state: String,
}

/// Whether two texts are the same, in a time that says nothing of where they
/// differ.
fn same(one: &str, other: &str) -> bool {
    let differ = one
        .bytes()
        .zip(other.bytes())
        .fold(0, |differ, (a, b)| std::hint::black_box(differ | (a ^ b)));
    one.len() == other.len() && differ == 0
}

impl Wanted {
    /// The code in a request, if it is the right one.
    fn code(&self, request: &httparse::Request) -> Option<String> {
        if request.method != Some("GET") {
            return None;
        }
        let (path, query) = request.path?.split_once('?')?;
        if !same(path, &self.target) {
            return None;
        }
        let values = |name: &str| -> Vec<&[u8]> {
            let headers = request.headers.iter();
            headers
                .filter(|header| header.name.eq_ignore_ascii_case(name))
                .map(|header| header.value)
                .collect()
        };
        if values("Host") != [self.host.as_bytes()] {
            return None;
        }
        let (mode, dest) = (values("Sec-Fetch-Mode"), values("Sec-Fetch-Dest"));
        let any_fetch = request.headers.iter().any(|header| {
            let start = header.name.as_bytes().get(..10);
            start.is_some_and(|start| start.eq_ignore_ascii_case(b"sec-fetch-"))
        });
        let person_went_here = if any_fetch {
            mode == [b"navigate"] && dest == [b"document"]
        } else {
            values("Origin").is_empty() && values("Referer").is_empty()
        };
        if !person_went_here {
            return None;
        }
        // The two values, each once, and nothing else.
        let (first, second) = query.split_once('&')?;
        let (code, state) = match (first.strip_prefix("code="), second.strip_prefix("code=")) {
            (Some(code), None) => (code, second.strip_prefix("state=")?),
            (None, Some(code)) => (code, first.strip_prefix("state=")?),
            _ => return None,
        };
        let one_writing = code_normal(code).is_some_and(|normal| normal == code);
        (same(state, &self.state) && one_writing).then(|| code.to_owned())
    }
}

/// A connection whose request has not come whole yet.
struct Waiting {
    stream: TcpStream,
    since: Instant,
    bytes: Vec<u8>,
}

/// What came of looking at a connection once.
enum Look {
    /// The request is not whole yet.
    More,
    /// It is the right request, with this code.
    Right(String),
    /// It is a request, and not the right one.
    Wrong,
    /// The other side is gone.
    Gone,
}

impl Waiting {
    /// Reads what is there and judges it. `requests` counts the connections
    /// that have sent anything.
    fn look(&mut self, wanted: &Wanted, requests: &AtomicU64) -> Look {
        let mut piece = [0u8; 2048];
        loop {
            match self.stream.read(&mut piece) {
                Ok(0) => return Look::Gone,
                Ok(count) => {
                    if self.bytes.is_empty() {
                        requests.fetch_add(1, Ordering::Relaxed);
                    }
                    self.bytes.extend_from_slice(&piece[..count]);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Look::More,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Look::Gone,
            }
            if self.bytes.len() > REQUEST_MOST {
                return Look::Wrong;
            }
            let mut headers = [httparse::EMPTY_HEADER; HEADERS_MOST];
            let mut request = httparse::Request::new(&mut headers);
            match request.parse(&self.bytes) {
                Ok(httparse::Status::Partial) => {}
                Ok(httparse::Status::Complete(_)) => {
                    return wanted.code(&request).map_or(Look::Wrong, Look::Right)
                }
                Err(_) => return Look::Wrong,
            }
        }
    }
}

/// The bytes of an answer. Every answer closes the connection and may be
/// kept by nobody.
fn answer_bytes(status: &str, kind: &str, more: &str, body: &str) -> Vec<u8> {
    let length = body.len();
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {length}\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
         {more}Connection: close\r\n\r\n{body}"
    )
    .into_bytes()
}

fn held_answer(answer: &Answer) -> Vec<u8> {
    match answer {
        Answer::GoTo(page) => {
            let to = format!("Location: {}\r\n", page.address());
            answer_bytes("302 Found", "text/plain", &to, "Back to the site.\n")
        }
        Answer::Failed => answer_bytes(
            "200 OK",
            "text/html",
            "Content-Security-Policy: default-src 'none'\r\n",
            FAILED_PAGE,
        ),
    }
}

/// The listener's thread and all it owns.
struct Work {
    socket: TcpListener,
    wanted: Wanted,
    limits: Limits,
    shared: Arc<Shared>,
    answers: Receiver<Answer>,
    tell: Sender<bool>,
    waiting: Vec<Waiting>,
    /// Answered connections, each with the time it was answered.
    closing: Vec<(TcpStream, Instant)>,
    /// When the last 404 answers were given.
    refusals: Vec<Instant>,
}

impl Work {
    fn run(mut self) {
        let started = Instant::now();
        let mut held: Option<(TcpStream, Instant)> = None;
        while !self.shared.stop.load(Ordering::Relaxed) {
            self.accept();
            for (stream, code) in self.look() {
                if held.is_none() && self.shared.code.set(code).is_ok() {
                    held = Some((stream, Instant::now()));
                } else {
                    self.refuse(stream);
                }
            }
            self.let_go();
            match &held {
                Some((_, since)) => {
                    let answer = self.answers.try_recv().ok();
                    let asked = answer.is_some();
                    if asked || since.elapsed() >= self.limits.hold {
                        let answer = answer.unwrap_or(Answer::Failed);
                        if let Some((stream, _)) = held.take() {
                            self.finish(stream, &answer, asked);
                        }
                        return;
                    }
                }
                None if started.elapsed() >= self.limits.whole => return,
                None => {}
            }
            std::thread::sleep(REST);
        }
        // The program gave up. A browser that still waits is told so.
        if let Some((stream, _)) = held {
            self.finish(stream, &Answer::Failed, false);
        }
    }

    /// Takes the connections that have come.
    fn accept(&mut self) {
        // One look takes a limited number, so that a flood of connections
        // cannot keep the thread here.
        for _ in 0..CONNECTIONS_MOST {
            let Ok((stream, _)) = self.socket.accept() else {
                return;
            };
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            if self.waiting.len() == CONNECTIONS_MOST {
                self.waiting.remove(0);
            }
            self.waiting.push(Waiting {
                stream,
                since: Instant::now(),
                bytes: Vec::new(),
            });
        }
    }

    /// Looks at every connection once. Gives back those that brought the
    /// right request.
    fn look(&mut self) -> Vec<(TcpStream, String)> {
        let mut right = Vec::new();
        for mut one in std::mem::take(&mut self.waiting) {
            match one.look(&self.wanted, &self.shared.requests) {
                Look::Right(code) => right.push((one.stream, code)),
                Look::Wrong => self.refuse(one.stream),
                Look::More if one.since.elapsed() < self.limits.request => self.waiting.push(one),
                // Too slow, or gone.
                Look::More | Look::Gone => {}
            }
        }
        right
    }

    /// Answers a wrong request with 404, or only closes it when there were
    /// too many in the last second.
    fn refuse(&mut self, stream: TcpStream) {
        let second = Duration::from_secs(1);
        self.refusals.retain(|when| when.elapsed() < second);
        if self.refusals.len() < REFUSALS_MOST {
            self.refusals.push(Instant::now());
            self.send(
                stream,
                &answer_bytes("404 Not Found", "text/plain", "", "Not found.\n"),
            );
        }
    }

    /// Sends an answer. Whether it went out.
    fn send(&mut self, mut stream: TcpStream, answer: &[u8]) -> bool {
        // An answer is far smaller than what Windows takes at once for a new connection.
        let sent = stream.write_all(answer).is_ok();
        let _may_be_closed = stream.shutdown(std::net::Shutdown::Write);
        self.closing.push((stream, Instant::now()));
        sent
    }

    /// Closes the answered connections that the other side has closed, or
    /// that were kept long enough.
    fn let_go(&mut self) {
        self.closing.retain_mut(|(stream, since)| {
            let mut rest = [0u8; 2048];
            let open = match stream.read(&mut rest) {
                Ok(count) => count > 0,
                Err(error) => error.kind() == ErrorKind::WouldBlock,
            };
            open && since.elapsed() < LINGER
        });
    }

    /// Answers the request that was held open, and tells the program about
    /// it when it asked for this answer.
    fn finish(&mut self, mut stream: TcpStream, answer: &Answer, asked: bool) {
        // A browser that has gone away has closed its side.
        let mut rest = [0u8; 2048];
        let there = match stream.read(&mut rest) {
            Ok(count) => count > 0,
            Err(error) => error.kind() == ErrorKind::WouldBlock,
        };
        let sent = there && self.send(stream, &held_answer(answer));
        if asked {
            let _program_may_have_ended = self.tell.send(sent);
        }
        while !self.closing.is_empty() {
            self.let_go();
            std::thread::sleep(REST);
        }
    }
}
