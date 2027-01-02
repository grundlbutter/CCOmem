//! The whole way: stand-ins that run with a made-up game in their memory, the loop of the
//! reader, and callers on its pipe.

#[path = "../../../tools/pipeclient/client.rs"]
mod client;
#[path = "common/game.rs"]
mod game;
#[path = "common/ring.rs"]
mod ring;

use ccomem_core::builds::{all, Way};
use ccomem_core::source::testkit::{World as FakeWorld, WorldItem};
use ccomem_reader::run::{run, Ends, Setup};
use ccomem_reader::world::World;
use ccomem_win_read::{Found, GameProcess, Owner, StopFlag};
use client::{unique_name, Client};
use game::driver::StandIn;
use game::{game, lay, open, owner, Folder};
use ring::FakeRing;
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

fn item(uid: u64) -> WorldItem {
    WorldItem {
        uid,
        type_id: 1_088_000,
        ..WorldItem::default()
    }
}

/// Alpha, who carries one item, wears another and has something in a warehouse.
fn alpha() -> FakeWorld {
    let mut world = FakeWorld::new(&all()[0]);
    world.map_id = 1002;
    world.bag = vec![item(7_100_001)];
    world.worn[5] = Some(item(7_200_001));
    world
}

fn lay_ring(game: &mut StandIn) -> FakeRing {
    let block = game.alloc(ring::BLOCK);
    let (ring, writes) = FakeRing::new(block);
    put(game, &writes);
    ring
}

fn put(game: &mut StandIn, writes: &[(u64, Vec<u8>)]) {
    for (addr, bytes) in writes.iter().filter(|(_, bytes)| !bytes.is_empty()) {
        game.write(*addr, bytes);
    }
}

/// Runs a reader over this world while `test` talks to it. Gives back how long its end took.
fn reading(world: World, folder: &Folder, test: impl FnOnce(&str)) -> Duration {
    let data = unique_name();
    let setup = Setup {
        world,
        folder: folder.0.clone(),
        data_pipe: data.clone(),
        raw_pipe: Some(raw_name(&data)),
        owner: Owner::ThisAccount,
        ends: None,
    };
    let stop = StopFlag::new().unwrap();
    /// Ends the reader also when the test fails.
    struct End(StopFlag);
    impl Drop for End {
        fn drop(&mut self) {
            let _ = self.0.set();
        }
    }
    let (tell, ready) = channel();
    thread::scope(|scope| {
        let end = End(stop.clone());
        let running = scope.spawn(|| run(setup, &stop, move || tell.send(()).unwrap()));
        ready.recv().unwrap();
        test(&data);
        let started = Instant::now();
        drop(end);
        running.join().unwrap().unwrap();
        started.elapsed()
    })
}

/// The name of the raw pipe of the reader with this data pipe.
fn raw_name(data: &str) -> String {
    format!("{data}-raw")
}

