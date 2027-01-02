//! The whole reader: the built program, a stand-in with a believable game client in its memory,
//! and callers on the pipes. Every wait has a time limit.

#[path = "common/alpha.rs"]
mod alpha;
#[path = "../../../tools/pipeclient/client.rs"]
mod client;
#[path = "../../core/tests/common/costly.rs"]
mod costly;
#[path = "common/game.rs"]
mod game;
#[path = "common/program.rs"]
mod program;
#[path = "common/ring.rs"]
mod ring;
#[path = "common/shape.rs"]
mod shape;

use alpha::{alpha, item, Playing, MAP};
use ccomem_core::ring::RingShape;
use client::Client;
use game::{driver, game, lay, Folder};
use program::{refused_as_administrator, Running};
use shape::Value;
use std::os::windows::io::AsRawHandle;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Threading::GetProcessHandleCount;

const fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

/// Asks this again and again until it gives something. It must do so within the time.
fn within<T>(time: Duration, what: &str, mut ask: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(answer) = ask() {
            return answer;
        }
        assert!(started.elapsed() < time, "{what}: not within {time:?}");
        sleep(Duration::from_millis(50));
    }
}

/// Holds that this is so for the whole of the time.
fn throughout(time: Duration, what: &str, mut is_so: impl FnMut() -> bool) {
    let started = Instant::now();
    while started.elapsed() < time {
        assert!(is_so(), "{what}: not after {:?}", started.elapsed());
        sleep(Duration::from_millis(100));
    }
}

/// A character in the book, checked against the document.
fn character(caller: &mut Client, uid: u64) -> Option<Value> {
    shape::book(&caller.ask_json("book")).remove(&uid)
}

/// A section of that character.
fn section(caller: &mut Client, uid: u64, name: &str) -> Option<Value> {
    let character = character(caller, uid)?;
    character.at("sections").object().get(name).cloned()
}

fn uids(section: &Value) -> Vec<u64> {
    let items = section.at("items").array().iter();
    items.map(|one| one.at("uid").number()).collect()
}

fn amount(caller: &mut Client, uid: u64, name: &str) -> Option<u64> {
    Some(section(caller, uid, name)?.at("amount").number())
}

/// Whether a file in the folder holds these bytes.
fn on_disk(folder: &Folder, bytes: &[u8]) -> bool {
    folder.names().iter().any(|name| {
        let file = std::fs::read(folder.0.join(name)).unwrap_or_default();
        file.windows(bytes.len()).any(|part| part == bytes)
    })
}

/// The members of `game_clients` in an answer of `info`.
fn counts(caller: &mut Client) -> Value {
    let info = shape::json(&caller.ask_json("info"));
    info.at("game_clients").clone()
}

