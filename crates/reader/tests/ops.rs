//! The operations of both pipes, asked directly with made-up callers.

#[path = "common/game.rs"]
mod game;

use ccomem_reader::ops::{DataPipe, RawPipe, Reader};
use ccomem_reader::request::parse;
use ccomem_reader::store::Store;
use ccomem_reader::world::{BookSource, NoBooks, World};
use ccomem_reader::{Answer, Handler};
use ccomem_win_read::{Caller, StopFlag};
use game::driver::{Protect, StandIn};
use game::{character, game, open, owner, Folder, MadeUp, SOMEBODY_ELSE};
use std::time::Instant;

/// Everything a request needs, around one stand-in.
struct Bench {
    reader: Reader,
    folder: Folder,
    game: StandIn,
    me: Caller,
}

fn bench_with(books: impl FnOnce(&Caller) -> Box<dyn BookSource>) -> Bench {
    let game = game();
    let me = owner(&game);
    let folder = Folder::new();
    let reader = Reader {
        world: World::only(open(&game)).unwrap(),
        store: Store::open(&folder.0).unwrap(),
        books: books(&me),
        raw: false,
        stop: StopFlag::new().unwrap(),
    };
    Bench {
        reader,
        folder,
        game,
        me,
    }
}

fn bench() -> Bench {
    bench_with(|_| Box::new(NoBooks))
}

fn made_up() -> Bench {
    bench_with(|me| {
        Box::new(MadeUp {
            user: me.user_sid.clone(),
        })
    })
}

fn json(answer: Answer) -> String {
    match answer {
        Answer::Json(json) => json.to_string(),
        Answer::Bytes(bytes) => panic!("{} bytes and no JSON", bytes.len()),
    }
}

fn bytes(answer: Answer) -> Vec<u8> {
    match answer {
        Answer::Bytes(bytes) => bytes,
        Answer::Json(json) => panic!("no bytes but {json}"),
    }
}

/// The word of an error answer. It must have the three members of the document and no more.
fn word(answer: Answer) -> String {
    let text = json(answer);
    let rest = text
        .strip_prefix("{\"ok\": false, \"err\": \"")
        .unwrap_or_else(|| panic!("no error: {text}"));
    let (word, rest) = rest.split_once('"').unwrap();
    let msg = rest.strip_prefix(", \"msg\": \"").unwrap();
    assert!(msg.len() > 10 && msg.ends_with("\"}"), "{text}");
    word.to_string()
}

impl Bench {
    fn data_as(&self, caller: &Caller, request: &str) -> Answer {
        DataPipe(&self.reader).handle(caller, &parse(request.as_bytes()).unwrap())
    }

    fn raw_as(&self, caller: &Caller, request: &str) -> Answer {
        RawPipe(&self.reader).handle(caller, &parse(request.as_bytes()).unwrap())
    }

    fn data(&self, request: &str) -> String {
        json(self.data_as(&self.me, request))
    }

    fn raw(&self, request: &str) -> Answer {
        self.raw_as(&self.me, request)
    }

    fn rev(&self) -> u64 {
        self.reader.world.rev(&self.me.user_sid)
    }

    fn others(&self) -> [Caller; 2] {
        let me = &self.me;
        [
            Caller {
                user_sid: SOMEBODY_ELSE.to_string(),
                ..me.clone()
            },
            Caller {
                session: me.session + 1,
                ..me.clone()
            },
        ]
    }
}

#[test]
fn the_answers_are_these_texts() {
    let mut bench = bench();
    let (pid, rev) = (bench.game.pid(), bench.rev());
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        bench.data("info"),
        format!(
            "{{\"ok\": true, \"api\": 1, \"program\": \"{version}\", \
             \"builds\": {{\"serial\": 0}}, \"raw\": false, \"rev\": {rev}}}"
        )
    );
    assert_eq!(
        bench.data("clients"),
        format!(
            "{{\"ok\": true, \"clients\": [{{\"pid\": {pid}, \"build\": null, \
             \"known\": false, \"character\": null}}]}}"
        )
    );
    assert_eq!(
        bench.data("book"),
        format!(
            "{{\"ok\": true, \"rev\": {rev}, \"builds\": {{\"serial\": 0}}, \
             \"online\": [], \"characters\": []}}"
        )
    );
    assert_eq!(bench.data("skip 1002"), "{\"ok\": true}");
    assert_eq!(bench.data("unskip 1002"), "{\"ok\": true}");
    assert_eq!(
        json(bench.raw("procs")),
        format!("{{\"ok\": true, \"procs\": [{{\"pid\": {pid}, \"build\": null}}]}}")
    );
    bench.reader.raw = true;
    assert!(bench.data("info").contains("\"raw\": true, "));
}

