//! Nothing stays open. This test has a file, and so a process, of its own: it counts the
//! handles of the whole process, and other tests would open and close theirs meanwhile.

mod common;

use ccomem_win_read::{clients, GameProcess, OpenError};
use common::{game, named, StandIn, NO_SUCH_PID};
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

/// One round of what this crate opens: a game client and its access token, and two
/// processes that are refused, one after Windows has opened it and one before.
fn round(game: &StandIn, block: u64, other: &StandIn) {
    let process = GameProcess::open(game.pid()).unwrap();
    process.session().unwrap();
    process.user().unwrap();
    process.created().unwrap();
    process.image().unwrap();
    process.main_module().unwrap();
    process.regions().unwrap();
    process.read(block, 64).unwrap();
    assert!(process.alive());
    drop(process);
    assert_eq!(
        GameProcess::open(other.pid()).unwrap_err(),
        OpenError::NotAGameClient
    );
    assert_eq!(GameProcess::open(NO_SUCH_PID).unwrap_err(), OpenError::Gone);
}

/// A thousand rounds, and the list of processes read in every tenth: reading that list
/// takes Windows much longer than all the rest of a round.
fn rounds(game: &StandIn, block: u64, other: &StandIn) {
    for round_number in 0..1000 {
        if round_number % 10 == 0 {
            assert!(clients()
                .unwrap()
                .iter()
                .any(|found| found.pid == game.pid()));
        }
        round(game, block, other);
    }
}

#[test]
fn no_handle_is_left_open() {
    let mut game = game();
    let block = game.alloc(4096);
    let other = named("NotImConquer.exe");
    // The first rounds make Windows and this program open what they open only once.
    for _ in 0..10 {
        clients().unwrap();
        round(&game, block, &other);
    }
    let before = open_handles();
    rounds(&game, block, &other);
    assert_eq!(open_handles(), before);
}
