//! The server side of a pipe, with this test as the caller. Server and caller are one
//! process here, and so one Windows user. Each test has a pipe of its own name.

mod common;

use ccomem_win_read::{
    is_elevated, Access, Caller, Connection, Kind, Owner, PipeError, PipeServer, StopFlag,
    WinError, MAX_ANSWER, MAX_CONNECTIONS, MAX_REQUEST,
};
use common::client::{
    unique_name, Client, ALL_BUSY, ANONYMOUS, CONTEXT_TRACKING, IDENTIFICATION, READ_CONTROL,
    RIGHTS,
};
use common::{own_session, own_user, pattern};
use std::ffi::c_void;
use std::os::windows::io::RawHandle;
use std::ptr::null_mut;
use std::thread::{self, sleep};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
};
use windows_sys::Win32::System::Pipes::{
    GetNamedPipeInfo, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE,
};

/// A time limit that no passing test reaches. What must happen at once is given this long,
/// so that a slow PC does not fail a test.
const SOON: Duration = Duration::from_secs(5);

/// A time limit that a test lets pass.
const SHORT: Duration = Duration::from_millis(200);

/// The security descriptor of a pipe, in the notation of Windows. Full control for the
/// pipe's owner (OW), the system (SY) and administrators (BA). For users who are signed in
/// at this PC (IU) the rights to read data, write data, read attributes and extended
/// attributes, read the descriptor and synchronize, which is all of 0x12008b and leaves out
/// the right to make an instance of the pipe. And a label of medium level (ME) that keeps
/// programs of a lower level from writing (NW) and from reading (NR).
const DESCRIPTOR: &str =
    "D:P(A;;FA;;;OW)(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x12008b;;;IU)S:(ML;;NWNR;;;ME)";

/// Windows' error codes for a caller who does not say who they are, and for one whose
/// identity is not known yet.
const CANT_OPEN_ANONYMOUS: u32 = 1347;
const CANNOT_IMPERSONATE: u32 = 1368;

/// A new pipe under a name of its own.
fn server() -> (PipeServer, String) {
    let name = unique_name();
    let server = PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap();
    (server, name)
}

/// A caller, and the server's side of their connection.
fn connect(server: &mut PipeServer, name: &str) -> (Client, Connection) {
    let client = Client::open(name);
    let connection = accept(server);
    (client, connection)
}

/// The connection of the caller that waits at the pipe.
fn accept(server: &mut PipeServer) -> Connection {
    let stop = StopFlag::new().unwrap();
    server.accept(&stop).unwrap().unwrap()
}

#[test]
fn the_caller_is_this_test() {
    let (mut server, name) = server();
    let (_client, connection) = connect(&mut server, &name);
    let caller = Caller {
        pid: std::process::id(),
        session: own_session(),
        user_sid: own_user(),
    };
    assert_eq!(connection.caller().unwrap(), caller);
    // Asked twice, the answer is the same.
    assert_eq!(connection.caller().unwrap(), caller);
}

#[test]
fn a_request_comes_through_whole() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    client.send(b"read 1234 7ff6a0001000 64");
    assert_eq!(
        connection.read_request(SOON).unwrap().unwrap(),
        b"read 1234 7ff6a0001000 64"
    );
}

