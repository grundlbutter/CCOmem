//! Serving the callers of a pipe. The server runs on a thread of this test program, and the
//! callers are this test program too, so both ends are one Windows user.

mod common;

use ccomem_reader::json::{ErrorWord, Json};
use ccomem_reader::request::Request;
use ccomem_reader::{serve, Answer, Limits};
use ccomem_win_read::{
    Access, Caller, Owner, PipeError, PipeServer, StopFlag, WinError, MAX_ANSWER, MAX_CONNECTIONS,
};
use common::client::{
    unique_name, Client, ALL_BUSY, ANONYMOUS, CONTEXT_TRACKING, IDENTIFICATION, RIGHTS,
};
use common::{limits, Served, With, SHORT, SOON};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::ptr::null;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows_sys::Win32::System::Pipes::CreateNamedPipeW;

/// What a handler was given: each caller and request, in order.
type Seen = Arc<Mutex<Vec<(Caller, Request)>>>;

/// A handler made of a function.
fn with<F>(handle: F) -> Arc<With<F>>
where
    F: Fn(&Caller, &Request) -> Answer + Send + Sync + 'static,
{
    Arc::new(With(handle))
}

/// The answers of these tests' stand-in for the reader. `regions` says back the number it
/// was asked about, and `read` gives as many bytes as asked for, each the last byte of the
/// address.
fn stand_in(request: &Request) -> Answer {
    match request {
        Request::Info => Answer::Json(Json::object([("ok", Json::from(true))])),
        Request::Regions { pid } => Answer::Json(Json::object([
            ("ok", Json::from(true)),
            ("pid", Json::from(*pid)),
        ])),
        Request::Read { addr, len, .. } => Answer::Bytes(vec![*addr as u8; *len as usize].into()),
        _ => Answer::error(ErrorWord::NotAllowed, "not in this test"),
    }
}

/// The stand-in, which also notes what it was given.
fn noting(seen: &Seen) -> Arc<With<impl Fn(&Caller, &Request) -> Answer + Send + Sync + 'static>> {
    let seen = Arc::clone(seen);
    with(move |caller: &Caller, request: &Request| {
        seen.lock().unwrap().push((caller.clone(), request.clone()));
        stand_in(request)
    })
}

/// The stand-in on a pipe of its own, and what it was given.
fn served(limits: Limits) -> (Served, Seen) {
    let seen = Seen::default();
    (Served::start(noting(&seen), limits), seen)
}

