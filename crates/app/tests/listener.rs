//! The listener for the hand-over, spoken to over real connections on
//! 127.0.0.1, the way a browser and everything else on a PC could.

use ccomem_app::address::site_address;
use ccomem_app::listener::{Answer, Limits, Listener};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

const CODE: &str = "0123456789ABCDEF";
const LONG: Duration = Duration::from_secs(20);

fn start() -> Listener {
    Listener::start("PATH", "STATE", Limits::default()).unwrap()
}

/// The headers a browser sends when a person goes to a page.
const GOES: &str = "Sec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\n";

/// The right request, with these headers besides Host.
fn right(port: u16, headers: &str) -> String {
    request(port, "GET", &target(), headers)
}

fn target() -> String {
    format!("/cb/PATH?code={CODE}&state=STATE")
}

fn request(port: u16, method: &str, target: &str, headers: &str) -> String {
    format!("{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{headers}\r\n")
}

/// Connects and sends these bytes.
fn send(port: u16, bytes: &str) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(LONG)).unwrap();
    stream.write_all(bytes.as_bytes()).unwrap();
    stream
}

/// Everything that comes back until the other side closes.
fn read(mut stream: TcpStream) -> String {
    let mut all = Vec::new();
    // A connection that is closed without an answer may end in an error.
    let _what_came_counts = stream.read_to_end(&mut all);
    String::from_utf8(all).unwrap()
}