#[test]
fn the_whole_reader() {
    if refused_as_administrator() {
        return;
    }
    let mut game = game();
    let mut playing = Playing::start(&mut game, alpha());
    let (pid, uid) = (game.pid(), playing.world.uid);
    let warehouse = format!("warehouse:{MAP}");
    let folder = Folder::new();
    let mut reader = Running::start(pid, &folder, &["--raw"]);
    let (data, raw) = (reader.name("data pipe: "), reader.name("raw pipe: "));
    let caller = &mut Client::open(&data);

    // Alpha is there, with all that they wear and carry.
    let alpha = within(seconds(3), "the character", || character(caller, uid));
    assert_eq!(alpha.at("name").text(), "Alpha");
    assert_eq!(alpha.at("level").number(), 120);
    let sections = alpha.at("sections").object();
    let names: Vec<&str> = sections.keys().map(String::as_str).collect();
    assert_eq!(names, ["bag", "silver", "worn"]);
    assert_eq!(uids(&sections["bag"]), [7_100_001, 7_100_002, 7_100_003]);
    assert_eq!(sections["silver"].at("amount").number(), 54_321);
    let pieces = sections["worn"].at("pieces").array();
    let worn = |place: usize, name: &str| pieces[place].at(name).number();
    let (hand, ring) = (3, 5);
    for (place, piece) in pieces.iter().enumerate() {
        assert_eq!(*piece == Value::Null, ![hand, ring].contains(&place));
    }
    assert_eq!(
        (worn(hand, "uid"), worn(ring, "uid")),
        (7_200_001, 7_200_002)
    );
    let numbers = ["type", "plus", "dura", "max_dura", "socket1", "socket2"];
    let numbers = numbers.map(|name| worn(hand, name));
    assert_eq!(numbers, [410_339, 5, 4_200, 7_000, 13, 255]);
    let numbers = ["enchant", "legendary", "effect"].map(|name| worn(hand, name));
    assert_eq!(numbers, [77, 0, 200]);

    // The one client is known, and so is who plays in it. The header of a stand-in is not the
    // game's, so it is not read.
    let clients = format!(
        "{{\"ok\": true, \"clients\": [{{\"pid\": {pid}, \"build\": \"1108\", \
         \"known\": true, \"image\": null, \"character\": {uid}}}]}}"
    );
    assert_eq!(caller.ask_json("clients"), clients);
    let told = counts(caller);
    for (name, count) in [("seen", 1), ("read", 1), ("refused", 0), ("elevated", 0)] {
        assert_eq!(told.at(name).number(), count, "{name}");
    }
    assert!(told.at("own_message").array().is_empty());

    // The raw pipe says where all this lies.
    let on_raw = &mut Client::open(&raw);
    let places = format!(
        "{{\"ok\": true, \"build\": \"1108\", \"hero\": \"{:x}\", \"ring\": \"{:x}\", \
         \"ring_size\": {}}}",
        playing.world.record,
        playing.ring.start,
        RingShape::default().size
    );
    within(seconds(20), "the receive buffer", || {
        (on_raw.ask_json(&format!("where {pid}")) == places).then_some(())
    });
    let other = on_raw.ask_json("where 4");
    assert_eq!(other, on_raw.ask_json("regions 4"));
    assert!(other.contains("\"not-allowed\""), "{other}");

    // Messages: Alpha opens a warehouse, and has other silver than before.
    playing.hear(&mut game, ring::list(&[7_300_001, 7_300_002]));
    playing.hear(&mut game, ring::gold(8_800));
    playing.world.silver = 60_000;
    playing.show(&mut game);
    playing.hear(&mut game, ring::attribute(uid, 5, 60_000));
    within(seconds(2), "the messages", || {
        let listed = uids(&section(caller, uid, &warehouse)?) == [7_300_001, 7_300_002];
        let gold = amount(caller, uid, "warehouse_gold") == Some(8_800);
        let silver = amount(caller, uid, "silver") == Some(60_000);
        (listed && gold && silver).then_some(())
    });
    let own = counts(caller);
    assert_eq!(
        own.at("own_message").array(),
        [Value::Number(u64::from(pid))]
    );

    // The bag changes.
    playing.world.bag.push(item(7_100_004));
    playing.show(&mut game);
    within(seconds(3), "the changed bag", || {
        let bag = uids(&section(caller, uid, "bag")?);
        (bag == [7_100_001, 7_100_002, 7_100_003, 7_100_004]).then_some(())
    });

    // The memory is emptied and no message says why, as when a client logs out.
    sleep(seconds(3));
    let bag = std::mem::take(&mut playing.world.bag);
    playing.world.silver = 0;
    playing.show(&mut game);
    throughout(seconds(5), "what was kept", || {
        amount(caller, uid, "silver") == Some(60_000)
            && section(caller, uid, "bag").is_some_and(|bag| uids(&bag).len() == 4)
    });
    // The game's own word is believed.
    playing.hear(&mut game, ring::attribute(uid, 5, 0));
    within(seconds(3), "no silver", || {
        (amount(caller, uid, "silver") == Some(0)).then_some(())
    });
    playing.world.bag = bag;
    playing.show(&mut game);

    // Another reader finds the warehouse in the file, and sees Alpha again.
    assert_eq!(reader.close().0, Some(0));
    assert!(on_disk(&folder, b"Alpha"));
    let mut reader = Running::start(pid, &folder, &[]);
    let caller = &mut Client::open(&reader.name("data pipe: "));
    let kept = section(caller, uid, &warehouse).unwrap();
    assert_eq!(uids(&kept), [7_300_001, 7_300_002]);
    let is_online = |caller: &mut Client| {
        let book = shape::json(&caller.ask_json("book"));
        (book.at("online").array() == [Value::Number(uid)]).then_some(())
    };
    within(seconds(3), "Alpha again", || is_online(caller));
    assert_eq!(section(caller, uid, &warehouse), Some(kept));

    // A skipped character is nowhere, and stays away from the next reader too.
    let done = "{\"ok\": true}";
    assert_eq!(caller.ask_json(&format!("skip {uid}")), done);
    assert_eq!(character(caller, uid), None);
    assert!(!on_disk(&folder, b"Alpha"));
    assert_eq!(reader.close().0, Some(0));
    let mut reader = Running::start(pid, &folder, &[]);
    let caller = &mut Client::open(&reader.name("data pipe: "));
    within(seconds(3), "the client", || {
        (counts(caller).at("read").number() == 1).then_some(())
    });
    throughout(seconds(3), "a skipped character", || {
        character(caller, uid).is_none() && is_online(caller).is_none()
    });
    // Nothing was kept of it, so it comes back with what is read now and nothing older.
    assert_eq!(caller.ask_json(&format!("unskip {uid}")), done);
    let alpha = within(seconds(3), "the character", || character(caller, uid));
    assert!(alpha.at("sections").object().contains_key("bag"));
    assert!(!alpha.at("sections").object().contains_key(&warehouse));
    assert_eq!(reader.close().0, Some(0));
    assert!(!reader.log().contains("Alpha"));
}