#[test]
fn the_other_pipes_operations_are_unknown() {
    let bench = bench();
    let pid = bench.game.pid();
    for request in [
        "procs".to_string(),
        format!("regions {pid}"),
        format!("read {pid} 1000 4"),
        format!("read_many {pid} 1 1000 4"),
    ] {
        assert_eq!(word(bench.data_as(&bench.me, &request)), "unknown-op");
    }
    for request in ["info", "clients", "book", "skip 1", "unskip 1"] {
        assert_eq!(word(bench.raw(request)), "unknown-op");
    }
    assert_eq!(bench.folder.names(), [""; 0]);
}

#[test]
fn regions_are_what_windows_says() {
    let mut bench = bench();
    let block = bench.game.alloc(8192);
    let text = json(bench.raw(&format!("regions {}", bench.game.pid())));
    let list = text
        .strip_prefix("{\"ok\": true, \"regions\": [[")
        .and_then(|rest| rest.strip_suffix("]]}"))
        .unwrap();
    let rows: Vec<Vec<u64>> = list
        .split("], [")
        .map(|row| row.split(", ").map(|n| n.parse().unwrap()).collect())
        .collect();
    assert!(rows.iter().all(|row| row.len() == 4));
    // Its base, its size, "can be read and written" (4) and "private" (0x20000).
    assert!(rows.contains(&vec![block, 8192, 4, 0x20000]), "{text}");
}

#[test]
fn a_walk_ends_when_the_reader_stops() {
    let bench = bench();
    bench.reader.stop.set().unwrap();
    let answer = bench.raw(&format!("regions {}", bench.game.pid()));
    assert_eq!(word(answer), "busy");
}

#[test]
fn a_too_large_process_id_is_not_yours() {
    let bench = bench();
    for pid in ["4294967295", "4294967296", "18446744073709551616"] {
        assert_eq!(word(bench.raw(&format!("regions {pid}"))), "not-allowed");
    }
}

#[test]
fn a_read_is_all_or_an_error() {
    let mut bench = bench();
    let pid = bench.game.pid();
    let (first, second) = bench.game.alloc_touching(65536);
    let written: Vec<u8> = (0..=255).collect();
    bench.game.write(second - 128, &written);
    let read = |at: u64, len: u32| bench.raw(&format!("read {pid} {at:x} {len}"));
    assert_eq!(bytes(read(second - 128, 256)), written);
    assert_eq!(bytes(read(first, 65536)).len(), 65536);
    bench.game.protect(second, Protect::None);
    let read = |at: u64, len: u32| bench.raw(&format!("read {pid} {at:x} {len}"));
    assert_eq!(word(read(second, 4)), "unreadable");
    assert_eq!(word(read(second - 128, 256)), "unreadable");
    assert_eq!(bytes(read(second - 128, 128)), written[..128]);
    assert_eq!(word(read(u64::MAX - 1, 4)), "unreadable");
}

#[test]
fn many_ranges_give_bytes_or_the_marker() {
    let mut bench = bench();
    let pid = bench.game.pid();
    let good = bench.game.alloc(4096);
    let bad = bench.game.alloc(4096);
    bench.game.write(good, b"Alpha and Bravo");
    bench.game.protect(bad, Protect::None);
    let request = format!("read_many {pid} 3 {good:x} 5 {bad:x} 5 {:x} 5", good + 10);
    let mut expected = Vec::new();
    expected.extend([5, 0, 0, 0]);
    expected.extend(b"Alpha");
    expected.extend([0xFF; 4]);
    expected.extend([5, 0, 0, 0]);
    expected.extend(b"Bravo");
    assert_eq!(bytes(bench.raw(&request)), expected);
}

#[test]
fn a_client_that_ended_is_gone() {
    let mut bench = bench();
    let pid = bench.game.pid();
    let at = bench.game.alloc(4096);
    let requests = [
        format!("read {pid} {at:x} 4"),
        format!("read_many {pid} 1 {at:x} 4"),
        format!("regions {pid}"),
    ];
    assert_eq!(bytes(bench.raw(&requests[0])), [0; 4]);
    let rev = bench.rev();
    bench.game.kill();
    for request in &requests {
        assert_eq!(word(bench.raw(request)), "gone", "{request}");
    }
    bench.reader.world.tick(Instant::now()).unwrap();
    for request in &requests {
        assert_eq!(word(bench.raw(request)), "not-allowed", "{request}");
    }
    assert_eq!(bench.data("clients"), "{\"ok\": true, \"clients\": []}");
    assert!(bench.rev() > rev);
}

