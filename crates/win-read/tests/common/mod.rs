//! What the tests of this crate share: the stand-in game that Cargo built for them, and a
//! few helpers.

// Each test file uses a part of this.
#![allow(dead_code, unused_imports)]

#[path = "../../../../tools/fakegame/driver.rs"]
pub mod driver;

pub use driver::{Protect, StandIn, CREATE_NO_WINDOW};

use ccomem_win_read::GAME_CLIENT;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A process id that no process has: far above any that Windows gives out.
pub const NO_SUCH_PID: u32 = 0xFFFF_FFFC;

/// Starts a stand-in under the game's file name.
pub fn game() -> StandIn {
    named(GAME_CLIENT)
}

/// Starts a stand-in under any file name.
pub fn named(name: &str) -> StandIn {
    StandIn::start(Path::new(env!("CARGO_BIN_EXE_win-read-fakegame")), name)
}

/// `len` bytes that differ from place to place and from seed to seed.
pub fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|at| (at as u8).wrapping_mul(31).wrapping_add((at >> 8) as u8) ^ seed)
        .collect()
}

/// The folder of Windows' own programs and libraries.
pub fn system_folder() -> PathBuf {
    let windows = std::env::var_os("SystemRoot").expect("the Windows folder");
    PathBuf::from(windows).join("System32")
}

/// What Windows' own `whoami` prints about the user this test runs as.
pub fn whoami(what: &str) -> String {
    let output = Command::new(system_folder().join("whoami.exe"))
        .args([what, "/fo", "csv", "/nh"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .expect("run whoami");
    assert!(output.status.success(), "whoami {what} failed");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The security identifier of the user this test runs as, as `whoami` prints it.
pub fn own_user() -> String {
    let printed = whoami("/user");
    let start = printed.find("S-1-").expect("a security identifier");
    let rest = &printed[start..];
    let end = rest.find('"').unwrap_or(rest.len());
    rest[..end].trim().to_string()
}

/// Whether this test has the right to debug programs switched on. Windows then lets it open
/// any process, whatever that process's access list says. An ordinary test does not have
/// it; one that an administrator's program started may.
pub fn may_debug_programs() -> bool {
    debug_is_on(&whoami("/priv"))
}

/// Reads that from what `whoami` prints: one line for each privilege, with its name, what
/// it is for, and whether it is switched on. That last word is in the language of this
/// Windows, so it is compared with the word of a privilege that is switched on for
/// everybody.
pub fn debug_is_on(printed: &str) -> bool {
    let state = |name: &str| {
        let line = printed.lines().find(|line| line.contains(name))?;
        Some(line.rsplit(',').next()?.trim().to_string())
    };
    match (state("SeDebugPrivilege"), state("SeChangeNotifyPrivilege")) {
        (Some(debug), Some(everybody)) => debug == everybody,
        _ => false,
    }
}
