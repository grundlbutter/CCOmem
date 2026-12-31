//! What the tests of the table and of the operations share: a stand-in game, the caller it
//! belongs to, folders, and a book of made-up characters.

// Each test file uses a part of this.
#![allow(dead_code)]

#[path = "../../../../tools/fakegame/driver.rs"]
pub mod driver;

use ccomem_core::source::testkit::World;
use ccomem_reader::world::BookSource;
use ccomem_win_read::{Caller, GameProcess, GAME_CLIENT};
use driver::StandIn;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// A Windows account that no test runs as.
pub const SOMEBODY_ELSE: &str = "S-1-5-21-1-2-3-1001";

/// Starts a stand-in under the game's name.
pub fn game() -> StandIn {
    StandIn::start(
        Path::new(env!("CARGO_BIN_EXE_reader-fakegame")),
        GAME_CLIENT,
    )
}

/// The stand-in, opened as the reader opens a game client.
pub fn open(game: &StandIn) -> GameProcess {
    GameProcess::open(game.pid()).unwrap()
}

/// Lays a made-up game client into a stand-in: what a game keeps in its program image as far
/// from the stand-in's own image, and all the rest in a block of 1 MiB. Gives back the client
/// as it lies there. Change it and lay its blocks again to let the game go on.
pub fn lay(game: &mut StandIn, world: World) -> World {
    let build = world.build;
    let offsets = [build.root, build.map.object];
    let first = u64::from(offsets[0].min(offsets[1])) & !0xFFFF;
    let last = u64::from(offsets[0].max(offsets[1])) + 0x1000;
    game.place(first, (last - first) as usize);
    let mut world = world.based_at(game.alloc(1 << 20));
    world.image_base = game.image();
    // The stand-in is another program, so it has a header of its own.
    world.image = None;
    write(game, &world);
    world
}

/// Writes every block of a made-up client that lies in a stand-in already.
pub fn write(game: &mut StandIn, world: &World) {
    for (address, bytes) in world.blocks() {
        game.write(address, &bytes);
    }
}

/// A made-up caller who is the user that the stand-in runs as, in the same session.
pub fn owner(game: &StandIn) -> Caller {
    let process = open(game);
    Caller {
        pid: 1,
        session: process.session().unwrap(),
        user_sid: process.user().unwrap(),
    }
}

/// A new, empty folder under the temporary folder, removed with all it holds when dropped.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static MADE: AtomicU32 = AtomicU32::new(0);
        loop {
            let number = MADE.fetch_add(1, Ordering::Relaxed);
            let name = format!("ccomem-reader-test-{}-{number}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            // A folder of this name may be left from a run that was cut off.
            if fs::create_dir(&folder).is_ok() {
                return Folder(folder);
            }
            assert!(number < 1000, "no folder could be made");
        }
    }

    /// The names of the files in it, in order.
    pub fn names(&self) -> Vec<String> {
        let entry = |entry: std::io::Result<fs::DirEntry>| entry.unwrap().file_name();
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|found| entry(found).to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let removed = fs::remove_dir_all(&self.0);
        if !std::thread::panicking() {
            removed.unwrap();
        }
    }
}

/// A book of three made-up characters, all of one user. Alpha and Charlie are online.
pub struct MadeUp {
    pub user: String,
}

/// One character in the shape that docs/PROTOCOL.md, section 5, gives.
pub fn character(uid: u64, name: &str) -> String {
    format!(
        "{{\"uid\": {uid}, \"name\": \"{name}\", \"level\": 100, \"seen\": 1700000000, \
         \"sections\": {{\"silver\": {{\"ts\": 1700000000, \"amount\": 5}}}}}}"
    )
}

impl BookSource for MadeUp {
    fn book_json(&self, user_sid: &str, skip: &BTreeSet<u64>) -> String {
        let all = [(1001, "Alpha"), (1002, "Bravo"), (1003, "Charlie")];
        let kept: Vec<String> = all
            .iter()
            .filter(|(uid, _)| user_sid == self.user && !skip.contains(uid))
            .map(|(uid, name)| character(*uid, name))
            .collect();
        format!("[{}]", kept.join(", "))
    }

    fn online(&self, user_sid: &str) -> Vec<u64> {
        if user_sid == self.user {
            vec![1001, 1003]
        } else {
            Vec::new()
        }
    }

    fn serial(&self) -> u64 {
        7
    }
}