#[test]
fn an_unknown_record_is_not_read() {
    if refused_as_administrator() {
        return;
    }
    let mut game = game();
    let world = lay(&mut game, alpha());
    game.write(world.record, &[0x11; 8]);
    let folder = Folder::new();
    let mut reader = Running::start(game.pid(), &folder, &["--raw"]);
    let caller = &mut Client::open(&reader.name("data pipe: "));
    let raw = reader.name("raw pipe: ");
    within(seconds(3), "the state", || {
        (counts(caller).at("unknown_build").number() == 1).then_some(())
    });
    throughout(seconds(3), "an unknown build", || {
        shape::book(&caller.ask_json("book")).is_empty() && counts(caller).at("read").number() == 0
    });
    let clients = caller.ask_json("clients");
    let unknown = "\"build\": null, \"known\": false, \"image\": null, \"character\": null}";
    assert!(clients.contains(unknown), "{clients}");
    let places = Client::open(&raw).ask_json(&format!("where {}", game.pid()));
    assert!(places.contains("\"hero\": null, \"ring\": null"));
    assert_eq!(reader.close().0, Some(0));
    assert!(!on_disk(&folder, b"Alpha"));
}

/// A game client whose memory was made to cost a search as much time as it can.
#[test]
fn a_costly_client_holds_nobody_up() {
    if refused_as_administrator() {
        return;
    }
    // With the client still there when the reader has to end, and with it gone.
    for goes in [false, true] {
        let mut game = game();
        let world = lay(&mut game, alpha());
        let bytes = costly::costly_block();
        let block = game.alloc(bytes.len());
        for (part, bytes) in bytes.chunks(0x1000).enumerate() {
            game.write(block + 0x1000 * part as u64, bytes);
        }
        let folder = Folder::new();
        let mut reader = Running::start(game.pid(), &folder, &[]);
        let caller = &mut Client::open(&reader.name("data pipe: "));
        within(seconds(3), "the character", || character(caller, world.uid));
        // The search begins with the character. By now it is under way.
        sleep(seconds(1));
        if goes {
            game.kill();
            sleep(Duration::from_millis(500));
        }
        let (status, took) = reader.close();
        assert_eq!(status, Some(0));
        assert!(took < seconds(3), "{took:?}");
        assert!(on_disk(&folder, b"Alpha"));
    }
}

/// How many handles the reader holds open.
fn handles(reader: &Running) -> u32 {
    let mut count = 0;
    // SAFETY: the handle of the child is open for as long as it is borrowed, and `count` is a
    // place for one number.
    let counted = unsafe { GetProcessHandleCount(reader.child.as_raw_handle(), &mut count) };
    assert_ne!(counted, 0, "count the handles");
    count
}

#[test]
fn a_client_is_closed_and_opened_again() {
    if refused_as_administrator() {
        return;
    }
    let mut game = game();
    let playing = Playing::start(&mut game, alpha());
    let uid = playing.world.uid;
    let folder = Folder::new();
    let mut reader = Running::start(game.pid(), &folder, &["--keep", "2"]);
    let data = reader.name("data pipe: ");
    let closed = |reader: &Running| {
        let line = format!("3 ClientClosed {}\n", game.pid());
        reader.log().matches(&line).count()
    };
    let mut caller = Client::open(&data);
    within(seconds(3), "the character", || character(&mut caller, uid));
    throughout(seconds(4), "open while asked for", || closed(&reader) == 0);
    drop(caller);
    sleep(seconds(1));
    let before = handles(&reader);
    assert_eq!(closed(&reader), 0);
    within(seconds(6), "the end of it", || {
        (closed(&reader) == 1 && handles(&reader) < before).then_some(())
    });

    // The next program finds the book at once, and the client is opened again.
    let mut caller = Client::open(&data);
    assert!(character(&mut caller, uid).is_some());
    within(seconds(3), "the client again", || {
        (counts(&mut caller).at("read").number() == 1).then_some(())
    });
    assert_eq!(reader.close().0, Some(0));
}

#[test]
fn the_example_ends_with_its_input() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let test = std::env::current_exe().unwrap();
    // Cargo builds the examples when it runs all the tests of a package.
    let built = |folder: &std::path::Path| folder.join("examples").join("standin.exe");
    let mut above = test.ancestors().map(built);
    let example = above
        .find(|path| path.is_file())
        .expect("the example standin: run `cargo test` without the name of a test file");
    use std::os::windows::process::CommandExt;
    let mut child = Command::new(example)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .creation_flags(driver::CREATE_NO_WINDOW)
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
    // Nothing is asserted before its input is closed: with that it ends in any case.
    let line = out.next();
    drop(child.stdin.take());
    let status = child.wait().unwrap();
    let line = line.unwrap().unwrap();
    let pid = line.strip_prefix("stand-in: ").unwrap();
    assert!(pid.parse::<u32>().is_ok_and(|pid| pid > 0), "{line}");
    assert!(status.success());
}
