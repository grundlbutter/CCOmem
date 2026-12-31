//! Nothing stays open. This test has a file, and so a process, of its own: it counts the
//! handles of the whole process, and other tests would open and close theirs meanwhile.

mod common;

use ccomem_win_read::{clients, GameProcess, OpenError};
use common::{beside, game, named, StandIn, NO_SUCH_PID, RIGHT_TO_READ};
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

/// The stand-ins of one round, and for two of them a number beside their process id.
struct Cast {
    game: StandIn,
    block: u64,
    beside_game: u32,
    other: StandIn,
    refusing: StandIn,
    beside_refusing: u32,
}

/// One round of what this crate opens: a game client and its access token, and what it
/// refuses. That is the number beside the game client's id and another program, after
/// Windows has opened a process for them; a number that Windows opens nothing for; and a
/// game client that Windows refuses to open, with the number beside its id.
fn round(cast: &Cast) {
    let Cast {
        game, block, other, ..
    } = cast;
    let process = GameProcess::open(game.pid()).unwrap();
    process.session().unwrap();
    process.user().unwrap();
    process.created().unwrap();
    process.image().unwrap();
    process.main_module().unwrap();
    process.regions().unwrap();
    process.read(*block, 64).unwrap();
    assert!(process.alive());
    drop(process);
    assert_eq!(
        GameProcess::open(cast.beside_game).unwrap_err(),
        OpenError::Gone
    );
    assert_eq!(
        GameProcess::open(other.pid()).unwrap_err(),
        OpenError::NotAGameClient
    );
    assert_eq!(GameProcess::open(NO_SUCH_PID).unwrap_err(), OpenError::Gone);
    // Windows refuses this one to a test that has no right to debug programs. A test that
    // has it is given a handle, which is closed again here.
    match GameProcess::open(cast.refusing.pid()) {
        Ok(process) => drop(process),
        Err(error) => assert_eq!(error, OpenError::AccessDenied),
    }
    assert_eq!(
        GameProcess::open(cast.beside_refusing).unwrap_err(),
        OpenError::Gone
    );
}

/// A thousand rounds, and the list of processes read in every tenth: reading that list
/// takes Windows much longer than all the rest of a round.
fn rounds(cast: &Cast) {
    for round_number in 0..1000 {
        if round_number % 10 == 0 {
            assert!(clients()
                .unwrap()
                .iter()
                .any(|found| found.pid == cast.game.pid()));
        }
        round(cast);
    }
}

#[test]
fn no_handle_is_left_open() {
    let mut refusing = game();
    refusing.refuse(RIGHT_TO_READ);
    let mut game = game();
    let block = game.alloc(4096);
    let cast = Cast {
        block,
        beside_game: beside(game.pid())[0],
        game,
        other: named("NotImConquer.exe"),
        beside_refusing: beside(refusing.pid())[0],
        refusing,
    };
    // The first rounds make Windows and this program open what they open only once.
    for _ in 0..10 {
        clients().unwrap();
        round(&cast);
    }
    let before = open_handles();
    rounds(&cast);
    assert_eq!(open_handles(), before);
}