#[test]
fn another_caller_sees_nothing() {
    let mut bench = made_up();
    let pid = bench.game.pid();
    let at = bench.game.alloc(4096);
    for other in bench.others() {
        let clients = json(bench.data_as(&other, "clients"));
        assert_eq!(clients, "{\"ok\": true, \"clients\": []}");
        let procs = json(bench.raw_as(&other, "procs"));
        assert_eq!(procs, "{\"ok\": true, \"procs\": []}");
        // A client of somebody else, a program that is no client, the system itself, and a
        // number that no process has: one and the same answer.
        for pid in [pid, std::process::id(), 4, 4_294_967_291] {
            for request in [
                format!("regions {pid}"),
                format!("read {pid} {at:x} 4"),
                format!("read_many {pid} 1 {at:x} 4"),
            ] {
                let answer = bench.raw_as(&other, &request);
                assert_eq!(answer, bench.raw_as(&other, "regions 4"));
                assert_eq!(word(answer), "not-allowed");
            }
        }
    }
    // The owner gets the same answer for what is no client of theirs.
    for pid in [std::process::id(), 4, 4_294_967_291] {
        let answer = bench.raw(&format!("read {pid} {at:x} 4"));
        assert_eq!(word(answer), "not-allowed");
    }
    // Another user has another book.
    let [other, _] = bench.others();
    let book = json(bench.data_as(&other, "book"));
    assert_eq!(
        book,
        "{\"ok\": true, \"rev\": 0, \"builds\": {\"serial\": 7}, \"online\": [], \
         \"characters\": []}"
    );
}

#[test]
fn a_skipped_character_is_not_in_the_book() {
    let mut bench = made_up();
    let book = |bench: &Bench, online: &str, characters: &[String]| {
        format!(
            "{{\"ok\": true, \"rev\": {}, \"builds\": {{\"serial\": 7}}, \
             \"online\": [{online}], \"characters\": [{}]}}",
            bench.rev(),
            characters.join(", ")
        )
    };
    let alpha = character(1001, "Alpha");
    let bravo = character(1002, "Bravo");
    let charlie = character(1003, "Charlie");
    let all = [alpha.clone(), bravo.clone(), charlie.clone()];
    assert_eq!(bench.data("book"), book(&bench, "1001, 1003", &all));

    let before = bench.rev();
    assert_eq!(bench.data("skip 1001"), "{\"ok\": true}");
    let after = bench.rev();
    assert!(after > before);
    let rest = [bravo, charlie];
    assert_eq!(bench.data("book"), book(&bench, "1003", &rest));
    // A second time changes nothing, and neither does asking.
    assert_eq!(bench.data("skip 1001"), "{\"ok\": true}");
    bench.data("info");
    bench.data("clients");
    assert_eq!(bench.rev(), after);

    // Another user's list is their own.
    let [other, _] = bench.others();
    json(bench.data_as(&other, "skip 1003"));
    assert_eq!(bench.rev(), after);
    assert_eq!(bench.data("book"), book(&bench, "1003", &rest));

    bench.reader.store = Store::open(&bench.folder.0).unwrap();
    assert_eq!(bench.data("book"), book(&bench, "1003", &rest));
    assert_eq!(bench.data("unskip 1001"), "{\"ok\": true}");
    assert!(bench.rev() > after);
    assert_eq!(bench.data("book"), book(&bench, "1001, 1003", &all));
}

#[test]
fn an_ill_formed_user_gets_nothing() {
    let bench = made_up();
    for user in ["", "S-1-5-18/../x", "..", "S-1-5-18\0"] {
        let caller = Caller {
            user_sid: user.to_string(),
            ..bench.me.clone()
        };
        for request in ["info", "clients", "book", "skip 1001", "unskip 1001"] {
            assert_eq!(word(bench.data_as(&caller, request)), "not-allowed");
        }
        assert_eq!(word(bench.raw_as(&caller, "procs")), "not-allowed");
    }
    assert_eq!(bench.folder.names(), [""; 0]);
}
