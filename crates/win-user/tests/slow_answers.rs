//! A server that never stops answering: it sends one byte, waits a little,
//! and sends the next. No single wait reaches a time limit.

use ccomem_win_user::{request, request_unless, Address, HttpError, Limits};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

#[test]
fn a_dripping_answer_ends_in_time() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut piece = [0u8; 1024];
        let _the_request = stream.read(&mut piece).unwrap();
        stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
        let started = Instant::now();
        // It gives up after 25 seconds. A hostile one would not.
        while started.elapsed() < Duration::from_secs(25) && stream.write_all(b"a").is_ok() {
            std::thread::sleep(Duration::from_millis(250));
        }
    });
    let second = Duration::from_secs(1);
    let limits = Limits {
        resolve: second,
        connect: second,
        send: second,
        receive: second,
        max_body: 64 * 1024,
    };
    let to = Address {
        secure: false,
        host: "127.0.0.1",
        port,
        path: "/",
    };
    let started = Instant::now();
    let _any_answer = request("GET", &to, &[], b"", &limits);
    let took = started.elapsed();
    server.join().unwrap();
    // Four limits of one second, and Windows' own slowness with its clock.
    assert!(took < Duration::from_secs(15), "held for {took:?}");
}

/// A person who ends the program does not wait for a silent server.
#[test]
fn a_stop_does_not_wait_for_the_server() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let to = Address {
        secure: false,
        host: "127.0.0.1",
        port: listener.local_addr().unwrap().port(),
        path: "/",
    };
    let started = Instant::now();
    let stop = || started.elapsed() > Duration::from_millis(300);
    let answer = request_unless("GET", &to, &[], b"", &Limits::default(), &stop);
    assert_eq!(answer, Err(HttpError::Stopped));
    assert!(started.elapsed() < Duration::from_secs(5));
    // One that is stopped from the start reaches nobody.
    let answer = request_unless("GET", &to, &[], b"", &Limits::default(), &|| true);
    assert_eq!(answer, Err(HttpError::Stopped));
}
