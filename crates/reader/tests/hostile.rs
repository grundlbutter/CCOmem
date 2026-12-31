//! Attacks on the reader: callers and game clients that do what no honest one does.
//!
//! Some of these need a game client that the shared stand-in cannot play. For those this
//! test program starts a copy of itself under the game's name, which runs only the test
//! [`stand_in`] and there plays the part that it is given.

mod common;
#[path = "common/game.rs"]
mod game;

use ccomem_reader::ops::{RawPipe, Reader};
use ccomem_reader::request::{parse, Request};
use ccomem_reader::store::Store;
use ccomem_reader::world::{NoBooks, World};
use ccomem_reader::{Answer, Handler, Limits};
use ccomem_win_read::{Caller, GameProcess, Owner, StopFlag, GAME_CLIENT, MAX_CONNECTIONS};
use common::client::Client;
use common::{limits, Served, With};
use game::driver::CREATE_NO_WINDOW;
use game::Folder;
use std::io::{BufRead, BufReader, Read};
use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::ptr::null;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, VirtualAlloc, VirtualProtect, FILE_MAP_WRITE, MEM_COMMIT,
    MEM_RESERVE, PAGE_GUARD, PAGE_READONLY, PAGE_READWRITE,
};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Tells a copy of this program which part to play.
const PART: &str = "CCOMEM_TEST_PART";

/// How many views the client with many regions maps. Each view becomes 16 regions.
const VIEWS: usize = 25_000;

/// Not a test of its own: the part of a game client, in a copy of this program.
#[test]
fn stand_in() {
    let Ok(part) = std::env::var(PART) else {
        return;
    };
    let told = match part.as_str() {
        "guard" => guard_page(),
        "regions" => many_regions(),
        _ => 0,
    };
    println!("\nready {told}");
    // The test ends this program by closing its input.
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
    std::process::exit(if part == "ends-with-259" { 259 } else { 0 });
}

/// Makes one guard page and gives back its address.
fn guard_page() -> usize {
    let kind = MEM_COMMIT | MEM_RESERVE;
    // SAFETY: Windows chooses the address. The rest are numbers.
    let page = unsafe { VirtualAlloc(null(), 4096, kind, PAGE_READWRITE | PAGE_GUARD) };
    assert!(!page.is_null());
    page as usize
}

/// Maps the same 64 KiB many times and gives every second page another protection. That
/// takes little memory and makes 16 regions of each view.
fn many_regions() -> usize {
    // SAFETY: no file, no security and no name are given. The rest are numbers.
    let shared = unsafe {
        CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            null(),
            PAGE_READWRITE,
            0,
            65536,
            null(),
        )
    };
    assert!(!shared.is_null());
    for _ in 0..VIEWS {
        // SAFETY: the mapping is open, and Windows chooses the address.
        let view = unsafe { MapViewOfFile(shared, FILE_MAP_WRITE, 0, 0, 0) };
        assert!(!view.Value.is_null());
        for page in (0..16).step_by(2) {
            let mut before = 0;
            // SAFETY: the page lies in the view just made, and nothing uses its bytes.
            let changed = unsafe {
                let at = view.Value.cast::<u8>().add(page * 4096);
                VirtualProtect(at.cast(), 4096, PAGE_READONLY, &mut before)
            };
            assert_ne!(changed, 0);
        }
    }
    VIEWS * 16
}

/// A copy of this program that plays a game client. Dropping it ends it.
struct Played {
    child: Child,
    told: u64,
    _folder: Folder,
}

impl Played {
    fn start(part: &str) -> Played {
        let folder = Folder::new();
        let program = folder.0.join(GAME_CLIENT);
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let child = Command::new(&program)
            .args(["--exact", "stand_in", "--nocapture"])
            .env(PART, part)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        let mut played = Played {
            child,
            told: 0,
            _folder: folder,
        };
        let out = BufReader::new(played.child.stdout.take().unwrap());
        let ready = out
            .lines()
            .find_map(|line| Some(line.unwrap().strip_prefix("ready ")?.to_string()));
        played.told = ready.unwrap().parse().unwrap();
        played
    }