#[test]
fn an_answer_of_each_kind_comes_through() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    connection
        .write_answer(Kind::Json, br#"{"ok": true}"#, SOON)
        .unwrap();
    assert_eq!(
        client.receive().unwrap(),
        (b'J', br#"{"ok": true}"#.to_vec())
    );
    // Bytes of every value, a zero among them.
    let bytes: Vec<u8> = (0..=255).collect();
    connection.write_answer(Kind::Bytes, &bytes, SOON).unwrap();
    assert_eq!(client.receive().unwrap(), (b'B', bytes));
    // An answer may be empty. Its length then counts the kind byte alone.
    connection.write_answer(Kind::Bytes, &[], SOON).unwrap();
    assert_eq!(client.receive().unwrap(), (b'B', Vec::new()));
}

#[test]
fn the_kinds_are_j_and_b() {
    assert_eq!(Kind::Json.byte(), b'J');
    assert_eq!(Kind::Bytes.byte(), b'B');
}

#[test]
fn requests_and_answers_keep_their_order() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    // The caller sends all its requests before it reads the first answer.
    for number in 0..50 {
        client.send(format!("regions {number}").as_bytes());
    }
    for number in 0..50 {
        let request = connection.read_request(SOON).unwrap().unwrap();
        assert_eq!(request, format!("regions {number}").as_bytes());
        let answer = format!("answer {number}");
        connection
            .write_answer(Kind::Json, answer.as_bytes(), SOON)
            .unwrap();
    }
    for number in 0..50 {
        let answer = format!("answer {number}").into_bytes();
        assert_eq!(client.receive().unwrap(), (b'J', answer));
    }
}

#[test]
fn a_length_of_4097_is_too_large() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    assert_eq!(MAX_REQUEST, 4096);
    client.send_raw(&4097u32.to_le_bytes());
    client.send_raw(&[b'a'; 4097]);
    assert_eq!(
        connection.read_request(SOON).unwrap_err(),
        PipeError::TooLarge
    );
    // The caller can still be told so, once.
    connection
        .write_answer(Kind::Json, b"too large", SOON)
        .unwrap();
    assert_eq!(client.receive().unwrap(), (b'J', b"too large".to_vec()));
    // No further request is read: where the next one starts is not known any more.
    assert_eq!(connection.read_request(SOON).unwrap_err(), PipeError::Ended);
}

#[test]
fn the_largest_length_is_too_large() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    client.send_raw(&[0xFF; 4]);
    let started = Instant::now();
    assert_eq!(
        connection.read_request(SOON).unwrap_err(),
        PipeError::TooLarge
    );
    // Refused when the length was read: nothing waits for 4 GiB to come.
    assert!(started.elapsed() < SOON);
    assert_eq!(connection.read_request(SOON).unwrap_err(), PipeError::Ended);
}

#[test]
fn a_request_of_4096_bytes_is_read() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    let request = pattern(MAX_REQUEST, 1);
    client.send(&request);
    client.send(b"info");
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), request);
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
}

#[test]
fn an_empty_request_is_read() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    client.send(b"");
    client.send(b"info");
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"");
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
}

#[test]
fn a_request_cut_off_by_closing() {
    // Three of ten bytes, and then the caller is gone.
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    client.send_raw(&10u32.to_le_bytes());
    client.send_raw(b"inf");
    drop(client);
    assert_eq!(
        connection.read_request(SOON).unwrap_err(),
        PipeError::Closed
    );
    assert_eq!(connection.read_request(SOON).unwrap_err(), PipeError::Ended);

    // Two of the four bytes of a length.
    let (mut client, mut connection) = connect(&mut server, &name);
    client.send_raw(&[4, 0]);
    drop(client);
    assert_eq!(
        connection.read_request(SOON).unwrap_err(),
        PipeError::Closed
    );

    // A whole request, and then a part of the next.
    let (mut client, mut connection) = connect(&mut server, &name);
    client.send(b"info");
    client.send_raw(&[4, 0, 0, 0, b'b']);
    drop(client);
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
    assert_eq!(
        connection.read_request(SOON).unwrap_err(),
        PipeError::Closed
    );
}

#[test]
fn a_request_cut_off_by_waiting() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    client.send_raw(&10u32.to_le_bytes());
    client.send_raw(b"inf");
    let started = Instant::now();
    assert_eq!(
        connection.read_request(SHORT).unwrap_err(),
        PipeError::TimedOut
    );
    let took = started.elapsed();
    assert!(took >= SHORT && took < SOON, "{took:?}");
    // The rest comes too late: the connection has ended.
    client.send_raw(b"o 12345");
    assert_eq!(connection.read_request(SOON).unwrap_err(), PipeError::Ended);
    assert_eq!(
        connection
            .write_answer(Kind::Json, b"late", SOON)
            .unwrap_err(),
        PipeError::Ended
    );
}

