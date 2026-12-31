//! A connection leaves nothing behind: no handle and no thread. This test has a file, and
//! so a process, of its own: it counts the handles and the threads of the whole process,
//! and other tests would open and start theirs meanwhile.

mod common;

use ccomem_reader::json::Json;
use ccomem_reader::request::Request;
use ccomem_reader::{Answer, Limits};
use ccomem_win_read::Caller;
use common::client::{Client, ANONYMOUS, RIGHTS};
use common::{limits, Served, With, SHORT, SOON};
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

/// How many handles this test program holds open right now.
fn open_handles() -> u32 {
    let mut count = 0;
    // SAFETY: the first call only gives the fixed value that means "this process"; the
    // second is given that and a place for one number.
    let counted = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) };
    assert_ne!(counted, 0, "count the handles");
    count
}

/// How many threads this test program has right now.
fn threads() -> usize {
    // SAFETY: the call takes two numbers. The second is not looked at for a list of threads.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    assert_ne!(snapshot, INVALID_HANDLE_VALUE, "list the threads");
    // SAFETY: Windows just gave out this handle and nothing else holds it.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut count = 0;
    // SAFETY: the list is open, and `entry` may be written and says how long it is.
    let mut more = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) };
    while more != 0 {
        if entry.th32OwnerProcessID == std::process::id() {
            count += 1;
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) };
    }
    assert!(count > 0, "this test's own thread is not in the list");
    count
}

/// Waits until this program has no more threads than `most`: the thread of a connection
/// ends a moment after the caller has left. Gives back how many there are in the end.
fn threads_when_quiet(most: usize) -> usize {
    let give_up = Instant::now() + SOON;
    loop {
        let now = threads();
        if now <= most || Instant::now() >= give_up {
            return now;
        }
        sleep(Duration::from_millis(5));
    }
}

/// One connection from its start to its end. There are six kinds of round, for the ways
/// in which a connection can end.
fn round(served: &Served, number: usize) {
    match number % 6 {
        // The caller leaves at once.
        0 => drop(served.connect()),
        // A request and its answer.
        1 => assert_eq!(served.connect().ask_json("info"), r#"{"ok": true}"#),
        // A request whose answer the caller does not wait for.
        2 => served.connect().send(b"info"),
        // A request that is cut off.
        3 => served.connect().send_raw(&[9, 0, 0, 0, b'i']),
        // A request that cannot be read: the answer is read, and the caller leaves.
        4 => {
            let (kind, _) = served.connect().ask("nothing");
            assert_eq!(kind, b'J');
        }
        // A caller that Windows does not name: it is closed without a word.
        _ => {
            let mut client = Client::open_with(&served.name, RIGHTS, Some(ANONYMOUS)).unwrap();
            assert!(client.receive().is_err());
        }
    }
}

#[test]
fn no_handle_and_no_thread_is_left_behind() {
    let before_serving = threads();
    let handler = With(|_: &Caller, request: &Request| match request {
        // Far more than Windows holds for a caller that does not read.
        Request::Procs => Answer::Bytes(vec![7; 1 << 20].into()),
        _ => Answer::Json(Json::object([("ok", Json::from(true))])),
    });
    let served = Served::start(
        Arc::new(handler),
        Limits {
            answer: SHORT,
            close: SOON,
            ..limits()
        },
    );
    // The first rounds make Windows and this program open what they open only once.
    for number in 0..60 {
        round(&served, number);
    }
    // The server is one thread: the one that waits for callers.
    let threads_before = threads_when_quiet(before_serving + 1);
    assert!(
        threads_before <= before_serving + 1,
        "{before_serving} threads before the server, {threads_before} with it"
    );
    let handles_before = open_handles();

    for number in 0..2000 {
        round(&served, number);
    }

    // Fewer would be fine: Windows has helper threads of its own in a program, and they
    // end when they have had nothing to do for a while. More is something left behind.
    let threads_after = threads_when_quiet(threads_before);
    assert!(
        threads_after <= threads_before,
        "{threads_before} threads before, {threads_after} after"
    );
    let handles_after = open_handles();
    assert!(
        handles_after <= handles_before,
        "{handles_before} handles before, {handles_after} after"
    );

    // The count does see the thread of a connection: while callers are connected there
    // is one for each, and it ends with them.
    let mut callers: Vec<Client> = (0..8).map(|_| served.connect()).collect();
    for caller in &mut callers {
        assert_eq!(caller.ask_json("info"), r#"{"ok": true}"#);
    }
    assert!(threads() > threads_before);
    assert!(open_handles() > handles_before);
    drop(callers);
    assert!(threads_when_quiet(threads_before) <= threads_before);
    assert!(open_handles() <= handles_before);

    // A caller that asks for a large answer and never reads it. Its thread waits with the
    // answer, and ends when the time limit for an answer has passed, though the caller is
    // still there.
    let mut never_reads = served.connect();
    never_reads.send(b"procs");
    assert!(never_reads.hung_up_within(SOON));
    assert!(threads_when_quiet(threads_before) <= threads_before);
    // What is still open is the caller's own end.
    assert!(open_handles() <= handles_before + 1);
    drop(never_reads);
    assert!(open_handles() <= handles_before);
    let (result, _) = served.stop();
    assert_eq!(result, Ok(()));
    assert!(threads_when_quiet(before_serving) <= before_serving);
}
