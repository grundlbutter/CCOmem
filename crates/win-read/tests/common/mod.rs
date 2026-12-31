//! What the tests of this crate share: the stand-in game that Cargo built for them, and a
//! few helpers.

// Each test file uses a part of this.
#![allow(dead_code, unused_imports)]

#[path = "../../../../tools/pipeclient/client.rs"]
pub mod client;
#[path = "../../../../tools/fakegame/driver.rs"]
pub mod driver;

pub use driver::{Protect, StandIn, CREATE_NO_WINDOW};

use ccomem_win_read::GAME_CLIENT;
use std::mem::size_of_val;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::System::ProcessStatus::K32EnumProcesses;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

/// A process id that no process has: far above any that Windows gives out.
pub const NO_SUCH_PID: u32 = 0xFFFF_FFFC;

/// The right to read a process's memory. The stand-in can be told to refuse it.
pub const RIGHT_TO_READ: u32 = 0x0010;

/// The right to ask Windows about a process. The stand-in can be told to refuse it too.
pub const RIGHT_TO_ASK: u32 = 0x0400;

/// Starts a stand-in under the game's file name.
pub fn game() -> StandIn {
    named(GAME_CLIENT)
}

/// Starts a stand-in under any file name.
pub fn named(name: &str) -> StandIn {
    StandIn::start(Path::new(env!("CARGO_BIN_EXE_win-read-fakegame")), name)
}

/// The id of every process that runs right now, as Windows lists them.
pub fn process_ids() -> Vec<u32> {
    let mut ids = vec![0u32; 65536];
    let mut filled = 0;
    // SAFETY: `ids` may be written and is as long, in bytes, as the length given, and
    // `filled` is a place for one number.
    let listed =
        unsafe { K32EnumProcesses(ids.as_mut_ptr(), size_of_val(&ids[..]) as u32, &mut filled) };
    assert_ne!(listed, 0, "list the process ids");
    let count = filled as usize / size_of_val(&ids[0]);
    assert!(
        count < ids.len(),
        "more processes than this list has room for"
    );
    ids.truncate(count);
    ids
}

/// The three numbers after a process id that are not process ids themselves. Windows has
/// been seen to open the process for each of them all the same: it leaves the two lowest
/// bits of the number out of account.
pub fn beside(pid: u32) -> Vec<u32> {
    let ids = process_ids();
    let beside: Vec<u32> = (pid + 1..=pid + 3)
        .filter(|number| !ids.contains(number))
        .collect();
    assert!(
        !beside.is_empty(),
        "every number after {pid} is a process id"
    );
    beside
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

/// How many handles this test program holds open right now.
pub fn open_handles() -> u32 {
    let mut count = 0;
    // SAFETY: the first call only gives the fixed value that means "this process"; the
    // second is given that and a place for one number.
    let counted = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) };
    assert_ne!(counted, 0, "count the handles");
    count
}

/// The Windows session this test runs in.
pub fn own_session() -> u32 {
    let mut session = 0;
    // SAFETY: the call takes a number and a place for one number.
    let asked = unsafe { ProcessIdToSessionId(std::process::id(), &mut session) };
    assert_ne!(asked, 0, "ask for the test's own session");
    session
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