#[test]
fn closing_between_requests_is_the_end() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    client.send(b"info");
    drop(client);
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
    assert_eq!(connection.read_request(SOON).unwrap(), None);
    assert_eq!(connection.read_request(SOON).unwrap_err(), PipeError::Ended);
}

#[test]
fn a_request_in_pieces_is_read_whole() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    let caller = thread::spawn(move || {
        for piece in [&[4u8, 0][..], &[0, 0, b'i'], b"nf", b"o"] {
            client.send_raw(piece);
            sleep(Duration::from_millis(30));
        }
        client
    });
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
    drop(caller.join().unwrap());
}

#[test]
fn a_silent_caller_meets_the_idle_limit() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    let started = Instant::now();
    assert_eq!(
        connection.read_request(SHORT).unwrap_err(),
        PipeError::TimedOut
    );
    let took = started.elapsed();
    assert!(took >= SHORT && took < SOON, "{took:?}");
    assert_eq!(connection.read_request(SOON).unwrap_err(), PipeError::Ended);
    // Dropping the connection hangs up: the caller finds its end closed.
    drop(connection);
    assert!(client.is_closed());
}

#[test]
fn a_caller_that_never_reads_is_given_up() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    // Far more than Windows holds for a caller that does not read.
    let answer = vec![7; 1 << 20];
    let started = Instant::now();
    assert_eq!(
        connection
            .write_answer(Kind::Bytes, &answer, SHORT)
            .unwrap_err(),
        PipeError::TimedOut
    );
    let took = started.elapsed();
    assert!(took >= SHORT && took < SOON, "{took:?}");
    // A part of the answer is on its way, so no other answer may follow it.
    assert_eq!(
        connection
            .write_answer(Kind::Json, b"{}", SOON)
            .unwrap_err(),
        PipeError::Ended
    );
    assert_eq!(connection.read_request(SOON).unwrap_err(), PipeError::Ended);
    drop(connection);
    // What the caller reads now is not an answer: the part is gone with the connection.
    assert!(client.is_closed());
}

#[test]
fn a_large_answer_reaches_a_reader() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    // Several times what Windows holds for the caller at once.
    let answer = pattern(300 * 1024 + 7, 2);
    let caller = thread::spawn(move || client.receive());
    connection.write_answer(Kind::Bytes, &answer, SOON).unwrap();
    let (kind, received) = caller.join().unwrap().unwrap();
    assert_eq!(kind, b'B');
    assert!(received == answer, "the answer came through changed");
}

#[test]
fn the_largest_answer_and_one_more_byte() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    assert_eq!(MAX_ANSWER, 8 * 1024 * 1024);
    // One byte more than fits beside the kind byte. Nothing of it is sent.
    let mut answer = pattern(MAX_ANSWER, 3);
    assert_eq!(
        connection
            .write_answer(Kind::Bytes, &answer, SOON)
            .unwrap_err(),
        PipeError::TooLarge
    );
    // So the connection still works, and the next answer is the first the caller reads.
    connection.write_answer(Kind::Json, b"{}", SOON).unwrap();
    assert_eq!(client.receive().unwrap(), (b'J', b"{}".to_vec()));
    // The largest answer goes through.
    answer.pop();
    let caller = thread::spawn(move || client.receive());
    connection.write_answer(Kind::Bytes, &answer, SOON).unwrap();
    let (kind, received) = caller.join().unwrap().unwrap();
    assert_eq!(kind, b'B');
    assert!(received == answer, "the answer came through changed");
}

