//! The stand-in game itself: the tests of the reader are only as good as it is.

mod common;

use ccomem_win_read::{clients, GameProcess};
use common::{game, named, Protect};
use std::time::Duration;

fn listed(pid: u32) -> bool {
    clients().unwrap().iter().any(|found| found.pid == pid)
}

#[test]
fn answers_what_it_is_asked() {
    let mut game = game();
    let block = game.alloc(4096);
    assert_ne!(block, 0);
    assert_eq!(
        block % 65536,
        0,
        "a block starts where Windows lets blocks start"
    );
    assert_ne!(game.image(), 0);
    assert_eq!(game.ask(&format!("write {block:x} 00ff")), "ok");
    assert_eq!(game.ask(&format!("protect {block:x} read")), "ok");
    assert_eq!(game.ask(&format!("protect {block:x} none")), "ok");
}

#[test]
fn says_err_to_what_it_cannot_do() {
    let mut game = game();
    let block = game.alloc(4096);
    assert_eq!(game.ask("dance"), "err bad-command");
    assert_eq!(game.ask(""), "err bad-command");
    assert_eq!(game.ask("alloc 0"), "err bad-size");
    // Outside its blocks, past the end of one, and at an address nothing is at.
    assert_eq!(game.ask("write 10 00"), "err bad-address");
    let last = block + 4095;
    assert_eq!(game.ask(&format!("write {last:x} 0000")), "err bad-address");
    assert_eq!(game.ask("protect 10 none"), "err bad-address");
    let inside = block + 16;
    assert_eq!(
        game.ask(&format!("protect {inside:x} none")),
        "err bad-address"
    );
    // A block that can no longer be written.
    game.protect(block, Protect::Read);
    assert_eq!(game.ask(&format!("write {block:x} 00")), "err bad-address");
    // It still answers after all of that.
    assert_ne!(game.image(), 0);
}

#[test]
fn two_blocks_can_touch() {
    let mut game = game();
    let (first, second) = game.alloc_touching(65536);
    assert_eq!(second, first + 65536);
    // One write may run from the first into the second.
    game.write(first + 65536 - 2, &[1, 2, 3, 4]);
}

#[test]
fn a_block_lies_where_it_was_placed() {
    let mut game = game();
    let image = game.image();
    let block = game.place(0xC9_0000, 0x2_0000);
    assert_eq!(block, image + 0xC9_0000);
    game.write(block + 0x1_FFFE, &[1, 2]);
    // That place is taken now.
    assert_eq!(game.ask("place c90000 1"), "err windows");
}

#[test]
fn its_header_says_what_it_is_told() {
    let mut game = game();
    let image = game.image();
    game.header(0x1234_5678, 0x28C_C000);
    let process = GameProcess::open(game.pid()).unwrap();
    let number = |at: u64| {
        let bytes = process.read(image + at, 4).unwrap();
        u32::from_le_bytes(bytes.try_into().unwrap())
    };
    let start = u64::from(number(0x3C));
    assert_eq!(
        (number(start + 0x08), number(start + 0x50)),
        (0x1234_5678, 0x28C_C000)
    );
    // It goes on as before, and can be told another time.
    assert_eq!(game.image(), image);
    game.header(1, 2);
    assert_eq!((number(start + 0x08), number(start + 0x50)), (1, 2));
}

#[test]
fn quits_when_told() {
    let mut game = game();
    assert_eq!(game.ask("quit"), "ok");
    assert!(game.ended_within(Duration::from_secs(10)));
}

#[test]
fn ends_when_its_input_closes() {
    let mut game = game();
    game.close_input();
    assert!(game.ended_within(Duration::from_secs(10)));
}

#[test]
fn leaves_nothing_behind() {
    let game = game();
    let other = named("SomethingElse.exe");
    let (pid, file) = (game.pid(), game.path().to_path_buf());
    let other_file = other.path().to_path_buf();
    assert!(file.is_file());
    assert!(listed(pid));
    drop(game);
    drop(other);
    assert!(!listed(pid), "the stand-in still runs");
    for file in [file, other_file] {
        assert!(!file.exists(), "the stand-in's file is still there");
        assert!(
            !file.parent().unwrap().exists(),
            "its folder is still there"
        );
    }
}

#[test]
fn a_failing_test_leaves_nothing_behind() {
    let failing = std::thread::spawn(|| {
        let game = game();
        let seen = (game.pid(), game.path().to_path_buf());
        // The panic below must not print: it is the point of this test.
        std::panic::resume_unwind(Box::new(seen));
    });
    let seen = failing.join().expect_err("the thread fails");
    let (pid, file) = seen.downcast_ref::<(u32, std::path::PathBuf)>().unwrap();
    assert!(!listed(*pid), "the stand-in still runs");
    assert!(
        !file.parent().unwrap().exists(),
        "its folder is still there"
    );
}
