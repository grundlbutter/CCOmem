//! A stand-in game to try the reader with, by hand:
//!
//! ```text
//! cargo build -p ccomem-reader
//! cargo run -p ccomem-reader --example standin
//! ```
//!
//! It starts a stand-in, a small program that carries the game's file name, and puts into its
//! memory what a game client would have there: the character Alpha with silver, items in the
//! bag and worn pieces, and a receive buffer with a warehouse list in it. It prints the
//! stand-in's process id and the command that starts a reader for it. Every 30 seconds one
//! item of the bag becomes another one and the warehouse is listed again, so that something
//! moves. It ends, and the stand-in with it, when its input closes: press Ctrl+Z and Enter.
//!
//! With the word `--known-build` the stand-in's header says what the header of the newest build
//! in the table says. Then a reader that was installed takes it for the game as well: that is how
//! `tools/try-setup/try-setup.ps1` tries one.
//!
//! The real game is not needed, and this never touches it.

// These files are shared with the tests, and each user takes a part of them.
#[path = "../tests/common/alpha.rs"]
mod alpha;
#[path = "../../../tools/fakegame/driver.rs"]
mod driver;
#[path = "../tests/common/lay.rs"]
mod lay;
#[path = "../tests/common/ring.rs"]
mod ring;

use alpha::{alpha, item, Playing};
use ccomem_core::builds::all;
use driver::StandIn;
use std::io::{stdin, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

/// The game's file name.
const GAME: &str = "ImConquer.exe";

/// How often a message of no interest arrives. The reader gives up a buffer that is silent for
/// longer than a game's ever is.
const EVERY: Duration = Duration::from_secs(5);

/// After how many of those something changes: 30 seconds.
const CHANGE: u64 = 6;

/// The word that asks for the header of the newest build.
const KNOWN_BUILD: &str = "--known-build";

/// What lies in the warehouse.
const STORED: [u64; 3] = [7_300_001, 7_300_002, 7_300_003];

/// A new folder for the reader's files, removed at the end.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        // A reader may still use it. Then it stays.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn main() -> std::io::Result<()> {
    let program = std::env::current_exe()?;
    let mut game = StandIn::start(&built(&program, "reader-fakegame.exe"), GAME);
    if std::env::args().skip(1).any(|word| word == KNOWN_BUILD) {
        let (stamp, size) = all()[0].image.expect("the newest build was measured");
        game.header(stamp, size);
    }
    let mut playing = Playing::start(&mut game, alpha());
    playing.hear(&mut game, ring::list(&STORED));

    let folder = std::env::temp_dir().join(format!("ccomem-standin-{}", std::process::id()));
    std::fs::create_dir(&folder)?;
    let folder = Folder(folder);
    println!("stand-in: {}", game.pid());
    println!(
        "reader: \"{}\" console --stand-in {} --data \"{}\" --raw",
        built(&program, "ccomem-reader.exe").display(),
        game.pid(),
        folder.0.display()
    );

    let (tell, closed) = channel::<()>();
    std::thread::spawn(move || {
        // Whatever comes is thrown away. When nothing more can come, `tell` is dropped.
        let _tell = tell;
        let mut input = stdin().lock();
        while matches!(input.read(&mut [0; 256]), Ok(1..)) {}
    });
    for round in 1_u64.. {
        if closed.recv_timeout(EVERY) != Err(RecvTimeoutError::Timeout) {
            break;
        }
        playing.hear(&mut game, (1010, Vec::new()));
        if round % CHANGE == 0 {
            let changed = 7_100_100 + round / CHANGE;
            if let Some(last) = playing.world.bag.last_mut() {
                *last = item(changed);
            }
            playing.show(&mut game);
            playing.hear(&mut game, ring::list(&STORED));
            println!("the last item of the bag is now {changed}");
        }
    }
    Ok(())
}

/// A program of this crate, which `cargo build` puts into a folder above this one's.
fn built(program: &Path, name: &str) -> PathBuf {
    let mut above = program.ancestors().map(|folder| folder.join(name));
    above
        .find(|path| path.is_file())
        .unwrap_or_else(|| name.into())
}