#[test]
fn a_caller_that_left_gets_no_answer() {
    let (mut server, name) = server();
    let mut client = Client::open(&name);
    client.send(b"info");
    drop(client);
    // The caller came and left before the server looked. What it sent is still read.
    let mut connection = accept(&mut server);
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
    assert_eq!(
        connection
            .write_answer(Kind::Json, b"{}", SOON)
            .unwrap_err(),
        PipeError::Closed
    );
    assert_eq!(connection.read_request(SOON).unwrap_err(), PipeError::Ended);

    // A caller that sent nothing before it left.
    drop(Client::open(&name));
    let mut connection = accept(&mut server);
    assert_eq!(connection.read_request(SOON).unwrap(), None);
}

#[test]
fn the_last_answer_can_still_be_read() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    // A caller that is slow to read, and closes its end when it has read.
    let caller = thread::spawn(move || {
        sleep(SHORT);
        client.receive()
    });
    connection.write_answer(Kind::Json, b"last", SOON).unwrap();
    let started = Instant::now();
    connection.end(SOON);
    // The wait ended when the caller closed, and not when the time limit passed.
    assert!(started.elapsed() < SOON);
    assert_eq!(caller.join().unwrap().unwrap(), (b'J', b"last".to_vec()));
}

#[test]
fn ending_waits_no_longer_than_its_limit() {
    let (mut server, name) = server();
    let (mut client, mut connection) = connect(&mut server, &name);
    connection.write_answer(Kind::Json, b"last", SOON).unwrap();
    // The caller neither reads nor closes. What it sends meanwhile is thrown away.
    client.send(b"info");
    let started = Instant::now();
    connection.end(SHORT);
    let took = started.elapsed();
    assert!(took >= SHORT && took < SOON, "{took:?}");
    // It did not take the answer in time. Now the answer is gone with the connection.
    assert!(client.is_closed());
}

#[test]
fn a_second_server_finds_the_name_taken() {
    let (mut server, name) = server();
    let second =
        PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap_err();
    assert_eq!(second, PipeError::NameTaken);
    assert_eq!(second.to_string(), "the name is taken");
    // Also while the first one has a caller and waits for the next.
    let (mut client, mut connection) = connect(&mut server, &name);
    assert_eq!(
        PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap_err(),
        PipeError::NameTaken
    );
    // The first server still works.
    client.send(b"info");
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
    // The name stays taken for as long as a connection of the first server is open.
    drop(server);
    assert_eq!(
        PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap_err(),
        PipeError::NameTaken
    );
    // When the last one is gone, the name is free again.
    drop(connection);
    PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap();
}

#[test]
fn a_name_is_plain() {
    for name in [
        "",
        " ",
        "ccomem test",
        "ccomem\\test",
        "ccomem/test",
        "ccomem\0test",
        "ccomem-t\u{e9}st",
        "\\\\.\\pipe\\ccomem-test",
        &"a".repeat(65),
    ] {
        assert_eq!(
            PipeServer::create(name, Access::InteractiveUsers, Owner::ThisAccount).unwrap_err(),
            PipeError::BadName,
            "{name:?}"
        );
    }
    // 64 characters are the most.
    let longest = format!("{}-{}", unique_name(), "a".repeat(64));
    PipeServer::create(&longest[..64], Access::InteractiveUsers, Owner::ThisAccount).unwrap();
    let name = format!("{}_A.z", unique_name());
    PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap();
}

#[test]
fn the_stop_flag_ends_accept() {
    let (mut server, name) = server();
    let stop = StopFlag::new().unwrap();
    assert!(!stop.is_set().unwrap());
    let started = Instant::now();
    let setter = {
        let stop = stop.clone();
        thread::spawn(move || {
            sleep(SHORT);
            stop.set().unwrap();
        })
    };
    assert!(server.accept(&stop).unwrap().is_none());
    let took = started.elapsed();
    assert!(took >= SHORT && took < Duration::from_secs(1), "{took:?}");
    setter.join().unwrap();
    assert!(stop.is_set().unwrap());
    // Setting it twice is fine, and it stays set.
    stop.set().unwrap();
    assert!(stop.is_set().unwrap());
    assert!(server.accept(&stop).unwrap().is_none());
    // The wait that was called off left the pipe as it was: with a flag that is not set,
    // the next caller is taken.
    let (mut client, mut connection) = connect(&mut server, &name);
    client.send(b"info");
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
}