/// The error answer with this word, whatever its words to a person are.
#[track_caller]
fn assert_error(answer: &(u8, Vec<u8>), word: &str) {
    let (kind, text) = answer;
    let text = String::from_utf8_lossy(text);
    assert_eq!(*kind, b'J', "{text}");
    let start = format!(r#"{{"ok": false, "err": "{word}", "msg": ""#);
    assert!(text.starts_with(&start), "{text}");
    assert!(
        text.ends_with("\"}") && text.len() > start.len() + 12,
        "{text}"
    );
}

/// Sends one request to a connection that the server may have closed already.
fn send_if_open(client: &mut Client, request: &[u8]) {
    let length = (request.len() as u32).to_le_bytes();
    if client.try_send_raw(&length).is_ok() {
        let _ = client.try_send_raw(request);
    }
}

#[test]
fn a_request_gets_its_answer() {
    let (served, seen) = served(limits());
    let mut client = served.connect();
    assert_eq!(client.ask_json("info"), r#"{"ok": true}"#);
    assert_eq!(
        client.ask("read 1234 7ff6a00010ab 16"),
        (b'B', vec![0xab; 16])
    );
    assert_eq!(client.ask("read 1234 7ff6a00010ab 0"), (b'B', Vec::new()));
    let mut second = served.connect();
    assert_eq!(second.ask_json("regions 77"), r#"{"ok": true, "pid": 77}"#);

    let seen = seen.lock().unwrap();
    let requests: Vec<&Request> = seen.iter().map(|(_, request)| request).collect();
    assert_eq!(
        requests,
        [
            &Request::Info,
            &Request::Read {
                pid: 1234,
                addr: 0x7ff6_a000_10ab,
                len: 16
            },
            &Request::Read {
                pid: 1234,
                addr: 0x7ff6_a000_10ab,
                len: 0
            },
            &Request::Regions { pid: 77 },
        ]
    );
    // The handler is told who is calling, as Windows says: here that is this test.
    for (caller, _) in seen.iter() {
        assert_eq!(caller.pid, std::process::id());
        assert!(caller.user_sid.starts_with("S-1-"), "{}", caller.user_sid);
        assert_eq!(caller, &seen[0].0);
    }
}

#[test]
fn many_requests_keep_their_order() {
    let (served, seen) = served(limits());
    let mut client = served.connect();
    for number in 0..200 {
        assert_eq!(
            client.ask_json(&format!("regions {number}")),
            format!(r#"{{"ok": true, "pid": {number}}}"#)
        );
    }
    // Also when the caller sends many requests before it reads the first answer.
    for number in 200..260 {
        client.send(format!("regions {number}").as_bytes());
    }
    for number in 200..260 {
        let (kind, text) = client.receive().unwrap();
        assert_eq!(kind, b'J');
        assert_eq!(
            String::from_utf8(text).unwrap(),
            format!(r#"{{"ok": true, "pid": {number}}}"#)
        );
    }
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 260);
    for (number, (_, request)) in seen.iter().enumerate() {
        assert_eq!(request, &Request::Regions { pid: number as u32 });
    }
}

#[test]
fn an_answer_goes_out_as_it_was_given() {
    let every_byte: Vec<u8> = (0..=255).collect();
    let bytes = every_byte.clone();
    let served = Served::start(
        with(move |_: &Caller, request: &Request| match request {
            Request::Book => Answer::Json(Json::object([
                ("ok", Json::from(true)),
                ("name", Json::from("Alpha \"the\" \u{e9}\n")),
            ])),
            Request::Procs => Answer::Bytes(bytes.clone().into()),
            _ => Answer::Bytes(Vec::new().into()),
        }),
        limits(),
    );
    let mut client = served.connect();
    assert_eq!(
        client.ask("book"),
        (
            b'J',
            "{\"ok\": true, \"name\": \"Alpha \\\"the\\\" \u{e9}\\n\"}"
                .as_bytes()
                .to_vec()
        )
    );
    assert_eq!(client.ask("procs"), (b'B', every_byte));
    assert_eq!(client.ask("info"), (b'B', Vec::new()));
}

#[test]
fn a_bad_request_ends_the_connection() {
    let (served, seen) = served(limits());
    let cases: [(&[u8], &str); 9] = [
        (b"nothing", "unknown-op"),
        (b"INFO", "unknown-op"),
        (b" info", "bad-request"),
        (b"info ", "bad-request"),
        (b"", "bad-request"),
        (b"info\n", "bad-request"),
        // Bytes that are not ASCII.
        (b"inf\xc3\xb6", "bad-request"),
        (b"\xff\xfe", "bad-request"),
        (b"read 1234 7ff6a0001000 65537", "too-large"),
    ];
    let mut clients = Vec::new();
    for (request, _) in cases {
        let mut client = served.connect();
        client.send(request);
        // A good request behind it is not served any more.
        client.send(b"info");
        clients.push(client);
    }
    for (client, (_, word)) in clients.iter_mut().zip(cases) {
        assert_error(&client.receive().unwrap(), word);
    }
    for (client, (_, word)) in clients.iter_mut().zip(cases) {
        assert!(client.is_closed(), "{word}");
    }
    assert!(seen.lock().unwrap().is_empty());
    // The server goes on for others.
    assert_eq!(served.connect().ask_json("info"), r#"{"ok": true}"#);
}

#[test]
fn a_length_too_large_is_answered_once() {
    let (served, seen) = served(limits());
    let too_large = (
        b'J',
        br#"{"ok": false, "err": "too-large", "msg": "a request is at most 4096 bytes"}"#.to_vec(),
    );
    // One byte more than a request may have, and all of them sent.
    let mut client = served.connect();
    client.send(&[b'a'; 4097]);
    assert_eq!(client.receive().unwrap(), too_large);
    assert!(client.is_closed());
    // The largest length there is. Nothing of such a request is waited for.
    let mut client = served.connect();
    client.send_raw(&[0xff; 4]);
    assert_eq!(client.receive().unwrap(), too_large);
    assert!(client.is_closed());
    // 4096 bytes are read: the answer is about what they say.
    let mut client = served.connect();
    client.send(&[b'a'; 4096]);
    assert_error(&client.receive().unwrap(), "unknown-op");
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_cut_off_request_gets_no_answer() {
    let (served, seen) = served(Limits {
        idle: SHORT,
        ..limits()
    });
    // Cut off by the caller leaving.
    let mut client = served.connect();
    client.send_raw(&[10, 0, 0, 0, b'i', b'n', b'f']);
    drop(client);
    // Cut off by the caller waiting too long: the rest comes after the time limit.
    let started = Instant::now();
    let mut client = served.connect();
    client.send_raw(&[4, 0, 0, 0, b'i', b'n', b'f']);
    assert!(client.receive().is_err());
    let took = started.elapsed();
    assert!(took >= SHORT && took < SOON, "{took:?}");
    assert!(client.try_send_raw(b"o").is_err());
    assert!(seen.lock().unwrap().is_empty());
    assert_eq!(served.connect().ask_json("info"), r#"{"ok": true}"#);
}

#[test]
fn a_silent_caller_is_hung_up_on() {
    let (served, _seen) = served(Limits {
        idle: SHORT,
        ..limits()
    });
    let started = Instant::now();
    let mut silent = served.connect();
    // A caller that asks now and then is kept, for longer than the limit in all.
    let mut asking = served.connect();
    for _ in 0..6 {
        sleep(SHORT / 4);
        assert_eq!(asking.ask_json("info"), r#"{"ok": true}"#);
    }
    // No answer comes to the silent one, and no word: the connection is closed.
    assert!(silent.receive().is_err());
    let took = started.elapsed();
    assert!(took >= SHORT && took < SOON, "{took:?}");
    assert_eq!(asking.ask_json("info"), r#"{"ok": true}"#);
}

#[test]
fn a_caller_that_never_reads_is_given_up() {
    let served = Served::start(
        with(|_: &Caller, request: &Request| match request {
            // Far more than Windows holds for a caller that does not read.
            Request::Procs => Answer::Bytes(vec![7; 1 << 20].into()),
            other => stand_in(other),
        }),
        Limits {
            answer: SHORT,
            ..limits()
        },
    );
    let mut client = served.connect();
    let started = Instant::now();
    client.send(b"procs");
    // The caller does not read. The server gives up after its time limit and hangs up.
    assert!(client.hung_up_within(SOON));
    let took = started.elapsed();
    assert!(took >= SHORT && took < SOON, "{took:?}");
    // What was sent of the answer is gone with the connection: a part is never given.
    assert!(client.receive().is_err());
    // A caller that reads gets the whole of it.
    let mut reading = served.connect();
    let (kind, bytes) = reading.ask("procs");
    assert_eq!(kind, b'B');
    assert!(bytes == vec![7; 1 << 20]);
}

#[test]
fn too_large_an_answer_becomes_an_error() {
    let served = Served::start(
        with(|_: &Caller, request: &Request| match request {
            // With its kind byte, this is one byte more than an answer may have.
            Request::Book => Answer::Bytes(vec![1; MAX_ANSWER].into()),
            // And this is the most.
            Request::Procs => Answer::Bytes(vec![2; MAX_ANSWER - 1].into()),
            other => stand_in(other),
        }),
        limits(),
    );
    let mut client = served.connect();
    assert_eq!(
        client.ask_json("book"),
        r#"{"ok": false, "err": "too-large", "msg": "the answer is larger than 8 MiB"}"#
    );
    // Nothing of it was sent, so the connection goes on.
    assert_eq!(client.ask_json("info"), r#"{"ok": true}"#);
    let (kind, bytes) = client.ask("procs");
    assert_eq!(kind, b'B');
    assert!(bytes == vec![2; MAX_ANSWER - 1]);
    assert_eq!(client.ask_json("info"), r#"{"ok": true}"#);
}

#[test]
fn callers_are_served_side_by_side() {
    // The handler holds the answer to `clients` back until the test lets it go.
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let served = {
        let gate = Arc::clone(&gate);
        Served::start(
            with(move |_: &Caller, request: &Request| {
                if *request == Request::Clients {
                    let (open, opened) = &*gate;
                    let guard = open.lock().unwrap();
                    let (guard, _) = opened
                        .wait_timeout_while(guard, SOON, |open| !*open)
                        .unwrap();
                    assert!(*guard, "nobody let the answer go");
                }
                stand_in(&Request::Info)
            }),
            limits(),
        )
    };
    let mut waiting = served.connect();
    waiting.send(b"clients");
    // Other callers are answered meanwhile, each on a thread of their own.
    let mut others: Vec<Client> = (0..3).map(|_| served.connect()).collect();
    for round in 0..3 {
        for other in &mut others {
            assert_eq!(other.ask_json("info"), r#"{"ok": true}"#, "{round}");
        }
    }
    let (open, opened) = &*gate;
    *open.lock().unwrap() = true;
    opened.notify_all();
    assert_eq!(
        waiting.receive().unwrap(),
        (b'J', br#"{"ok": true}"#.to_vec())
    );
}

#[test]
fn the_33rd_caller_is_told_busy() {
    let (served, seen) = served(limits());
    assert_eq!(MAX_CONNECTIONS, 32);
    let mut callers: Vec<Client> = (0..MAX_CONNECTIONS).map(|_| served.connect()).collect();
    for (number, caller) in callers.iter_mut().enumerate() {
        assert_eq!(
            caller.ask_json(&format!("regions {number}")),
            format!(r#"{{"ok": true, "pid": {number}}}"#)
        );
    }
    // One more is told so at once, whether it asked for something or not, and is closed.
    for request in [None, Some("info")] {
        let mut one_more = served.connect();
        if let Some(request) = request {
            one_more.send(request.as_bytes());
        }
        assert_eq!(
            one_more.receive().unwrap(),
            (
                b'J',
                br#"{"ok": false, "err": "busy", "msg": "all 32 connections are in use"}"#.to_vec()
            )
        );
        assert!(one_more.is_closed());
    }
    assert_eq!(seen.lock().unwrap().len(), MAX_CONNECTIONS);
    // The 32 are served as before.
    for caller in &mut callers {
        assert_eq!(caller.ask_json("info"), r#"{"ok": true}"#);
    }
    // When one of them leaves, there is room for a new caller. The server may take a
    // moment to see that the caller left, and tells a new one busy until then.
    callers.pop();
    let give_up = Instant::now() + SOON;
    loop {
        let mut new = served.connect();
        let (kind, text) = new.ask("info");
        assert_eq!(kind, b'J');
        if text == br#"{"ok": true}"# {
            break;
        }
        assert_error(&(kind, text), "busy");
        assert!(Instant::now() < give_up, "no room after a caller left");
        sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_unnamed_caller_is_not_served() {
    let (served, seen) = served(limits());
    // A caller at anonymous level, one whose identity may change with each write, and one
    // that asked for no level at all: Windows does not say who they are when they connect.
    // Each of them sends a request. None gets an answer, and the handler sees none of them.
    for level in [
        Some(ANONYMOUS),
        Some(IDENTIFICATION | CONTEXT_TRACKING),
        None,
    ] {
        let mut client = Client::open_with(&served.name, RIGHTS, level).unwrap();
        send_if_open(&mut client, b"info");
        assert!(client.receive().is_err(), "{level:?}");
    }
    assert!(seen.lock().unwrap().is_empty());
    // A caller that opens the pipe as the document says is served.
    assert_eq!(served.connect().ask_json("info"), r#"{"ok": true}"#);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn the_stop_flag_ends_the_server() {
    let (served, _seen) = served(limits());
    let name = served.name.clone();
    // Connections in every state: one that never asked, one that asked and was answered,
    // and one in the middle of a request.
    let mut silent = served.connect();
    let mut answered = served.connect();
    assert_eq!(answered.ask_json("info"), r#"{"ok": true}"#);
    let mut halfway = served.connect();
    halfway.send_raw(&[4, 0, 0, 0, b'i']);
    assert_eq!(
        PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap_err(),
        PipeError::NameTaken
    );

    let (result, took) = served.stop();
    assert_eq!(result, Ok(()));
    assert!(took < Duration::from_secs(1), "{took:?}");
    // Every connection was closed, and the name is free again.
    assert!(silent.is_closed());
    assert!(answered.is_closed());
    assert!(halfway.is_closed());
    PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap();
}

#[test]
fn the_time_limits_of_the_document() {
    assert_eq!(
        Limits::default(),
        Limits {
            idle: Duration::from_secs(5 * 60),
            answer: Duration::from_secs(10),
            close: Duration::from_secs(2),
        }
    );
    // `serve` is `serve_with` with these.
    let name = unique_name();
    let server = PipeServer::create(&name, Access::InteractiveUsers, Owner::ThisAccount).unwrap();
    let stop = StopFlag::new().unwrap();
    let thread = {
        let stop = stop.clone();
        thread::spawn(move || {
            let handler = With(|_: &Caller, request: &Request| stand_in(request));
            serve(server, &handler, &stop)
        })
    };
    let mut client = Client::open(&name);
    assert_eq!(client.ask_json("info"), r#"{"ok": true}"#);
    // A request that cannot be read: the answer comes, and then the server waits for this
    // caller to close its end, as the caller here does.
    client = Client::open(&name);
    assert_error(&client.ask("nothing"), "unknown-op");
    drop(client);
    stop.set().unwrap();
    assert_eq!(thread.join().unwrap(), Ok(()));
}

/// Makes instances of a pipe that exists, as only a program of the pipe's own user or an
/// administrator can, until Windows has no room for another one.
fn use_up_the_instances(name: &str) -> Vec<OwnedHandle> {
    let path: Vec<u16> = format!(r"\\.\pipe\{name}")
        .encode_utf16()
        .chain([0])
        .collect();
    let mut instances = Vec::new();
    loop {
        // SAFETY: `path` is a UTF-16 string that ends with a zero, the security attributes
        // may be null, and the rest are numbers.
        let handle = unsafe {
            CreateNamedPipeW(
                path.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                0,
                MAX_CONNECTIONS as u32 + 2,
                0,
                0,
                0,
                null(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return instances;
        }
        // SAFETY: Windows just gave out this handle and nothing else holds it.
        instances.push(unsafe { OwnedHandle::from_raw_handle(handle) });
        assert!(instances.len() < 100, "no end to the instances");
    }
}

#[test]
fn a_server_that_cannot_go_on_says_why() {
    let (served, _seen) = served(limits());
    let mut first = served.connect();
    assert_eq!(first.ask_json("info"), r#"{"ok": true}"#);
    // Something else uses up every instance that the pipe may have. Then the server cannot
    // make the one on which it would wait for the caller after the next.
    let instances = use_up_the_instances(&served.name);
    assert_eq!(instances.len(), MAX_CONNECTIONS);
    // Callers come until one reaches the server's own instance and not one of the others.
    let mut callers = Vec::new();
    let give_up = Instant::now() + SOON;
    while !served.has_ended() {
        assert!(Instant::now() < give_up, "the server goes on");
        if let Ok(caller) = Client::open_once(&served.name, RIGHTS, Some(IDENTIFICATION)) {
            callers.push(caller);
        }
        sleep(Duration::from_millis(1));
    }
    // It ended all its connections, and says which Windows call failed and how.
    assert!(first.is_closed());
    let (result, _) = served.stop();
    assert_eq!(
        result,
        Err(PipeError::Windows(WinError {
            call: "CreateNamedPipeW",
            code: ALL_BUSY as u32
        }))
    );
}