/// Waits until the listener has the code.
fn wait_for_code(listener: &Listener) -> String {
    let started = Instant::now();
    while started.elapsed() < LONG {
        if let Some(code) = listener.code() {
            return code.to_owned();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the right request was not taken");
}

/// The way back that the tests answer with.
fn way_back() -> Answer {
    let site = site_address("https://example.com").unwrap();
    Answer::GoTo(site.back_page("KEY", "BACK"))
}

#[test]
fn the_right_request_is_held_then_sent_on() {
    let listener = start();
    let mut browser = send(listener.port(), &right(listener.port(), GOES));
    assert_eq!(wait_for_code(&listener), CODE);
    assert_eq!(listener.requests(), 1);
    // Nothing is answered before the program says what.
    browser
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    assert!(browser.read(&mut [0u8; 1]).is_err());
    browser.set_read_timeout(Some(LONG)).unwrap();
    // The attempt has its one request: the same again is a wrong one.
    let again = read(send(listener.port(), &right(listener.port(), GOES)));
    assert!(again.starts_with("HTTP/1.1 404 "), "{again}");
    let port = listener.port();
    assert!(listener.answer(way_back()));
    let answer = read(browser);
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let lines: Vec<&str> = head.split("\r\n").collect();
    assert_eq!(lines[0], "HTTP/1.1 302 Found");
    for line in [
        "Location: https://example.com/link/back#v=1&key=KEY&back=BACK",
        "Cache-Control: no-store",
        "Connection: close",
    ] {
        assert!(lines.contains(&line), "{line} is not in {head}");
    }
    assert_eq!(body, "Back to the site.\n");
    // The port is closed with the listener.
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn a_failed_attempt_gets_the_fixed_page() {
    let listener = start();
    let browser = send(listener.port(), &right(listener.port(), GOES));
    wait_for_code(&listener);
    assert!(listener.answer(Answer::Failed));
    check_failed_page(&read(browser));
}

fn check_failed_page(answer: &str) {
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    assert!(answer.contains("Linking did not work. Look at the program."));
    assert!(answer.contains("\r\nCache-Control: no-store\r\n"));
    assert!(!answer.contains("Location") && !answer.contains("<script"));
}

#[test]
fn a_held_request_is_not_held_for_ever() {
    let limits = Limits {
        hold: Duration::from_millis(100),
        ..Limits::default()
    };
    let listener = Listener::start("PATH", "STATE", limits).unwrap();
    let browser = send(listener.port(), &right(listener.port(), GOES));
    check_failed_page(&read(browser));
    // The browser is not waiting any more, and the program learns that.
    assert!(!listener.answer(way_back()));
}

#[test]
fn giving_up_tells_the_browser() {
    let listener = start();
    let browser = send(listener.port(), &right(listener.port(), GOES));
    wait_for_code(&listener);
    drop(listener);
    check_failed_page(&read(browser));
}

#[test]
fn a_browser_that_left_is_no_way_back() {
    let listener = start();
    let browser = send(listener.port(), &right(listener.port(), GOES));
    wait_for_code(&listener);
    drop(browser);
    std::thread::sleep(Duration::from_millis(50));
    assert!(!listener.answer(way_back()));
}

/// Whether a new listener takes this request.
fn is_taken(make: impl Fn(u16) -> String) -> bool {
    let listener = start();
    let stream = send(listener.port(), &make(listener.port()));
    let started = Instant::now();
    while started.elapsed() < LONG {
        if listener.code().is_some() {
            return true;
        }
        stream
            .set_read_timeout(Some(Duration::from_millis(5)))
            .unwrap();
        let mut first = [0u8; 12];
        if let Ok(count) = stream.peek(&mut first) {
            assert_eq!(&first[..count], b"HTTP/1.1 404");
            return false;
        }
    }
    panic!("the request was neither taken nor refused");
}

#[test]
fn the_fetch_headers_decide_both_ways() {
    let with = |headers: &'static str| is_taken(move |port| right(port, headers));
    assert!(with(GOES));
    assert!(with(
        "sec-fetch-mode: navigate\r\nSEC-FETCH-DEST: document\r\nSec-Fetch-Site: cross-site\r\n\
         Referer: https://example.com/\r\n"
    ));
    // A browser that does not know these headers.
    assert!(with(""));
    assert!(with("Accept: text/html\r\n"));
    for headers in [
        "Sec-Fetch-Mode: no-cors\r\nSec-Fetch-Dest: image\r\n",
        "Sec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: iframe\r\n",
        "Sec-Fetch-Mode: navigate\r\n",
        "Sec-Fetch-Dest: document\r\n",
        "Sec-Fetch-Site: cross-site\r\n",
        "Sec-Fetch-Mode: navigate\r\nSec-Fetch-Mode: cors\r\nSec-Fetch-Dest: document\r\n",
        "Origin: https://example.com\r\n",
        "Origin: null\r\n",
        "Referer: https://example.com/\r\n",
    ] {
        assert!(!with(headers), "{headers}");
    }
}

#[test]
fn any_other_request_is_refused() {
    let targets = [
        String::from("/"),
        String::from("/cb/PATH"),
        target().replace("PATH", "PATh"),
        target().replace("PATH", "PATH/"),
        target().replace("STATE", "STATe"),
        target().replace("STATE", "STAT"),
        target().replace("STATE", "STATE1"),
        target().replace("STATE", ""),
        target().replace(CODE, ""),
        target().replace(CODE, &CODE[1..]),
        target().replace(CODE, &CODE.to_lowercase()),
        target().replace(CODE, "0123-4567-89AB-CDEF"),
        target().replace(CODE, "0123456789ABCDEU"),
        target() + "&state=STATE",
        target() + "&more=1",
        target().replace("code=", "Code="),
        format!("/cb/PATH?code={CODE}&code={CODE}"),
        String::from("/cb/PATH?state=STATE&state=STATE"),
        format!("http://127.0.0.1{}", target()),
    ];
    for target in targets {
        let taken = is_taken(|port| request(port, "GET", &target, GOES));
        assert!(!taken, "{target}");
    }
    for method in ["POST", "HEAD", "OPTIONS", "get"] {
        let taken = is_taken(|port| request(port, method, &target(), GOES));
        assert!(!taken, "{method}");
    }
    let hosts = [
        "",
        "Host: 127.0.0.1\r\n",
        "Host: localhost:{port}\r\n",
        "Host: example.com:{port}\r\n",
        "Host: 127.0.0.1:{port}\r\nHost: 127.0.0.1:{port}\r\n",
    ];
    for host in hosts {
        let taken = is_taken(|port| {
            let host = host.replace("{port}", &port.to_string());
            format!("GET {} HTTP/1.1\r\n{host}{GOES}\r\n", target())
        });
        assert!(!taken, "{host}");
    }
    assert!(!is_taken(|_| String::from("\x16\x03\x01 not HTTP\r\n\r\n")));
    let long = format!("X-Long: {}\r\n{GOES}", "a".repeat(8 * 1024));
    assert!(!is_taken(|port| right(port, &long)));
    let many = "X-One: 1\r\n".repeat(80);
    assert!(!is_taken(|port| right(port, &many)));
}

#[test]
fn a_request_in_pieces_is_taken() {
    let listener = start();
    let whole = right(listener.port(), GOES);
    let (first, second) = whole.split_at(20);
    let mut browser = send(listener.port(), first);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(listener.code(), None);
    browser.write_all(second.as_bytes()).unwrap();
    assert_eq!(wait_for_code(&listener), CODE);
}

#[test]
fn junk_neither_ends_nor_blocks_an_attempt() {
    let listener = start();
    let port = listener.port();
    let started = Instant::now();
    // Connections that say nothing, some that stop halfway, and 100 wrong requests.
    let silent: Vec<TcpStream> = (0..20).map(|_| send(port, "")).collect();
    let halfway: Vec<TcpStream> = (0..20).map(|_| send(port, "GET /cb/")).collect();
    let junk: Vec<TcpStream> = (0..100)
        .map(|_| send(port, &request(port, "GET", "/favicon.ico", "")))
        .collect();
    let browser = send(port, &right(port, GOES));
    assert_eq!(wait_for_code(&listener), CODE);
    let took = started.elapsed();
    assert!(took < Duration::from_secs(4), "it took {took:?}");
    assert!(listener.requests() > 100);
    assert!(listener.answer(way_back()));
    assert!(read(browser).starts_with("HTTP/1.1 302 "));
    let answered = junk
        .into_iter()
        .map(read)
        .filter(|answer| !answer.is_empty())
        .inspect(|answer| {
            assert!(answer.starts_with("HTTP/1.1 404 Not Found\r\n"), "{answer}");
            assert!(answer.contains("\r\nConnection: close\r\n"), "{answer}");
        })
        .count();
    // Five in one second, and the test took less than four.
    assert!((1..=20).contains(&answered), "{answered} were answered");
    drop((silent, halfway));
}

#[test]
fn a_slow_request_is_dropped() {
    let limits = Limits {
        request: Duration::from_millis(100),
        ..Limits::default()
    };
    let listener = Listener::start("PATH", "STATE", limits).unwrap();
    let started = Instant::now();
    assert_eq!(read(send(listener.port(), "GET /cb/PATH")), "");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn the_listener_ends_by_itself() {
    let limits = Limits {
        whole: Duration::from_millis(100),
        ..Limits::default()
    };
    let listener = Listener::start("PATH", "STATE", limits).unwrap();
    let started = Instant::now();
    while TcpStream::connect(("127.0.0.1", listener.port())).is_ok() {
        assert!(started.elapsed() < LONG, "the port is still open");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(listener.code(), None);
    assert!(!listener.answer(way_back()));
}