/// Waits until the client's receive buffer is found. What came into it before is history.
fn wait_for_ring(data: &str, pid: u32) {
    let mut caller = Client::open(&raw_name(data));
    let started = Instant::now();
    loop {
        let place = caller.ask_json(&format!("where {pid}"));
        if !place.contains("\"ring\": null") {
            assert!(place.contains("\"ring\": \""), "{place}");
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "{place}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// Asks for the book until it holds all of this.
fn wait_for(caller: &mut Client, parts: &[&str]) -> Duration {
    let started = Instant::now();
    loop {
        let book = caller.ask_json("book");
        if parts.iter().all(|part| book.contains(part)) {
            return started.elapsed();
        }
        assert!(started.elapsed() < Duration::from_secs(20), "{book}");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn the_book_shows_a_running_client() {
    let mut game = game();
    let mut ring = lay_ring(&mut game);
    let mut world = lay(&mut game, alpha());
    let folder = Folder::new();
    let mut last = String::new();
    let only = World::only(open(&game)).unwrap();
    let time = reading(only, &folder, |data| {
        let mut caller = Client::open(data);
        wait_for(&mut caller, &["\"Alpha\"", "7100001", "7200001"]);
        let clients = caller.ask_json("clients");
        // The header of a stand-in is not the game's, so it is not read.
        let known = format!(
            "\"build\": \"1108\", \"known\": true, \"image\": null, \"character\": {}}}",
            world.uid
        );
        assert!(clients.contains(&known), "{clients}");
        let mut rev = caller.ask_json("info");
        assert!(
            rev.contains("\"serial\": 2") && rev.contains("\"read\": 1"),
            "{rev}"
        );
        assert!(rev.contains("\"own_message\": []"));

        // They open a warehouse.
        wait_for_ring(data, game.pid());
        for (number, payload) in [
            ring::attribute(world.uid, 5, world.silver),
            ring::list(&[7_300_001]),
            ring::deposit(7_300_002),
        ] {
            put(&mut game, &ring.push(number, &payload));
        }
        wait_for(&mut caller, &["7300001", "7300002"]);
        let now = caller.ask_json("info");
        assert_ne!(now, rev);
        assert!(
            now.contains(&format!("\"own_message\": [{}]", game.pid())),
            "{now}"
        );
        rev = now;

        // The bag changes, and that is there soon.
        world.bag.push(item(7_100_002));
        game::write(&mut game, &world);
        assert!(wait_for(&mut caller, &["7100002"]) < Duration::from_secs(10));
        assert_ne!(caller.ask_json("info"), rev);

        // A skipped character is in no answer and in no file.
        let skip = format!("skip {}", world.uid);
        assert_eq!(caller.ask_json(&skip), "{\"ok\": true}");
        assert!(!caller.ask_json("book").contains("Alpha"));
        let kept = folder
            .names()
            .into_iter()
            .find(|name| name.ends_with(".book"));
        let bytes = std::fs::read(folder.0.join(kept.unwrap())).unwrap();
        assert!(!bytes.windows(5).any(|part| part == b"Alpha"));
        assert_eq!(caller.ask_json(&format!("un{skip}")), "{\"ok\": true}");
        wait_for(&mut caller, &["\"Alpha\""]);
        last = caller.ask_json("book");
    });
    assert!(time < Duration::from_secs(3), "{time:?}");

    // The next reader has it all from the file, before anything is read. This client is gone.
    game.kill();
    let empty = World::with(Way::StandIn, || Ok(Vec::new()), GameProcess::open);
    reading(empty, &folder, |data| {
        let book = Client::open(data).ask_json("book");
        assert!(
            book.contains("\"Alpha\"") && book.contains("7100001"),
            "{book}"
        );
        assert!(book.contains("\"online\": []"));
        assert!(last.contains(&format!("\"online\": [{}]", world.uid)));
    });
}

#[test]
fn a_bad_client_never_holds_up_another() {
    let (mut good, mut bad) = (game(), game());
    let mut ring = lay_ring(&mut good);
    let mut world = lay(&mut good, alpha());
    // Bravo's client: a bag that leads nowhere, and much memory to search in vain.
    let bravo = alpha().character(1_000_202, "Bravo", 90, 7);
    let bravo = lay(&mut bad, bravo);
    let list = bravo.record + u64::from(bravo.build.bag.unwrap().list.offset);
    bad.write(list, &[0xEE; 8]);
    for _ in 0..8 {
        bad.alloc(16 << 20);
    }
    let me = owner(&good);
    let row = |pid| Found {
        pid,
        session: me.session,
        user: Some(me.user_sid.clone()),
    };
    let rows = vec![row(good.pid()), row(bad.pid())];
    let both = World::with(Way::StandIn, move || Ok(rows.clone()), GameProcess::open);
    let folder = Folder::new();
    let time = reading(both, &folder, |data| {
        let mut caller = Client::open(data);
        wait_for(&mut caller, &["\"Alpha\"", "7100001"]);
        wait_for_ring(data, good.pid());
        for round in 0..4 {
            // The other one becomes garbage meanwhile.
            if round == 2 {
                bad.write(bravo.record + 8, &[0xA5; 64]);
            }
            world.silver = 880_001 + round;
            game::write(&mut good, &world);
            let (number, payload) = ring::gold(990_001 + round);
            put(&mut good, &ring.push(number, &payload));
            let parts = [world.silver.to_string(), (990_001 + round).to_string()];
            let time = wait_for(&mut caller, &[&parts[0], &parts[1]]);
            let most = Duration::from_secs(if round == 0 { 15 } else { 4 });
            assert!(time < most, "round {round}: {time:?}");
        }
    });
    assert!(time < Duration::from_secs(3), "{time:?}");
}

#[test]
fn a_reader_nobody_asks_ends_by_itself() {
    let game = game();
    let run_with = |test: &dyn Fn(&str)| {
        let (folder, data) = (Folder::new(), unique_name());
        let setup = Setup {
            world: World::only(open(&game)).unwrap(),
            folder: folder.0.clone(),
            data_pipe: data.clone(),
            raw_pipe: None,
            owner: Owner::ThisAccount,
            ends: Some(Ends {
                unasked: Duration::from_secs(2),
                alone: Duration::from_millis(500),
            }),
        };
        let stop = StopFlag::new().unwrap();
        let (tell, ready) = channel();
        thread::scope(|scope| {
            let running = scope.spawn(|| run(setup, &stop, move || tell.send(()).unwrap()));
            ready.recv().unwrap();
            let started = Instant::now();
            test(&data);
            let left = started.elapsed();
            running.join().unwrap().unwrap();
            (left, started.elapsed())
        })
    };
    // Nobody comes.
    let (_, time) = run_with(&|_| ());
    assert!(time > Duration::from_millis(1_900), "{time:?}");
    assert!(time < Duration::from_secs(6), "{time:?}");
    // Somebody stays for longer than that, and it ends soon after they left.
    let (left, time) = run_with(&|data| {
        let mut caller = Client::open(data);
        for _ in 0..6 {
            thread::sleep(Duration::from_millis(500));
            assert!(caller.ask_json("info").contains("\"ok\": true"));
        }
    });
    let after = time - left;
    assert!(after > Duration::from_millis(400), "{after:?}");
    assert!(after < Duration::from_secs(4), "{after:?}");
}

#[test]
fn two_clients_give_two_characters() {
    let mut games = [game(), game()];
    lay(&mut games[0], alpha());
    lay(&mut games[1], alpha().character(1_000_202, "Bravo", 90, 7));
    let me = owner(&games[0]);
    let rows = [0, 1].map(|at| Found {
        pid: games[at].pid(),
        session: me.session,
        user: Some(me.user_sid.clone()),
    });
    let both = move || Ok(rows.to_vec());
    let both = World::with(Way::StandIn, both, GameProcess::open);
    reading(both, &Folder::new(), |data| {
        let mut caller = Client::open(data);
        wait_for(&mut caller, &["\"Alpha\"", "\"Bravo\""]);
        let book = caller.ask_json("book");
        let online = ["[1000101, 1000202]", "[1000202, 1000101]"];
        assert!(online.iter().any(|ids| book.contains(ids)), "{book}");
        assert_eq!(book.matches("\"name\"").count(), 2);
        assert_eq!(caller.ask_json("clients").matches("\"1108\"").count(), 2);
    });
}