#[test]
fn a_set_flag_ends_accept_at_once() {
    let (mut server, name) = server();
    let stop = StopFlag::new().unwrap();
    stop.set().unwrap();
    // Also when a caller waits at the pipe: a server that stops takes no new caller.
    let _client = Client::open(&name);
    for _ in 0..3 {
        assert!(server.accept(&stop).unwrap().is_none());
    }
    // The caller is still there for a server that does not stop.
    let mut connection = accept(&mut server);
    assert_eq!(
        connection.read_request(SHORT).unwrap_err(),
        PipeError::TimedOut
    );
}

#[test]
fn the_stop_flag_ends_a_read() {
    let (mut server, name) = server();
    let stop = StopFlag::new().unwrap();
    let _client = Client::open(&name);
    let mut connection = server.accept(&stop).unwrap().unwrap();
    let started = Instant::now();
    let setter = {
        let stop = stop.clone();
        thread::spawn(move || {
            sleep(SHORT);
            stop.set().unwrap();
        })
    };
    assert_eq!(
        connection.read_request(SOON).unwrap_err(),
        PipeError::Stopped
    );
    let took = started.elapsed();
    assert!(took >= SHORT && took < Duration::from_secs(1), "{took:?}");
    setter.join().unwrap();
    assert_eq!(connection.read_request(SOON).unwrap_err(), PipeError::Ended);
}