    /// A reader that has this one client, and the caller it belongs to.
    fn reader(&self, folder: &Folder) -> (Reader, Caller) {
        let process = GameProcess::open(self.child.id()).unwrap();
        let me = Caller {
            pid: 1,
            session: process.session().unwrap(),
            user_sid: process.user().unwrap(),
        };
        let reader = Reader {
            world: World::only(process).unwrap(),
            store: Store::open(&folder.0, Owner::ThisAccount).unwrap(),
            books: Box::new(NoBooks),
            raw: true,
            stop: StopFlag::new().unwrap(),
        };
        (reader, me)
    }
}

impl Drop for Played {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Windows may hold the program file for a moment longer.
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The most memory that this test program has had so far, in bytes.
fn most_memory() -> usize {
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: the first call gives the value that means "this process", and `counters` may
    // be written and is as long as the size given.
    let got = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    assert_ne!(got, 0);
    counters.PeakPagefileUsage
}

fn raw(reader: &Reader, me: &Caller, request: &str) -> Answer {
    RawPipe(reader).handle(me, &parse(request.as_bytes()).unwrap())
}

/// An answer has at most 8 MiB. So a client with very many regions must not make the reader
/// take many times that: a program that gets no memory ends, and any program of the person
/// may carry the game's name and have as many regions as it likes.
#[test]
fn many_regions_take_little_memory() {
    let played = Played::start("regions");
    let folder = Folder::new();
    let (reader, me) = played.reader(&folder);
    let (before, started) = (most_memory(), Instant::now());
    let answer = raw(&reader, &me, &format!("regions {}", played.child.id()));
    let taken = most_memory().saturating_sub(before) >> 20;
    let time = started.elapsed();
    drop(answer);
    println!("{} regions: {taken} MiB, {time:?}", played.told);
    assert!(taken < 32, "{taken} MiB for one answer, in {time:?}");
}

/// The reader only reads. A guard page that somebody asks for must still be one afterwards:
/// the stack of a thread grows by them.
#[test]
fn a_guard_page_stays_one() {
    let played = Played::start("guard");
    let folder = Folder::new();
    let (reader, me) = played.reader(&folder);
    let protection = || {
        let client = reader.world.client(&me, played.child.id()).unwrap();
        let regions = client.process().regions().unwrap();
        let page = regions.iter().find(|region| region.base == played.told);
        page.unwrap().protect
    };
    assert_eq!(protection(), PAGE_READWRITE | PAGE_GUARD);
    let request = format!("read {} {:x} 16", played.child.id(), played.told);
    let answer = raw(&reader, &me, &request);
    let after = protection();
    assert_eq!(
        after,
        PAGE_READWRITE | PAGE_GUARD,
        "the read answered {answer:?}"
    );
}

/// A client that ended is dropped, also when it ended with the number 259, which Windows
/// uses for "still runs".
#[test]
fn a_client_that_ended_with_259_is_dropped() {
    let mut played = Played::start("ends-with-259");
    let folder = Folder::new();
    let (reader, me) = played.reader(&folder);
    drop(played.child.stdin.take());
    assert_eq!(played.child.wait().unwrap().code(), Some(259));
    reader.world.tick(Instant::now()).unwrap();
    assert_eq!(reader.world.clients_of(&me).len(), 0);
}

/// A folder that has the name of a list is no list, and no reason not to start.
#[test]
fn a_folder_in_the_place_of_a_list() {
    let folder = Folder::new();
    std::fs::create_dir(folder.0.join("skip-S-1-5-18.txt")).unwrap();
    let opened = Store::open(&folder.0, Owner::ThisAccount);
    assert!(opened.is_ok(), "{opened:?}");
}

fn answering() -> Arc<With<impl Fn(&Caller, &Request) -> Answer + Sync>> {
    Arc::new(With(|_: &Caller, _: &Request| {
        Answer::Bytes(vec![7].into())
    }))
}

/// Callers that were hung up on and never close their end take no room from others.
#[test]
fn callers_that_never_close_take_no_room() {
    let served = Served::start(
        answering(),
        Limits {
            close: Duration::from_millis(5),
            ..limits()
        },
    );
    let mut kept = Vec::new();
    for _ in 0..3 * MAX_CONNECTIONS {
        let mut caller = served.connect();
        caller.send(b"no-such-word");
        assert_eq!(caller.receive().unwrap().0, b'J');
        kept.push(caller);
    }
    assert!(kept.iter_mut().all(Client::is_closed));
    assert_eq!(served.connect().ask("info"), (b'B', vec![7]));
    assert!(!served.has_ended());
}

/// A caller who is told "busy" and does not close their end keeps nobody else waiting.
#[test]
fn a_busy_caller_does_not_block_the_door() {
    let served = Served::start(answering(), Limits::default());
    let mut callers: Vec<Client> = (0..MAX_CONNECTIONS).map(|_| served.connect()).collect();
    for caller in &mut callers {
        assert_eq!(caller.ask("info").0, b'B');
    }
    let mut one_more = served.connect();
    assert_eq!(one_more.receive().unwrap().0, b'J');
    // All 32 places are free again, and only the caller without a place still holds on.
    callers.clear();
    let started = Instant::now();
    assert_eq!(served.connect().ask("info").0, b'B');
    let time = started.elapsed();
    assert!(time < Duration::from_secs(1), "a caller waited {time:?}");
}

/// Frames and numbers at every edge, sent through a real pipe to the real operations.
#[test]
fn awkward_requests_get_one_answer_each() {
    let played = Played::start("plain");
    let folder = Folder::new();
    let (reader, me) = played.reader(&folder);
    let pid = played.child.id();
    let handler = With(move |caller: &Caller, request: &Request| {
        assert_eq!(
            (caller.session, &caller.user_sid),
            (me.session, &me.user_sid)
        );
        RawPipe(&reader).handle(caller, request)
    });
    let served = Served::start(Arc::new(handler), limits());
    let word = |answer: (u8, Vec<u8>)| {
        assert_eq!(answer.0, b'J');
        let text = String::from_utf8(answer.1).unwrap();
        let rest = text.strip_prefix(r#"{"ok": false, "err": ""#).unwrap();
        rest.split('"').next().unwrap().to_string()
    };

    // Two requests in one write, and ranges at the end of the address space.
    let mut caller = served.connect();
    let read = format!("read {pid} ffffffffffffffff 65536");
    let mut both = Vec::new();
    for request in [read.as_str(), "procs"] {
        both.extend((request.len() as u32).to_le_bytes());
        both.extend(request.as_bytes());
    }
    caller.send_raw(&both);
    assert_eq!(word(caller.receive().unwrap()), "unreadable");
    assert_eq!(caller.receive().unwrap().0, b'J');
    let many = format!("read_many {pid} 64{}", " ffffffffffffffff 16384".repeat(64));
    assert_eq!(caller.ask(&many), (b'B', vec![0xFF; 256]));
    assert_eq!(
        word(caller.ask(&format!("read {pid} 7fffffff0000 65536"))),
        "unreadable"
    );

    // Each of these ends its connection after the one answer.
    let bad = [
        (String::new(), "bad-request"),
        (format!("read {pid} 0 65537"), "too-large"),
        (format!("read {pid} 0 99999999999999999999999"), "too-large"),
        (
            format!("read_many {pid} 64{}", " 0 1048576".repeat(64)),
            "too-large",
        ),
        (format!("read_many {pid} 2 0 4"), "bad-request"),
        (format!("read_many {pid} 4294967297 0 4"), "too-large"),
    ];
    for (request, expected) in bad {
        let mut caller = served.connect();
        assert_eq!(word(caller.ask(&request)), expected, "{request}");
        assert!(caller.is_closed(), "{request}");
    }
    for length in [4097_u32, u32::MAX] {
        let mut caller = served.connect();
        caller.send_raw(&length.to_le_bytes());
        assert_eq!(word(caller.receive().unwrap()), "too-large");
    }
    assert!(!served.has_ended());
}