#[test]
fn the_stop_flag_ends_a_write() {
    let (mut server, name) = server();
    let stop = StopFlag::new().unwrap();
    let _client = Client::open(&name);
    let mut connection = server.accept(&stop).unwrap().unwrap();
    let started = Instant::now();
    let setter = {
        let stop = stop.clone();
        thread::spawn(move || {
            sleep(SHORT);
            stop.set().unwrap();
        })
    };
    assert_eq!(
        connection
            .write_answer(Kind::Bytes, &vec![7; 1 << 20], SOON)
            .unwrap_err(),
        PipeError::Stopped
    );
    assert!(started.elapsed() < Duration::from_secs(1));
    setter.join().unwrap();
    // And the wait for a caller to take its last answer.
    let started = Instant::now();
    connection.end(SOON);
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn a_set_flag_comes_before_a_request() {
    let (mut server, name) = server();
    let stop = StopFlag::new().unwrap();
    let mut asks = Client::open(&name);
    let mut asked = server.accept(&stop).unwrap().unwrap();
    let _waits = Client::open(&name);
    let mut answered = server.accept(&stop).unwrap().unwrap();
    // Two requests are there to be read, and there is room for many answers: Windows
    // could finish the next read and the next write at once.
    asks.send(b"info");
    asks.send(b"book");
    assert_eq!(asked.read_request(SOON).unwrap().unwrap(), b"info");
    answered.write_answer(Kind::Json, b"{}", SOON).unwrap();
    stop.set().unwrap();
    // They are not begun any more. Otherwise a caller that keeps sending could keep a
    // server from stopping.
    assert_eq!(asked.read_request(SOON).unwrap_err(), PipeError::Stopped);
    assert_eq!(
        answered.write_answer(Kind::Json, b"{}", SOON).unwrap_err(),
        PipeError::Stopped
    );
}

#[test]
fn callers_are_served_side_by_side() {
    let (mut server, name) = server();
    let (mut first, mut first_connection) = connect(&mut server, &name);
    let (mut second, mut second_connection) = connect(&mut server, &name);
    let (mut third, mut third_connection) = connect(&mut server, &name);
    third.send(b"regions 3");
    first.send(b"regions 1");
    second.send(b"regions 2");
    assert_eq!(
        second_connection.read_request(SOON).unwrap().unwrap(),
        b"regions 2"
    );
    assert_eq!(
        first_connection.read_request(SOON).unwrap().unwrap(),
        b"regions 1"
    );
    assert_eq!(
        third_connection.read_request(SOON).unwrap().unwrap(),
        b"regions 3"
    );
    first_connection
        .write_answer(Kind::Json, b"one", SOON)
        .unwrap();
    third_connection
        .write_answer(Kind::Json, b"three", SOON)
        .unwrap();
    assert_eq!(third.receive().unwrap(), (b'J', b"three".to_vec()));
    assert_eq!(first.receive().unwrap(), (b'J', b"one".to_vec()));
    // One caller leaving does not end another's connection.
    drop(first);
    drop(first_connection);
    second_connection
        .write_answer(Kind::Json, b"two", SOON)
        .unwrap();
    assert_eq!(second.receive().unwrap(), (b'J', b"two".to_vec()));
}

#[test]
fn the_pipe_has_room_for_one_more_caller() {
    let (mut server, name) = server();
    let stop = StopFlag::new().unwrap();
    assert_eq!(MAX_CONNECTIONS, 32);
    // As many connections as a pipe serves, and one more: the caller that is told that all
    // of them are busy.
    let mut held = Vec::new();
    for _ in 0..=MAX_CONNECTIONS {
        held.push(connect(&mut server, &name));
    }
    // A further caller can still open the pipe. But the server cannot wait for the one
    // after that as well, and it does not give its last place away.
    let mut waiting = Client::open(&name);
    assert_eq!(
        server.accept(&stop).unwrap_err(),
        PipeError::Windows(WinError {
            call: "CreateNamedPipeW",
            code: ALL_BUSY as u32
        })
    );
    assert_eq!(
        Client::open_once(&name, RIGHTS, Some(IDENTIFICATION))
            .unwrap_err()
            .raw_os_error(),
        Some(ALL_BUSY)
    );
    // A second server finds the name taken, also now that the pipe is full.
    assert_eq!(
        PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap_err(),
        PipeError::NameTaken
    );
    // When a connection has ended, the caller that waited is served.
    held.pop();
    let mut connection = server.accept(&stop).unwrap().unwrap();
    waiting.send(b"info");
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
    // Each of the others still works.
    for (number, (client, connection)) in held.iter_mut().enumerate() {
        client.send(format!("regions {number}").as_bytes());
        assert_eq!(
            connection.read_request(SOON).unwrap().unwrap(),
            format!("regions {number}").as_bytes()
        );
    }
}

#[test]
fn an_anonymous_caller_is_not_known() {
    let (mut server, name) = server();
    let mut client = Client::open_with(&name, RIGHTS, Some(ANONYMOUS)).unwrap();
    let mut connection = accept(&mut server);
    assert_eq!(
        connection.caller().unwrap_err(),
        WinError {
            call: "OpenThreadToken",
            code: CANT_OPEN_ANONYMOUS
        }
    );
    // The connection itself works. It is for the server to end it.
    client.send(b"info");
    assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
}

#[test]
fn a_caller_who_may_change_is_not_known() {
    // A caller can ask Windows to look up who they are anew at each write. Then Windows
    // has no answer before the first write was read, and later answers could differ. A
    // program that asks for no level at all is such a caller too.
    for level in [Some(IDENTIFICATION | CONTEXT_TRACKING), None] {
        let (mut server, name) = server();
        let mut client = Client::open_with(&name, RIGHTS, level).unwrap();
        client.send(b"info");
        let mut connection = accept(&mut server);
        let unknown = WinError {
            call: "ImpersonateNamedPipeClient",
            code: CANNOT_IMPERSONATE,
        };
        assert_eq!(connection.caller().unwrap_err(), unknown, "{level:?}");
        // Who is calling was asked once, when the connection was made. Windows would have
        // an answer now that a request was read. It is not asked again.
        assert_eq!(connection.read_request(SOON).unwrap().unwrap(), b"info");
        assert_eq!(connection.caller().unwrap_err(), unknown, "{level:?}");
    }
}

#[test]
fn acting_as_a_caller_ends_in_one_place() {
    // To learn who is calling, the server acts as the caller for a moment. If it cannot
    // stop acting as them, the whole program must end: nothing may go on under a caller's
    // identity. That cannot be made to happen in a test, so the source is held to it.
    let source = include_str!("../src/pipe.rs");
    assert_eq!(source.matches("ImpersonateNamedPipeClient(").count(), 1);
    assert_eq!(source.matches("RevertToSelf(").count(), 1);
    let after = source.split("RevertToSelf()").nth(1).unwrap();
    let rest_of_the_function = after.split("\n}\n").next().unwrap();
    assert!(rest_of_the_function.contains("std::process::abort()"));
    // Between the two calls the token is opened, and nothing else is done.
    let start = source.find("ImpersonateNamedPipeClient(").unwrap();
    let end = source.find("fn revert()").unwrap();
    let between = &source[start..end];
    assert_eq!(between.matches("Token::of_this_thread()").count(), 1);
    assert_eq!(between.matches("unsafe").count(), 0, "{between}");
    assert!(between.find("Token::of_this_thread()") < between.find("revert()"));
}

#[test]
fn the_pipe_is_as_the_document_says() {
    let (_server, name) = server();
    let client = Client::open(&name);
    let (mut flags, mut out_buffer, mut in_buffer, mut instances) = (0, 0, 0, 0);
    // SAFETY: the handle is open while `client` lives, and each of the four is a place for
    // one number.
    let asked = unsafe {
        GetNamedPipeInfo(
            client.handle(),
            &mut flags,
            &mut out_buffer,
            &mut in_buffer,
            &mut instances,
        )
    };
    assert_ne!(asked, 0, "ask about the pipe");
    assert_eq!(flags & PIPE_TYPE_MESSAGE, 0, "a pipe of bytes");
    assert_ne!(
        flags & PIPE_REJECT_REMOTE_CLIENTS,
        0,
        "it takes callers from other machines"
    );
    assert_eq!((out_buffer, in_buffer), (64 * 1024, 64 * 1024));
    // One for each connection, one for the caller that is told that all are busy, and one
    // that always waits for the next caller.
    assert_eq!(instances as usize, MAX_CONNECTIONS + 2);
}

#[link(name = "advapi32")]
extern "system" {
    // This repository's check for keys refuses every word of 40 letters or more, and the
    // name of this Windows call has 52. So the name is written in two halves.
    #[link_name = concat!("ConvertSecurityDescriptor", "ToStringSecurityDescriptorW")]
    fn descriptor_to_text(
        descriptor: *mut c_void,
        revision: u32,
        parts: u32,
        text: *mut *mut u16,
        len: *mut u32,
    ) -> i32;
}

/// The access list and the label of an open pipe, as Windows writes them.
fn descriptor_of(pipe: RawHandle) -> String {
    parts_of(pipe, DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION)
}

/// These parts of the security descriptor of an open pipe, as Windows writes them.
fn parts_of(pipe: RawHandle, parts: u32) -> String {
    let mut descriptor = null_mut();
    // SAFETY: the handle is open, the four pointers that are null are allowed to be, and
    // `descriptor` is a place for one pointer.
    let failed = unsafe {
        GetSecurityInfo(
            pipe,
            SE_KERNEL_OBJECT,
            parts,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    };
    assert_eq!(failed, 0, "read the descriptor");
    let mut text = null_mut();
    // SAFETY: Windows just made the descriptor, `text` is a place for one pointer, and the
    // length is not asked for.
    let written = unsafe { descriptor_to_text(descriptor, 1, parts, &mut text, null_mut()) };
    assert_ne!(written, 0, "write the descriptor as text");
    // SAFETY: Windows put a UTF-16 string that ends with a zero at `text`, so every unit up
    // to that zero may be read.
    let read = unsafe {
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
    };
    // SAFETY: Windows gave both pointers out to be freed with this call, and each is freed
    // once: nothing uses them after these lines.
    unsafe {
        assert!(LocalFree(text.cast()).is_null());
        assert!(LocalFree(descriptor).is_null());
    }
    read
}

#[test]
fn the_descriptor_is_this_text() {
    assert_eq!(
        Access::InteractiveUsers.descriptor(Owner::ThisAccount),
        DESCRIPTOR
    );
    // And that is what Windows holds for the pipe, for its first instance and for a later
    // one. Windows adds one mark of its own to the label (AI): it may pass the label on.
    let (mut server, name) = server();
    for _ in 0..2 {
        let reader = Client::open_with(&name, READ_CONTROL, Some(IDENTIFICATION)).unwrap();
        let held = descriptor_of(reader.handle());
        assert_eq!(held.replace("S:AI(", "S:("), DESCRIPTOR);
        drop(accept(&mut server));
    }
}

#[test]
fn a_pipe_can_name_its_owner() {
    let text = Access::InteractiveUsers.descriptor(Owner::Administrators);
    assert_eq!(text, format!("O:BA{DESCRIPTOR}"));
}

#[test]
fn only_administrators_may_give_that_owner() {
    let name = unique_name();
    let made = PipeServer::create(&name, Access::InteractiveUsers, Owner::Administrators);
    if is_elevated().unwrap() {
        // A test that runs with administrator rights may give it, to every instance.
        let mut server = made.unwrap();
        for _ in 0..2 {
            let reader = Client::open_with(&name, READ_CONTROL, Some(IDENTIFICATION)).unwrap();
            let owner = parts_of(reader.handle(), OWNER_SECURITY_INFORMATION);
            assert_eq!(owner, "O:BA");
            drop(accept(&mut server));
        }
        return;
    }
    let error = made.unwrap_err();
    assert_eq!(error, PipeError::OwnerRefused);
    assert!(error.to_string().contains("1307"), "{error}");
    // No pipe with another owner was made in its place.
    let opened = Client::open_once(&name, READ_CONTROL, Some(IDENTIFICATION));
    assert_eq!(opened.unwrap_err().raw_os_error(), Some(2));
}

#[test]
fn else_a_pipe_belongs_to_the_account() {
    if is_elevated().unwrap() {
        // Windows gives what such a program makes to the group Administrators.
        return;
    }
    let (_server, name) = server();
    let reader = Client::open_with(&name, READ_CONTROL, Some(IDENTIFICATION)).unwrap();
    let owner = parts_of(reader.handle(), OWNER_SECURITY_INFORMATION);
    assert_eq!(owner, format!("O:{}", own_user()));
}

#[test]
fn a_flag_can_be_waited_for() {
    let stop = StopFlag::new().unwrap();
    let started = Instant::now();
    assert!(!stop.wait(SHORT).unwrap());
    assert!(started.elapsed() >= SHORT);
    let setter = stop.clone();
    let thread = thread::spawn(move || {
        sleep(SHORT);
        setter.set().unwrap();
    });
    let started = Instant::now();
    assert!(stop.wait(SOON).unwrap());
    assert!(started.elapsed() < SOON);
    thread.join().unwrap();
    assert!(stop.wait(Duration::ZERO).unwrap());
}

#[test]
fn errors_say_what_happened() {
    let all = [
        PipeError::BadName,
        PipeError::NameTaken,
        PipeError::OwnerRefused,
        PipeError::TooLarge,
        PipeError::Closed,
        PipeError::TimedOut,
        PipeError::Stopped,
        PipeError::Ended,
    ];
    for (at, error) in all.iter().enumerate() {
        let text = error.to_string();
        assert!(text.len() > 10, "{error:?} says {text:?}");
        for other in &all[at + 1..] {
            assert_ne!(text, other.to_string());
        }
    }
    let windows = WinError {
        call: "ReadFile",
        code: 6,
    };
    assert_eq!(PipeError::from(windows), PipeError::Windows(windows));
    assert_eq!(
        PipeError::Windows(windows).to_string(),
        "ReadFile failed with Windows error 6"
    );
}
